//! Writing to found people by hand: AI says how well each fits what the team looks for and drafts a first message and a
//! reminder. A person sends them in the network's own app and marks it here; the list then says who is due for a
//! reminder. Nothing is sent from here, and one person writes to a limited number of strangers a day.

use crate::ai_studio::{ask_as, brief};
use crate::common::{refuse, viewer};
use crate::found::{Found, waiting};
use crate::store;
use crate::util::{DAY_MS, now_ms};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::post};
use mongodb::bson::{Document, doc};
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write;

/// Found people AI looks at in one call.
const MOST: usize = 10;
/// First messages and reminders one person writes in 24 hours: networks block accounts that write to more.
pub const DAILY: usize = 20;
/// Days until the reminder after the first message, and after the first reminder. A third one is too much.
const WAIT: [i64; 2] = [3, 7];
const LONGEST: usize = 1000;

/// What is known about writing to a found person.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Outreach {
    /// How well they fit what was looked for, 0 to 100; none before AI looked.
    pub fit: Option<i64>,
    pub why: String,
    pub first: String,
    pub reminder: String,
    /// When somebody wrote to them, and who, the first one first.
    pub written: Vec<Written>,
    /// When a reminder is due; 0 for none.
    pub due: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Written {
    pub at: i64,
    pub by: String,
}

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::user(
            "found-fit",
            "Found people",
            "The team looks for:\n{{wanted}}\n\nThese were found, each with a number:\n{{people}}\n\nFor each give its \
             number, how well it fits from 0 to 100, the reason in one sentence from what stands there, a first direct \
             message of at most 400 characters, and a friendly reminder of at most 250 for when nobody answers. Write \
             in the language of their text. Use their name only when it is there.",
        )
        .describe("How well found people fit, with a first message and a reminder.")
        .require(&["wanted", "people"]),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Ask {
    /// 1 to 10 of them, from list_found_contacts.
    ids: Vec<String>,
    /// Who you look for and why you write to them, in up to 2,000 characters.
    about: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Judged {
    people: Vec<Fit>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Fit {
    number: usize,
    /// 0 to 100.
    fit: i64,
    why: String,
    first_message: String,
    reminder: String,
}

fn cut(s: &str) -> String {
    s.trim().chars().take(LONGEST).collect()
}

/// Has AI look at some of them. Only what is public about them goes to it, no address and no phone number.
async fn judge(records: &Records, org: &str, i: &Ask, by: &str) -> ApiResult<Value> {
    if i.ids.is_empty() || i.ids.len() > MOST {
        return Err(refuse("Pick 1 to 10 of them."));
    }
    let wanted = brief(&i.about, "about")?;
    let mut rows = Vec::new();
    let mut people = String::new();
    for id in &i.ids {
        let row = waiting(records, org, id).await?;
        let f = &row.data;
        let _ = writeln!(
            people,
            "{}. {} ({}): {}",
            rows.len() + 1,
            f.name,
            f.city,
            f.about.replace('\n', " ")
        );
        rows.push(row.id);
    }
    let a = ask_as(records, org, "outreach-rules", "found-fit", by)
        .await?
        .var("wanted", wanted)
        .var("people", people);
    let got: Judged = crate::spend::ask_json(records, org, "found-fit", by, a).await?;
    let mut done = 0;
    for p in &got.people {
        let Some(id) = p.number.checked_sub(1).and_then(|n| rows.get(n)) else {
            continue;
        };
        store::change::<Found>(records, org, id, |f| {
            let o = &mut f.outreach;
            o.fit = Some(p.fit.clamp(0, 100));
            o.why = cut(&p.why);
            o.first = cut(&p.first_message);
            o.reminder = cut(&p.reminder);
        })
        .await?;
        done += 1;
    }
    if done == 0 {
        return Err(refuse("The AI judged nobody. Try again."));
    }
    Ok(json!({ "done": done }))
}

/// How many messages somebody wrote in the last 24 hours.
async fn today(records: &Records, org: &str, by: &str) -> ApiResult<usize> {
    let since = now_ms() - DAY_MS;
    let mine =
        doc! { "data.outreach.written": { "$elemMatch": { "by": by, "at": { "$gt": since } } } };
    let rows = store::find::<Found>(records, org, mine).await?;
    let all = rows.iter().flat_map(|r| &r.data.outreach.written);
    Ok(all.filter(|w| w.by == by && w.at > since).count())
}

/// Notes that somebody wrote to them, and when a reminder is due.
async fn written(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    waiting(records, org, id).await?;
    if today(records, org, by).await? >= DAILY {
        return Err(refuse(
            "You wrote to 20 people in the last 24 hours. Networks block accounts that write to more: go on tomorrow.",
        ));
    }
    let now = now_ms();
    let row = store::change::<Found>(records, org, id, |f| {
        let o = &mut f.outreach;
        o.due = WAIT.get(o.written.len()).map_or(0, |d| now + d * DAY_MS);
        o.written.push(Written {
            at: now,
            by: by.into(),
        });
    })
    .await?;
    Ok(row.json())
}

/// Whose reminder is due.
pub fn due() -> Document {
    doc! { "data.status": "new", "data.outreach.due": { "$gt": 0, "$lte": now_ms() } }
}

/// The index of the reminders that are due.
pub fn due_index() -> Document {
    doc! { "orgId": 1, "data.outreach.due": 1 }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/found-contacts/judge", post(judge_route))
        .route("/o/{org}/found-contacts/{id}/written", post(written_route))
}

async fn judge_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Ask>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&st, &h, &org).await?.email;
    judge(&st.records, &org, &i, &by).await.map(Json)
}

async fn written_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&st, &h, &org).await?.email;
    written(&st.records, &org, &id, &by).await.map(Json)
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct One {
    /// From list_found_contacts.
    found_id: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "judge_found_contacts",
            "Has AI say how well up to 10 found people fit what the team looks for, and draft a first message and a reminder for each. Nothing is sent.",
            |c: ToolCall, i: Ask| async move {
                judge(&c.state.records, &c.org, &i, &c.actor.email).await
            },
        ),
        McpTool::write(
            "mark_found_contact_written",
            "Notes that the caller wrote to a found person by hand in the network's app, at most 20 a day, and when a reminder is due.",
            |c: ToolCall, a: One| async move {
                written(&c.state.records, &c.org, &a.found_id, &c.actor.email).await
            },
        ),
    ]
}

/// The handle in the address of an Instagram profile; none for a post, a reel or a search.
pub fn instagram(link: &str) -> Option<String> {
    let url = url::Url::parse(link).ok()?;
    let host = url.host_str()?;
    if host != "instagram.com" && !host.ends_with(".instagram.com") {
        return None;
    }
    let mut parts = url.path_segments()?.filter(|p| !p.is_empty());
    let handle = parts.next()?.to_lowercase();
    let fits = handle.len() <= 30
        && handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'));
    let page = ["p", "reel", "reels", "tv", "explore", "stories", "accounts"];
    (fits && parts.next().is_none() && !page.contains(&handle.as_str())).then_some(handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, World, world_of};
    use axum::http::{Method, StatusCode};

    const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
    const LIST: &str = "/found-contacts";

    impl World {
        async fn waits(&self, query: &str) -> Value {
            let path = format!("{LIST}{query}");
            self.ok(&self.member, Method::GET, &path, None).await
        }
    }

    #[test]
    fn a_profile_has_a_handle_and_a_post_has_none() {
        let is = |l: &str| instagram(l).unwrap_or_default();
        assert_eq!(
            is("https://www.instagram.com/Blue.Yoga/?hl=en"),
            "blue.yoga"
        );
        for l in [
            "https://www.instagram.com/p/abc/",
            "https://www.instagram.com/explore/",
            "https://instagram.com/",
            "https://instagram.com/a-b/",
            "https://notinstagram.com/blue",
            "x",
        ] {
            assert_eq!(is(l), "", "{l}");
        }
    }

    #[tokio::test]
    async fn people_are_judged_written_to_and_reminded() {
        let w = world_of(true).await;
        w.h.connect_lookups(ORG, &["web"]);
        let ask = json!({ "source": "instagram", "what": "yoga studio", "area": "Berlin" });
        let search = format!("{LIST}/search");
        let pages = json!({ "items": [
            { "title": "Blue Yoga (@blue.yoga)", "link": "https://www.instagram.com/blue.yoga/", "snippet": "Yoga in Berlin" },
            { "title": "A reel", "link": "https://www.instagram.com/reel/1/", "snippet": "x" },
        ] });
        let (said, asked) = tokio::join!(
            w.ok(&w.owner, Method::POST, &search, Some(ask)),
            w.h.lookup_reply(ORG, Ok(pages))
        );
        assert_eq!(said, json!({ "added": 1, "again": 0 }));
        assert!(
            format!("{asked:?}").contains("site:instagram.com yoga studio Berlin"),
            "{asked:?}"
        );
        let one = w.waits("").await["items"][0].clone();
        assert_eq!(
            (&one["handle"], &one["network"], &one["source"]),
            (
                &json!("blue.yoga"),
                &json!("instagram"),
                &json!("instagram")
            )
        );
        let id = one["id"].as_str().unwrap();

        let judge = format!("{LIST}/judge");
        for bad in [
            json!({ "ids": [], "about": "x" }),
            json!({ "ids": [id], "about": " " }),
        ] {
            w.refused(&w.member, Method::POST, &judge, Some(bad), BAD)
                .await;
        }
        let said = |number: i64| {
            json!({ "people": [{ "number": number, "fit": 130, "why": "They teach yoga", "first_message": " Hello Blue Yoga ", "reminder": "Did you see it?" }] }).to_string()
        };
        for (number, status) in [(0, BAD), (1, StatusCode::OK)] {
            let words = said(number);
            let body = json!({ "ids": [id], "about": "Studios that want more guests" });
            let (r, _) = tokio::join!(
                w.call(&w.member, Method::POST, &judge, Some(body)),
                w.h.ai_reply(ORG, Ok(words.as_str()), 10)
            );
            assert_eq!(r.0, status, "{}", r.1);
        }
        let o = w.waits("?sort=fit").await["items"][0]["outreach"].clone();
        assert_eq!(
            (&o["fit"], &o["first"]),
            (&json!(100), &json!("Hello Blue Yoga"))
        );

        // Written twice, a reminder is due after each; after the third nobody is bothered again.
        let path = format!("{LIST}/{id}/written");
        let mut due = Vec::new();
        for _ in 0..3 {
            let v = w.ok(&w.member, Method::POST, &path, None).await;
            due.push(v["outreach"]["due"].as_i64().unwrap() / DAY_MS);
        }
        assert!(due[0] > 0 && due[1] > due[0] && due[2] == 0, "{due:?}");
        assert_eq!(w.waits("?view=due").await["total"], 0);
        store::change::<Found>(&w.h.records, ORG, id, |f| {
            f.outreach.due = 1;
            f.outreach.written = vec![
                Written {
                    at: now_ms(),
                    by: "sam@acme.com".into()
                };
                DAILY
            ];
        })
        .await
        .unwrap();
        let l = w.waits("?view=due").await;
        assert_eq!((&l["total"], &l["counts"]["due"]), (&json!(1), &json!(1)));
        let who = w.waits("").await["items"][0]["outreach"]["written"][0]["by"].clone();
        assert_eq!(who, "sam@acme.com");
        w.refused(&w.member, Method::POST, &path, None, BAD).await;
        w.foreign(Method::POST, &path, json!({})).await;
        w.h.drop().await;
    }
}
