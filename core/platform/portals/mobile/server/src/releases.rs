//! Releases: a build goes to the testers of a store or, once an owner or admin said yes, to everyone: at first to a part
//! of the people, then to more, and it can be halted.

use crate::builds::{Word, account, store_id, tail};
use crate::kit::{Desk, Get, conflict, find, invalid, locked, must, now_ms, patch, stamp, vals};
use crate::{machine, version};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewRelease {
    /// Id of the build.
    pub build: String,
    /// internal (testers) or production (everyone).
    pub track: String,
    /// How many percent of the people get it first, 1 to 100.
    pub percent: u8,
    /// What is new, for the store.
    pub note: String,
}

fn percent(n: u8) -> ApiResult<u8> {
    if (1..=100).contains(&n) {
        Ok(n)
    } else {
        Err(invalid("percent", "Use 1 to 100."))
    }
}

/// Asks for a release. To testers it goes at once; to everyone after a yes ([`decide`]).
pub async fn ask(
    records: &Records,
    org: &str,
    n: &NewRelease,
    who: &Actor,
    email: &str,
) -> ApiResult<RecordView> {
    let b = must(records, org, "builds", &n.build).await?;
    let everyone = match n.track.as_str() {
        "production" => true,
        "internal" => false,
        _ => return Err(invalid("track", "Choose internal or production.")),
    };
    if n.note.chars().count() > 500 {
        return Err(invalid("note", "Use up to 500 letters."));
    }
    let file = if b.s("platform") == "ios" {
        "ipa"
    } else {
        "aab"
    };
    if b.s("status") != "built" || b.s(file).is_empty() || !b.yes("signed") {
        return Err(conflict(
            "The store takes only a build that is ready and signed for it.",
        ));
    }
    // Apple has no first part of the people through its interface for uploads: everyone gets it there.
    let part = if everyone && file == "aab" {
        percent(n.percent)?
    } else {
        100
    };
    let made = locked(records, org, &format!("release:{}", b.s("app")), async {
        let same = json!({ "build": b.id, "track": n.track, "status": { "$in": ["asked", "sending", "live"] } });
        if !find(records, org, "releases", same).await?.is_empty() {
            return Err(conflict("This build is there already, or on its way."));
        }
        let v = vals(json!({
            "label": b.s("label"), "app": b.s("app"), "build": b.id, "platform": b.s("platform"), "track": n.track, "status": "asked", "percent": part, "note": n.note.trim(), "askedBy": email,
        }));
        records.create(org, "releases", &v, None, who).await
    })
    .await?;
    if everyone {
        Ok(made)
    } else {
        send(records, org, &made, "send", who, email).await
    }
}

/// Starts the machine for a release: `send`, `percent`, `halt`.
async fn send(
    records: &Records,
    org: &str,
    r: &RecordView,
    action: &str,
    who: &Actor,
    email: &str,
) -> ApiResult<RecordView> {
    let app = must(records, org, "apps", r.s("app")).await?;
    let v = vals(json!({ "status": "sending", "error": "" }));
    let r = patch(records, org, "releases", &r.id, &v, who).await?;
    let more =
        json!({ "platform": r.s("platform"), "task": action, "account": account(org, &app) });
    match machine::start(records, org, &format!("releases/{}", r.id), more, email).await {
        Ok(()) => Ok(r),
        Err(e) => {
            let v = vals(json!({ "status": "failed", "error": e.message }));
            patch(records, org, "releases", &r.id, &v, who).await
        }
    }
}

/// An owner or admin says yes or no.
pub async fn decide(
    records: &Records,
    org: &str,
    id: &str,
    yes: bool,
    why: &str,
    d: &Desk,
) -> ApiResult<RecordView> {
    d.boss("decide about a release")?;
    let r = locked(records, org, &format!("release-one:{id}"), async {
        let r = must(records, org, "releases", id).await?;
        if r.s("status") != "asked" {
            return Err(conflict("This was decided already."));
        }
        let v = json!({ "status": if yes { "sending" } else { "declined" }, "decidedBy": d.email, "decidedAt": stamp(now_ms()), "why": tail(why.trim(), 300) });
        patch(records, org, "releases", id, &vals(v), &d.who).await
    })
    .await?;
    if yes {
        send(records, org, &r, "send", &d.who, &d.email).await
    } else {
        Ok(r)
    }
}

/// More people get it (`percent`), or nobody new does (`percent` 0: halted). Only Google Play can do it.
pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    part: u8,
    d: &Desk,
) -> ApiResult<RecordView> {
    d.boss("change a release")?;
    let r = must(records, org, "releases", id).await?;
    if r.s("platform") == "ios" {
        return Err(conflict(
            "Change this one in App Store Connect: Apple lets nobody else do it.",
        ));
    }
    if r.s("track") != "production" || !["live", "halted"].contains(&r.s("status")) {
        return Err(conflict(
            "Only a release to everyone that is in the store can change.",
        ));
    }
    if part == 0 {
        if r.s("status") == "halted" || r.f("percent") >= 100.0 {
            return Err(conflict(
                "Everyone has it already, or it is halted. Release a newer build instead.",
            ));
        }
        return send(records, org, &r, "halt", &d.who, &d.email).await;
    }
    if f64::from(percent(part)?) < r.f("percent") {
        return Err(invalid(
            "percent",
            "It can only go to more people. Halt it instead.",
        ));
    }
    let r = patch(
        records,
        org,
        "releases",
        id,
        &vals(json!({ "percent": part })),
        &d.who,
    )
    .await?;
    send(records, org, &r, "percent", &d.who, &d.email).await
}

/// What the machine says about a release: `live`, `halted` or `failed`.
pub async fn said(records: &Records, org: &str, id: &str, w: &Word) -> ApiResult<()> {
    if w.status == "running" {
        return Ok(());
    }
    let who = Actor::person("machine@mobile");
    let status = if ["live", "halted"].contains(&w.status.as_str()) {
        w.status.as_str()
    } else {
        "failed"
    };
    let error = if status == "failed" {
        tail(&format!("{} {}", w.error, w.log), 300)
    } else {
        String::new()
    };
    let r = patch(
        records,
        org,
        "releases",
        id,
        &vals(json!({ "status": status, "error": error.trim() })),
        &who,
    )
    .await?;
    machine::over(records, org, &format!("releases/{id}")).await?;
    if status != "live" || r.s("track") != "production" || r.f("percent") < 100.0 {
        return Ok(());
    }
    // Everyone can have it: phones with an older version hear of it.
    let build = must(records, org, "builds", r.s("build")).await?;
    let app = must(records, org, "apps", r.s("app")).await?;
    if version(build.s("versionName")) > version(app.s("latest")) {
        let v = vals(json!({ "latest": build.s("versionName") }));
        patch(records, org, "apps", &app.id, &v, &who).await?;
    }
    Ok(())
}

/// The id a store knows the app by, for the machine.
pub async fn sent_as(
    records: &Records,
    org: &str,
    r: &RecordView,
) -> ApiResult<(RecordView, String)> {
    let app = must(records, org, "apps", r.s("app")).await?;
    let id = store_id(&app, r.s("platform")).to_owned();
    Ok((app, id))
}
