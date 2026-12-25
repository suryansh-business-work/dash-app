//! The dashboard of stored files, from what every portal tells about its files (`<portal>.files.*`): how much is stored,
//! where, and of which kind. Of a file only its size and kind are kept, never its name, its owner or its address.

use crate::business::{Board, top_slices};
use crate::departments::{count, down, line, made, parts, sums, table, trend, up};
use crate::facts::{FACTS, FILES, Fact, Telling};
use crate::period::Window;
use crate::store::{self, s};
use crate::worktime::words;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use std::collections::{BTreeMap, HashMap};

pub const AREA: &str = "files";
const MB: f64 = 1_048_576.0;

/// The kind of a file by its MIME type.
fn kind_of(mime: &str) -> &'static str {
    match mime.split('/').next().unwrap_or_default() {
        "image" => "images",
        "video" => "videos",
        "audio" => "sound",
        "text" => "documents",
        _ if ["zip", "tar", "rar", "7z"].iter().any(|a| mime.contains(a)) => "archives",
        "application" => "documents",
        _ => "other",
    }
}

/// Keeps the size and kind of a file any portal told about.
pub async fn hear(db: &Database, ev: &Envelope) -> Result<(), String> {
    let Some((of, what)) = ev.kind.rsplit_once('.') else {
        return Ok(());
    };
    if of != format!("{}.files", ev.source)
        || ev.org_id.is_empty()
        || !matches!(what, "created" | "updated" | "deleted")
    {
        return Ok(());
    }
    let Some(id) = ev.data["id"].as_str() else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let mime = v["mime"].as_str().unwrap_or_default();
    let values = doc! {
        "portal": &ev.source, "kind": kind_of(mime), "size": v["size"].as_f64().unwrap_or_default(),
    };
    let telling = Telling {
        of: FILES,
        id: &format!("{}:{id}", ev.source),
        what,
        values,
        person: String::new(),
        happens: false,
    };
    telling.keep(db, ev).await
}

/// The files there are now of one portal and kind.
#[derive(Debug, Clone, PartialEq)]
struct Pile {
    portal: String,
    kind: String,
    files: f64,
    bytes: f64,
}

async fn piles(db: &Database, org: &str) -> Result<Vec<Pile>, mongodb::error::Error> {
    let rows: Vec<Document> = store::coll(db, FACTS)
        .aggregate([
            doc! { "$match": { "orgId": org, "of": FILES, "gone": { "$ne": true } } },
            doc! { "$group": {
                "_id": { "portal": "$v.portal", "kind": "$v.kind" }, "files": { "$sum": 1.0 }, "bytes": { "$sum": "$v.size" },
            } },
        ])
        .await?
        .try_collect()
        .await?;
    let of = |d: &Document| {
        let id = d.get_document("_id").cloned().unwrap_or_default();
        let n = |k: &str| d.get_f64(k).unwrap_or_default();
        Pile {
            portal: s(&id, "portal"),
            kind: s(&id, "kind"),
            files: n("files"),
            bytes: n("bytes"),
        }
    };
    Ok(rows.iter().map(of).collect())
}

fn mb(bytes: f64) -> f64 {
    (bytes / MB * 100.0).round() / 100.0
}

fn size(list: &[&Fact]) -> f64 {
    mb(list.iter().filter_map(|f| f.num("size")).sum())
}

fn board(piles: &[Pile], [now, before]: [&[Fact]; 2], w: &Window) -> Board {
    let (now, before): (Vec<&Fact>, Vec<&Fact>) = (now.iter().collect(), before.iter().collect());
    let both = |f: &dyn Fn(&[&Fact]) -> f64| [Some(f(&now)), Some(f(&before))];
    let all = |of: fn(&Pile) -> f64| piles.iter().map(of).sum::<f64>();
    let large = |l: &[&Fact]| count(l, |f| f.num("size").is_some_and(|n| n >= 10.0 * MB));
    let tiles = vec![
        up(
            "files-size",
            "Stored (MB)",
            "number",
            [Some(mb(all(|p| p.bytes))), None],
            "Of every portal, now.",
        ),
        up(
            "files-count",
            "Files",
            "number",
            [Some(all(|p| p.files)), None],
            "Of every portal, now.",
        ),
        up(
            "files-new",
            "New files",
            "number",
            both(&|l| l.len() as f64),
            "Added in the period and still there.",
        ),
        up(
            "files-new-size",
            "Added (MB)",
            "number",
            both(&size),
            "The size of the new files.",
        ),
        down(
            "files-large",
            "New files over 10 MB",
            "number",
            both(&large),
            "Shrinking them saves the most.",
        ),
    ];
    let added = now
        .iter()
        .filter_map(|f| Some((f.created?, f.num("size")? / MB)));
    let by = |of: fn(&Pile) -> &str| {
        let mut out: HashMap<String, f64> = HashMap::new();
        for p in piles {
            *out.entry(of(p).to_owned()).or_default() += p.bytes / MB;
        }
        top_slices(out, 10, words)
    };
    let mut portals: BTreeMap<String, Vec<&Pile>> = BTreeMap::new();
    for p in piles {
        portals.entry(words(&p.portal)).or_default().push(p);
    }
    let new = sums(now.iter().copied(), |f| {
        (words(f.text("portal")), f.num("size").unwrap_or(0.0))
    });
    let rows = table(
        "By portal",
        &[
            ("Stored (MB)", "number"),
            ("Files", "number"),
            ("Average file (MB)", "number"),
            ("Added (MB)", "number"),
        ],
        portals,
        |l| {
            let (bytes, files): (f64, f64) = (
                l.iter().map(|p| p.bytes).sum(),
                l.iter().map(|p| p.files).sum(),
            );
            let added = new.get(&words(&l[0].portal)).copied().unwrap_or(0.0);
            vec![
                Some(mb(bytes)),
                Some(files),
                Some(mb(bytes / files)),
                Some(mb(added)),
            ]
        },
    );
    Board {
        tiles,
        trends: vec![trend(
            "files-days",
            "Added per day (MB)",
            "number",
            vec![line("added", "Added", added, w)],
            w,
        )],
        breakdowns: vec![
            parts(
                "files-portals",
                "Stored by portal (MB)",
                "number",
                by(|p| &p.portal),
            ),
            parts(
                "files-kinds",
                "Stored by kind (MB)",
                "number",
                by(|p| &p.kind),
            ),
        ],
        table: rows,
    }
}

pub async fn files(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let [now, before] = made(db, org, FILES, w).await?;
    Ok(board(&piles(db, org).await?, [&now, &before], w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, value};
    use serde_json::json;

    #[test]
    fn files_are_added_up_by_portal_and_kind() {
        assert_eq!(
            [
                "image/png",
                "video/mp4",
                "audio/ogg",
                "text/csv",
                "application/pdf",
                "application/zip",
                "font/woff"
            ]
            .map(kind_of),
            [
                "images",
                "videos",
                "sound",
                "documents",
                "documents",
                "archives",
                "other"
            ]
        );
        let pile = |portal: &str, kind: &str, files, mbs: f64| Pile {
            portal: portal.into(),
            kind: kind.into(),
            files,
            bytes: mbs * MB,
        };
        let all = [
            pile("hr", "documents", 2.0, 4.0),
            pile("marketing", "videos", 1.0, 30.0),
            pile("hr", "images", 2.0, 2.0),
        ];
        let new = fact(
            3,
            json!({ "portal": "marketing", "kind": "videos", "size": 30.0 * MB }),
        );
        let b = board(&all, [&[new], &[]], &fortnight());
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (of("files-size"), of("files-count"), of("files-large")),
            (Some(36.0), Some(5.0), Some(1.0))
        );
        assert_eq!(b.trends[0].series[0].values.iter().sum::<f64>(), 30.0);
        let t = b.table.unwrap();
        assert_eq!(
            t.rows[0],
            (
                "Marketing".into(),
                [30.0, 1.0, 30.0, 30.0].map(Some).to_vec()
            )
        );
        assert_eq!(
            t.rows[1],
            ("Hr".into(), [6.0, 4.0, 1.5, 0.0].map(Some).to_vec())
        );
    }
}
