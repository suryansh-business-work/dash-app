//! What the screens and tools read of a meeting: the list with its four tabs, one meeting with its notes, the
//! searchable transcript and the activity trail. The same code answers a route and a tool.

use super::actions::{self, ACTIVE, LIVE, UPCOMING};
use super::notes::Notes;
use super::store::{self, MEETINGS};
use super::transcript::{Line, escape_regex};
use crate::desk::{Desk, pick};
use crate::util::{list, num, text, text_or};
use mongodb::bson::{Bson, Document, Regex, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const SIZES: [i64; 4] = [10, 25, 50, 100];
const LINE_PAGE: i64 = 100;

/// The statuses of a tab.
pub fn bucket(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "upcoming" => Some(&UPCOMING),
        "live" => Some(&LIVE),
        "completed" => Some(&["completed"]),
        "failed" => Some(&["failed", "cancelled"]),
        _ => None,
    }
}

fn whole(v: &Map<String, Value>, key: &str) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    num(v, key).map_or(0, |n| n as i64)
}

fn linked(v: &Map<String, Value>) -> Value {
    match text(v, "linkedId") {
        Some(id) => {
            json!({ "portal": text_or(v, "linkedPortal"), "module": text_or(v, "linkedModule"), "id": id,
            "label": text_or(v, "linkedLabel") })
        }
        None => Value::Null,
    }
}

impl Desk {
    /// A meeting as a row of the list.
    pub fn meeting_row(&self, m: &RecordView) -> Value {
        let v = &m.values;
        json!({
            "id": m.id, "version": m.version, "title": text_or(v, "title"), "status": text_or(v, "status"),
            "scheduledAt": text(v, "scheduledAt"), "language": text_or(v, "language"), "use": text_or(v, "use"),
            "owner": text_or(v, "owner"), "linked": linked(v), "guests": list(v, "guests"), "hasLink": text(v, "meetUrl").is_some(),
            "notesStatus": text_or(v, "notesStatus"), "transcriptFrom": text_or(v, "transcriptFrom"),
            "durationSeconds": whole(v, "durationSeconds"), "startedAt": text(v, "startedAt"), "endedAt": text(v, "endedAt"),
            "failureCode": text(v, "failureCode"), "failureReason": text(v, "failureReason"),
            "canChange": self.may_change(m), "createdAt": m.created_at, "updatedAt": m.updated_at,
        })
    }

    /// The meetings this person may list (narrowed to their own or the shared ones by `scope`), and the ids of those
    /// somebody shared with them.
    async fn visible(&self, scope: Option<&str>) -> ApiResult<(Document, HashSet<String>)> {
        let mut filter = doc! { "orgId": &self.org, "deletedAt": Bson::Null };
        let me = self.email.to_lowercase();
        let shared = self.shared_to_me().await?;
        match scope {
            Some("mine") => {
                filter.insert("values.owner", &me);
            }
            Some("shared") => {
                filter.insert("_id", doc! { "$in": shared.clone() });
                filter.insert("values.owner", doc! { "$ne": &me });
            }
            _ if !self.reads_all_meetings().await? => {
                filter.insert(
                    "$or",
                    vec![
                        doc! { "values.owner": &me },
                        doc! { "_id": { "$in": shared.clone() } },
                    ],
                );
            }
            _ => {}
        }
        Ok((filter, shared.into_iter().collect()))
    }

    /// The meetings of one tab, 0-based pages, with what each tab holds.
    pub async fn list_meetings(&self, q: &HashMap<String, String>) -> ApiResult<Value> {
        let (base, shared) = self.visible(pick(q, "scope")).await?;
        let tab = pick(q, "bucket").unwrap_or("upcoming");
        let statuses = bucket(tab).unwrap_or(&UPCOMING);
        let mut filter = base.clone();
        filter.insert("values.status", doc! { "$in": statuses.to_vec() });
        if let Some(words) = pick(q, "q") {
            let like = Regex {
                pattern: escape_regex(&words.chars().take(100).collect::<String>()),
                options: "i".into(),
            };
            filter.insert(
                "$and",
                vec![doc! { "$or": [
                    { "values.title": like.clone() },
                    { "values.linkedLabel": like.clone() },
                    { "values.owner": like },
                ] }],
            );
        }
        let size = pick(q, "pageSize")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|n| SIZES.contains(n))
            .unwrap_or(25);
        let page: u64 = pick(q, "page").and_then(|s| s.parse().ok()).unwrap_or(0);
        let all = self.records.coll(MEETINGS);
        let total = all.count_documents(filter.clone()).await?;
        let order = if tab == "upcoming" { 1 } else { -1 };
        let mut rows = all
            .find(filter)
            .sort(doc! { "values.scheduledAt": order, "createdAt": order })
            .skip(page * u64::try_from(size).unwrap_or(25))
            .limit(size)
            .await?;
        let mut items = Vec::new();
        while rows.advance().await? {
            let m = RecordView::from_doc(&rows.deserialize_current()?);
            let mut row = self.meeting_row(&m);
            row["sharedWithMe"] = shared.contains(&m.id).into();
            items.push(row);
        }
        let mut counts = Map::new();
        for name in ["upcoming", "live", "completed", "failed"] {
            let mut f = base.clone();
            f.insert(
                "values.status",
                doc! { "$in": bucket(name).unwrap_or(&[]).to_vec() },
            );
            counts.insert(name.into(), all.count_documents(f).await?.into());
        }
        Ok(
            json!({ "items": items, "total": total, "page": page, "pageSize": size, "counts": counts }),
        )
    }

    /// One meeting with its notes and where the capture stands.
    pub async fn meeting_detail(&self) -> ApiResult<Value> {
        let m = self.meeting_readable().await?;
        self.detail_of(&m).await
    }

    pub async fn detail_of(&self, m: &RecordView) -> ApiResult<Value> {
        let v = &m.values;
        let mut out = self.meeting_row(m);
        let lines = whole(v, "transcriptLines");
        let notes: Option<Notes> = store::read_notes(&self.records, &self.org, &m.id).await?;
        let s = super::settings::load(&self.records, &self.org).await?;
        let mut o = out.as_object_mut().map_or_else(Map::new, std::mem::take);
        o.insert("meetUrl".into(), text(v, "meetUrl").into());
        o.insert("consent".into(), json!({ "given": super::actions::consent_given(v), "by": text(v, "consentBy"), "at": text(v, "consentAt") }));
        o.insert("joinAttempts".into(), whole(v, "joinAttempts").into());
        o.insert(
            "stopRequested".into(),
            v.get("stopRequested")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                .into(),
        );
        o.insert("segmentsTotal".into(), whole(v, "segmentsTotal").into());
        o.insert("segmentsDone".into(), whole(v, "segmentsDone").into());
        o.insert("transcriptLines".into(), lines.into());
        o.insert(
            "transcriptPurgedAt".into(),
            text(v, "transcriptPurgedAt").into(),
        );
        o.insert("notesError".into(), text(v, "notesError").into());
        o.insert("reviewedBy".into(), text(v, "reviewedBy").into());
        o.insert("reviewedAt".into(), text(v, "reviewedAt").into());
        o.insert("admittedAt".into(), text(v, "admittedAt").into());
        o.insert("actions".into(), json!(actions::actions(v, lines)));
        o.insert(
            "notes".into(),
            serde_json::to_value(&notes).unwrap_or(Value::Null),
        );
        o.insert(
            "active".into(),
            ACTIVE.contains(&text_or(v, "status").as_str()).into(),
        );
        o.insert("transcriptDays".into(), s.transcript_days.into());
        let sharing = self.sharing_of(m, s.allow_sharing).await?;
        o.insert("sharedWithMe".into(), sharing["sharedWithMe"].clone());
        o.insert("sharing".into(), sharing);
        Ok(Value::Object(o))
    }

    /// The notes of a meeting.
    pub async fn read_notes_of(&self) -> ApiResult<Value> {
        let m = self.meeting_readable().await?;
        let notes = store::read_notes(&self.records, &self.org, &m.id).await?;
        Ok(
            json!({ "status": text_or(&m.values, "notesStatus"), "error": text(&m.values, "notesError"), "notes": notes,
            "reviewedBy": text(&m.values, "reviewedBy"), "reviewedAt": text(&m.values, "reviewedAt") }),
        )
    }

    fn line_json(l: &Line) -> Value {
        json!({ "seg": l.seg, "n": l.n, "startMs": l.start_ms, "endMs": l.end_ms, "speaker": l.speaker, "text": l.text })
    }

    /// A page (0-based) of the transcript, those lines that contain `q` when it is given.
    pub async fn read_transcript(&self, q: &HashMap<String, String>) -> ApiResult<Value> {
        let m = self.meeting_readable().await?;
        let page: u64 = pick(q, "page").and_then(|s| s.parse().ok()).unwrap_or(0);
        let (lines, total) = store::page_lines(
            &self.records,
            &self.org,
            &m.id,
            pick(q, "q").unwrap_or(""),
            page,
            LINE_PAGE,
        )
        .await?;
        Ok(json!({
            "items": lines.iter().map(Self::line_json).collect::<Vec<_>>(), "total": total, "page": page, "pageSize": LINE_PAGE,
            "purgedAt": text(&m.values, "transcriptPurgedAt"), "from": text_or(&m.values, "transcriptFrom"),
        }))
    }

    /// The trail of a meeting, newest first.
    pub async fn read_activity(&self) -> ApiResult<Value> {
        let m = self.meeting_readable().await?;
        let items = store::activity(&self.records, &self.org, &m.id).await?;
        Ok(json!({ "items": items }))
    }
}
