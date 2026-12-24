//! Upload checks at work: the notice people see where they upload, the prompt an image is judged with, and filing the
//! model's verdict on one. The rules for both are in `monitor`.

use crate::desk::{Desk, checked, now_iso, obj};
use crate::monitor;
use crate::util::{text, text_or};
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const IMAGE_PROMPT_KEY: &str = "monitoring.image-check";

fn default_monitoring() -> Map<String, Value> {
    obj(json!({
        "name": "default",
        "autoCheck": false,
        "chipEnabled": true,
        "chipLabel": "AI checks uploads",
        "dialogTitle": "How uploaded images are checked",
        "dialogIntro": "Images you upload are checked by an AI model for content that breaks the rules. Most uploads go through at once.",
        "dialogPoints": "Low risk images are published straight away.\nImages that may break the rules wait for a person to look.\nNothing is shared outside the organization.",
        "dialogFootnote": "A person makes the final call on anything the model flags.",
        "dismissLabel": "Got it",
        "scanModel": null,
        "imagePrompt": null,
    }))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VerdictInput {
    pub content: String,
    pub failed: bool,
    pub error: String,
    pub model: String,
    pub duration_ms: Option<f64>,
}

impl Desk {
    async fn monitoring(&self) -> ApiResult<Option<RecordView>> {
        Ok(self.every("monitoring-settings").await?.into_iter().next())
    }

    pub async fn monitoring_settings(&self) -> ApiResult<Value> {
        let saved = self.monitoring().await?;
        let mut values = default_monitoring();
        if let Some(s) = &saved {
            values.extend(s.values.clone());
        }
        let prompt = match text(&values, "imagePrompt") {
            Some(id) => self.records.get(&self.org, "prompts", &id).await?,
            None => None,
        };
        let body = prompt
            .filter(|p| p.deleted_at.is_none())
            .map(|p| text_or(&p.values, "prompt"));
        Ok(json!({
            "id": saved.as_ref().map(|s| &s.id),
            "version": saved.as_ref().map(|s| s.version),
            "values": values,
            "imagePromptText": body.unwrap_or_default(),
        }))
    }

    /// The notice as every member sees it where pictures are checked; an empty text is the usual one.
    pub async fn upload_notice(&self) -> ApiResult<Value> {
        let usual = default_monitoring();
        let saved = self.monitoring().await?.map(|s| s.values);
        let saved = saved.unwrap_or_default();
        let say = |key: &str| text(&saved, key).unwrap_or_else(|| text_or(&usual, key));
        // Texts that were cleared on purpose stay away.
        let kept = |key: &str| match saved.contains_key(key) {
            true => text_or(&saved, key),
            false => text_or(&usual, key),
        };
        let points = kept("dialogPoints");
        let points: Vec<&str> = points
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        Ok(json!({
            "shown": saved.get("chipEnabled").and_then(Value::as_bool) != Some(false),
            "label": say("chipLabel"), "title": say("dialogTitle"), "intro": kept("dialogIntro"), "points": points,
            "footnote": kept("dialogFootnote"), "close": say("dismissLabel"),
        }))
    }

    /// Save the notice and the image prompt. The prompt text lives in the library (`monitoring.image-check`), so its
    /// versions and approval work like every other prompt's.
    pub async fn save_monitoring(&self, input: &Map<String, Value>) -> ApiResult<Value> {
        checked(monitor::check_settings(input))?;
        let mut values: Map<String, Value> = [
            "autoCheck",
            "chipEnabled",
            "chipLabel",
            "dialogTitle",
            "dialogIntro",
            "dialogPoints",
            "dialogFootnote",
            "dismissLabel",
            "scanModel",
        ]
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), input.get(*key)?.clone())))
        .collect();
        if let Some(body) = input.get("imagePromptText").and_then(Value::as_str) {
            let prompt = self.save_image_prompt(body.trim()).await?;
            values.insert("imagePrompt".into(), prompt.id.into());
        }
        match self.monitoring().await? {
            Some(current) => self.patch("monitoring-settings", &current, values).await?,
            None => {
                let mut all = default_monitoring();
                all.extend(values);
                self.create("monitoring-settings", &all).await?
            }
        };
        self.monitoring_settings().await
    }

    async fn save_image_prompt(&self, body: &str) -> ApiResult<RecordView> {
        let key = obj(json!({ "key": IMAGE_PROMPT_KEY }));
        let found = self.records.all(&self.org, "prompts", &key).await?;
        if let Some(p) = found.first() {
            return self.change_prompt(p, obj(json!({ "prompt": body }))).await;
        }
        let new = json!({
            "title": "Image upload check", "key": IMAGE_PROMPT_KEY, "kind": "feature", "role": "system",
            "category": "moderation", "prompt": body, "defaultPrompt": body, "status": "approved",
        });
        self.create("prompts", &obj(new)).await
    }

    /// File the model's verdict on an uploaded image. An answer that is not a strict verdict fails the check rather
    /// than guessing a risk.
    pub async fn file_verdict(&self, input: &VerdictInput) -> ApiResult<RecordView> {
        let check = self.one("checks", "upload check").await?;
        let verdict = (!input.failed)
            .then(|| monitor::parse_verdict(&input.content))
            .flatten();
        let model = input.model.trim();
        let mut values = obj(json!({
            "model": (!model.is_empty()).then_some(model),
            "durationMs": input.duration_ms.map(|d| d.max(0.0).round()),
            "checkedAt": now_iso(),
        }));
        values.extend(obj(match verdict {
            Some(v) => {
                json!({ "status": "completed", "risk": v.risk, "action": monitor::action_for(&v.risk), "summary": v.summary, "error": null })
            }
            None => {
                let error = match input.error.trim() {
                    "" => "The model did not give a verdict.",
                    why => why,
                };
                json!({ "status": "failed", "error": error })
            }
        }));
        self.patch("checks", &check, values).await
    }
}
