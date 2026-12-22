//! How reels did once they were posted: the figures of the post a reel is linked to, which the social insight events
//! keep on the post, next to the average of the other reels that are linked to one.

use super::{REELS, Reel};
use crate::common::{every, live};
use crate::util::{num, round1, text};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

const FIGURES: [&str; 4] = ["views", "likes", "comments", "shares"];

fn figures(post: &RecordView) -> [f64; 4] {
    FIGURES.map(|k| num(&post.values, k).unwrap_or(0.0))
}

/// Likes, comments and shares for a hundred views; nothing before the first view.
fn rate(f: &[f64; 4]) -> Option<f64> {
    (f[0] > 0.0).then(|| round1((f[1] + f[2] + f[3]) / f[0] * 100.0))
}

fn metrics(f: &[f64; 4]) -> Value {
    json!({ "views": f[0], "likes": f[1], "comments": f[2], "shares": f[3], "rate": rate(f) })
}

async fn post_of(records: &Records, org: &str, r: &RecordView) -> Option<RecordView> {
    let id = text(&r.values, "post")?;
    live(records, org, "posts", &id).await.ok()
}

/// Every linked reel with its figures, and what they come to together.
async fn linked(records: &Records, org: &str) -> ApiResult<Vec<(RecordView, RecordView)>> {
    let mut out = Vec::new();
    for r in every(records, org, REELS).await? {
        if let Some(p) = post_of(records, org, &r).await {
            out.push((r, p));
        }
    }
    Ok(out)
}

pub async fn of_one(records: &Records, org: &str, reel: &Reel) -> ApiResult<Value> {
    let Some(post) = post_of(records, org, &reel.rec).await else {
        return Ok(json!({ "linked": false, "reel": reel.rec.id }));
    };
    let others: Vec<[f64; 4]> = linked(records, org)
        .await?
        .iter()
        .filter(|(r, _)| r.id != reel.rec.id)
        .map(|(_, p)| figures(p))
        .collect();
    let average = (!others.is_empty()).then(|| {
        let n = others.len() as f64;
        let mut sum = [0.0; 4];
        for f in &others {
            for (s, v) in sum.iter_mut().zip(f) {
                *s += v;
            }
        }
        sum.map(|s| round1(s / n))
    });
    let mine = figures(&post);
    Ok(json!({
        "linked": true, "reel": reel.rec.id,
        "post": { "id": post.id, "title": post.values.get("title"), "network": post.values.get("network"), "status": post.values.get("status"), "url": post.values.get("postUrl"), "publishedAt": post.values.get("publishedAt") },
        "metrics": metrics(&mine), "average": average.map(|a| metrics(&a)), "others": others.len(),
    }))
}

pub async fn of_all(records: &Records, org: &str) -> ApiResult<Value> {
    let all = linked(records, org).await?;
    let mut total = [0.0; 4];
    let mut rows: Vec<Value> = Vec::new();
    for (r, p) in &all {
        let f = figures(p);
        for (t, v) in total.iter_mut().zip(f) {
            *t += v;
        }
        rows.push(json!({ "id": r.id, "name": r.values.get("name"), "platform": r.values.get("platform"), "metrics": metrics(&f), "post": p.id }));
    }
    rows.sort_by(|a, b| {
        let v = |x: &Value| x["metrics"]["views"].as_f64().unwrap_or(0.0);
        v(b).total_cmp(&v(a))
    });
    Ok(json!({ "reels": rows, "total": metrics(&total), "count": all.len() }))
}
