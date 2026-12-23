//! The assistant end to end. The AI is played by `ai_reply`, so every test says what the model answers.

pub mod chat;
mod files;
mod help;
mod knowledge;
mod rules;
mod tools;
mod watch;

use super::*;
use portal_engine::testing::sso;

/// A model's answer as the assistant expects it, with some parts changed.
pub fn reply(parts: Value) -> String {
    let mut v = json!({ "answer": "Five days.", "sources": [], "tools": [], "confidence": 0.9, "onTopic": true, "resolved": true, "remember": [] });
    for (k, part) in parts.as_object().unwrap() {
        v[k] = part.clone();
    }
    v.to_string()
}

/// A model's answer that asks for one tool.
pub fn wants(tool: &str, arguments: Value) -> String {
    reply(
        json!({ "answer": "Let me look.", "tools": [{ "name": tool, "arguments": arguments.to_string() }] }),
    )
}

impl World {
    /// Asks, has the model give these answers one after the other, and reads the finished message.
    pub async fn ask(&self, who: &str, chat: &str, question: &str, answers: &[String]) -> Value {
        let (s, m) = self
            .post(
                who,
                "/assistant/questions",
                json!({ "chat": chat, "question": question }),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{m}");
        for a in answers {
            self.h.ai_reply(ORG, Ok(a), 100).await;
        }
        self.settled(who, &m).await
    }

    /// The message once the assistant is done with it.
    pub async fn settled(&self, who: &str, m: &Value) -> Value {
        for _ in 0..2400 {
            let (_, chat) = self
                .get(
                    who,
                    &format!("/assistant/chats/{}", m["chat"].as_str().unwrap()),
                )
                .await;
            let now = chat["messages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["id"] == m["id"])
                .unwrap()
                .clone();
            if now["status"] != "thinking" {
                return now;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("no answer came for {m}");
    }

    pub async fn article(&self, values: Value) -> Value {
        let mut v = json!({ "title": "Refunds", "body": "Refunds take five working days.", "status": "published" });
        for (k, part) in values.as_object().unwrap() {
            v[k] = part.clone();
        }
        let (s, a) = self.post(&self.admin, "/assistant/articles", v).await;
        assert_eq!(s, StatusCode::CREATED, "{a}");
        a
    }

    pub async fn set(&self, changes: Value) -> Value {
        let (_, now) = self.get(&self.admin, "/assistant/settings").await;
        let body = json!({ "changes": changes, "version": now["settings"]["version"] });
        let (s, saved) = self
            .call(&self.admin, Method::PUT, "/assistant/settings", Some(body))
            .await;
        assert_eq!(s, StatusCode::OK, "{saved}");
        saved["settings"].clone()
    }

    pub async fn audit(&self) -> Vec<String> {
        let (_, a) = self.get(&self.owner, "/assistant/audit?pageSize=100").await;
        a["items"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .map(|r| r["kind"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// Ravi runs another organization.
pub async fn other_org(w: &World) -> String {
    w.h.send(org_event("zen", 1, "Zen")).await;
    w.h.send(member_event("zen", "ravi@zen.com", "owner", &["ai"], 1))
        .await;
    sso("ravi@zen.com", false)
}
