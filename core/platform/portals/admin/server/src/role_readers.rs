//! What a role's "View" means in the other portals: Admin tells every portal which members may only read there
//! (`admin.role-readers.snapshot`, kept by the engine's `access.rs`), whenever a role or who holds it changes, and to a
//! portal that starts. With them go the members whose level is Manage: a portal that is run by such people (its
//! `portal.json` says `"roleManagers": true`, like HR and Legal) treats them as it does owners and admins. Of several roles the strongest level counts. A portal no role names stays as it was: roles take
//! nothing away that they do not speak of.

use crate::people::PROFILES;
use crate::rbac;
use crate::roles::{self, Matrix};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::access::{self, BY_ROLE};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

pub fn bindings() -> [String; 2] {
    ["roles", PROFILES].map(|m| format!("admin.{m}.*"))
}

/// Did a change of a role or a profile move what somebody may do?
pub fn heard(ev: &Envelope) -> bool {
    let of = |m: &str| {
        ev.kind
            .strip_prefix("admin.")
            .is_some_and(|k| k.starts_with(m))
    };
    let moved = |fields: &[&str]| {
        let changed = ev.data["changed"].as_array();
        !ev.kind.ends_with(".updated")
            || changed.is_none_or(|c| {
                c.iter()
                    .any(|f| fields.contains(&f.as_str().unwrap_or_default()))
            })
    };
    (of("roles.") && moved(&["permissions", "status"]))
        || (of(&format!("{PROFILES}.")) && moved(&["roles"]))
}

/// The members, per portal, whose strongest level there is `level`.
fn at_level(
    level: &str,
    levels: &HashMap<String, Matrix>,
    held: &[(String, Vec<String>)],
) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (email, keys) in held {
        let mine: Vec<Matrix> = keys.iter().filter_map(|k| levels.get(k)).cloned().collect();
        let mut portals: Vec<&String> = mine.iter().flat_map(BTreeMap::keys).collect();
        portals.sort_unstable();
        portals.dedup();
        for portal in portals {
            if rbac::effective(&mine, portal) == level {
                out.entry(portal.clone()).or_default().push(email.clone());
            }
        }
    }
    out
}

/// Tells every portal who only reads there and who manages it, as it is now.
pub async fn tell(records: &Records, org: &str) -> ApiResult<()> {
    // Its moment is from before the reading, so an older picture never wins over a newer one.
    let mut ev = Envelope::new(BY_ROLE, &records.def.id, org, "", 0, Value::Null);
    let all = Map::new();
    let levels = records.all(org, "roles", &all).await?;
    let levels = levels.iter().map(|r| {
        let key = crate::routes::str_of(&r.values, "key").to_owned();
        (key, roles::opens(&r.values))
    });
    let held = records.all(org, PROFILES, &all).await?;
    let held: Vec<(String, Vec<String>)> = held
        .iter()
        .map(|p| {
            let email = crate::routes::str_of(&p.values, "email").to_lowercase();
            (email, crate::people::strings(p.values.get("roles")))
        })
        .collect();
    let levels = levels.collect();
    let values = json!({
        "readers": at_level("view", &levels, &held), "managers": at_level("manage", &levels, &held),
    });
    ev.data = json!({ "title": "Roles", "values": values });
    let kept = access::on_event(records, &ev).await;
    kept.map_err(|e| ApiError::internal(&e))?;
    if records.events {
        let outbox = records.db.collection::<Document>(OUTBOX);
        outbox.insert_one(ev.outbox_doc()).await?;
        records.outbox_ready.notify_one();
    }
    Ok(())
}

/// [`tell`] for every organization where somebody holds a role.
pub async fn tell_all(records: &Records) -> ApiResult<()> {
    let holding = doc! { "deletedAt": Bson::Null, "values.roles.0": { "$exists": true } };
    for org in records.coll(PROFILES).distinct("orgId", holding).await? {
        tell(records, org.as_str().unwrap_or_default()).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strongest_role_counts_and_only_looking_is_told() {
        let matrix = |v: Value| rbac::parse(Some(&json!(v.to_string())));
        let levels = HashMap::from([
            (
                "looks".to_owned(),
                matrix(json!({ "crm": "view", "hr": "view" })),
            ),
            (
                "sells".to_owned(),
                matrix(json!({ "crm": "edit", "hr": "manage" })),
            ),
        ]);
        let held = [
            ("a@x.co", vec!["looks", "gone"]),
            ("b@x.co", vec!["looks", "sells"]),
            ("c@x.co", vec![]),
        ];
        let held = held.map(|(who, keys)| {
            (
                who.to_owned(),
                keys.into_iter().map(str::to_owned).collect(),
            )
        });
        let told = at_level("view", &levels, &held);
        assert_eq!(told["crm"], ["a@x.co"]);
        assert_eq!(told["hr"], ["a@x.co"]);
        assert_eq!(told.len(), 2);
        let told = at_level("manage", &levels, &held);
        assert_eq!((&told["hr"][0], told.len()), (&"b@x.co".to_owned(), 1));
    }

    #[test]
    fn hears_only_what_moves_a_level() {
        let ev = |kind: &str, changed: Value| {
            Envelope::new(kind, "admin", "acme", "x", 0, json!({ "changed": changed }))
        };
        assert!(heard(&ev("admin.roles.updated", json!(["permissions"]))));
        assert!(heard(&ev("admin.roles.deleted", json!([]))));
        assert!(heard(&ev(
            "admin.member-profiles.updated",
            json!(["roles"])
        )));
        assert!(!heard(&ev(
            "admin.member-profiles.updated",
            json!(["phone"])
        )));
        assert!(!heard(&ev("admin.role-history.created", json!([]))));
    }
}
