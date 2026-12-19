//! Emails to applicants and partners. The portal sends nothing itself: `client.mails.created` asks Communications, marked
//! `secret`, so no other portal sees the code or what was said.

use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::mail::{button, escape};
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::tenancy;
use serde_json::json;

pub const MAILS: &str = "client.mails.created";

pub struct Letter {
    pub kind: &'static str,
    pub subject: String,
    pub lines: Vec<String>,
    /// The one thing to do next: a label and a path of this portal.
    pub link: Option<(&'static str, String)>,
}

pub async fn send(records: &Records, org: &str, to: &str, letter: Letter) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let name = tenancy::org_name(&records.db, org).await?;
    let mut body = format!("<h2>{}</h2>", escape(&name));
    for line in letter.lines.iter().filter(|l| !l.is_empty()) {
        body += &format!("<p>{}</p>", escape(line).replace('\n', "<br>"));
    }
    if let Some((label, path)) = &letter.link {
        body += &button(label, &format!("{}{path}", portal_url("client")));
    }
    let code = letter.kind == "code";
    let category = if code {
        "authentication"
    } else {
        "transactional"
    };
    let data = json!({
        "id": token(12), "title": format!("Email about {}", letter.kind), "source": null, "changed": [],
        "values": {
            "status": "queued", "channel": "email", "kind": letter.kind, "category": category, "email": to,
            "subject": format!("{name}: {}", letter.subject), "body": body, "secret": true,
        },
    });
    let ev = Envelope::new(MAILS, "client", org, crate::mirror::SYSTEM, 0, data);
    let outbox = records.db.collection(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}
