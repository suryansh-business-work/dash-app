//! What AI does in the reel studio: makes a reel from a prompt (scenes, words on screen, voiceover), and proposes
//! changes to a timeline that a person looks at as a list of changes before they take them. AI never saves a reel; it
//! answers with a plan, and the same checks that guard every timeline guard what it plans.

use super::timeline::{Change, Clip, Op, Timeline};
use super::{Begin, Reel, Saved, begin, load, save_timeline};
use crate::ai_studio::{ask_as, brief};
use crate::common::{fields, refuse};
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const MOST_SCENES: usize = 12;
const MOST_OPS: usize = 30;

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::user(
            "reel-create",
            "Reel from a prompt",
            "Plan a short reel of about {{seconds}} seconds for {{platform}} ({{shape}} picture) about:\n{{brief}}\n\n\
             Give it a name of up to 60 characters, a caption for the post, and 3 to 8 scenes. Each scene says what the \
             picture shows (\"label\", plain words, so somebody can find or film it), the words on the screen (\"text\", at \
             most 40 characters, empty when none), the sentence a voice says (\"narration\") and how many seconds it lasts \
             (\"seconds\", 1 to 15). Together the scenes last about {{seconds}} seconds.",
        )
        .describe("A first plan of a reel, from a short prompt.")
        .require(&["brief", "seconds", "platform", "shape"]),
        PromptDef::user(
            "reel-edit",
            "Reel edit",
            "This is the timeline of a reel. Times are in milliseconds, \"x\" and \"y\" are percent of the picture.\n{{timeline}}\n\n\
             What the person asks:\n{{request}}\n\nAnswer with a one-sentence \"summary\" and the \"ops\" that do it, from \
             nothing up to {{most}}. An op has \"op\": add_clip (with \"track\": an id or video, audio or text, and \
             \"text\" for words, \"label\" for what a picture should show, \"start\", \"duration\"), update_clip (with \"id\" \
             and only what changes), remove_clip (with \"id\"), set_aspect (\"value\": 9:16, 1:1, 4:5 or 16:9) or \
             set_script (\"value\": the voiceover script). Change only what was asked. Ask for nothing you cannot do: \
             when the request is not about the timeline, answer with no ops and say so in the summary.",
        )
        .describe("Changes to a reel's timeline from a chat message.")
        .require(&["timeline", "request", "most"]),
    ]
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Scene {
    label: String,
    text: String,
    narration: String,
    seconds: f64,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Made {
    name: String,
    caption: String,
    scenes: Vec<Scene>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Edit {
    summary: String,
    ops: Vec<Op>,
}

/// One scene of a plan somebody else made: a person's own AI app, working through the tools.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct PlannedScene {
    /// What the picture shows, in plain words.
    pub label: String,
    /// The words on the screen, at most 60 characters; empty for none.
    #[serde(default)]
    pub text: String,
    /// The sentence a voice says; its subtitles are made from it. Empty for none.
    #[serde(default)]
    pub narration: String,
    /// How long it lasts, 1 to 15.
    pub seconds: f64,
    /// The https address of its picture or video: best the `url` of a file from list_reel_library, because the renderer
    /// takes files of this platform only. Empty: add it later.
    #[serde(default)]
    pub media_url: String,
}

/// A whole plan of a reel, ready to become one. No AI of the organization is asked.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct PlanIn {
    /// Up to 60 characters.
    pub name: String,
    #[serde(default)]
    pub caption: String,
    /// 1 to 12 scenes, in order.
    pub scenes: Vec<PlannedScene>,
    /// 9:16 (when left out), 1:1, 4:5 or 16:9.
    #[serde(default)]
    pub aspect: Option<String>,
    #[serde(default)]
    pub platform: String,
}

/// What somebody asks for.
pub struct Wish<'a> {
    pub prompt: &'a str,
    pub aspect: &'a str,
    pub seconds: i64,
    pub platform: &'a str,
}

/// The timeline of a plan: a picture clip per scene (without media: the person finds or films it), the words on the
/// screen, and the narration with subtitles that follow each scene.
fn plan(made: &Made) -> (Timeline, Vec<String>) {
    let mut t = Timeline::blank("9:16");
    let mut at = 0i64;
    let mut said = Vec::new();
    for (n, s) in made.scenes.iter().take(MOST_SCENES).enumerate() {
        let ms = (s.seconds.clamp(1.0, 15.0) * 1000.0) as i64;
        t.tracks[0].clips.push(Clip {
            id: format!("c{}", n * 2 + 1),
            kind: "video".into(),
            label: s.label.trim().chars().take(120).collect(),
            start: at,
            duration: ms,
            volume: 1.0,
            ..Clip::default()
        });
        let words: String = s.text.trim().chars().take(60).collect();
        if !words.is_empty() {
            t.tracks[2].clips.push(Clip {
                id: format!("c{}", n * 2 + 2),
                kind: "text".into(),
                text: words,
                start: at,
                duration: ms,
                ..Clip::default()
            });
        }
        let line = s.narration.trim();
        if !line.is_empty() {
            t.subtitles.extend(super::voice::spread(line, at, at + ms));
            said.push(line.to_owned());
        }
        at += ms;
    }
    t.voice.script = said.join(" ");
    (t, said)
}

/// A new reel from a plan that is there already: the same timeline [`create`] makes of an AI's answer, with the media
/// the scenes name. It needs no AI key, because whoever wrote the plan did the thinking.
pub async fn from_plan(records: &Records, org: &str, p: PlanIn, by: &str) -> ApiResult<Reel> {
    let shape = p.aspect.as_deref().unwrap_or("9:16");
    if p.scenes.is_empty() || p.scenes.len() > MOST_SCENES {
        return Err(fields(&[("scenes", "Give 1 to 12 scenes")]));
    }
    if p.scenes.iter().any(|s| !(1.0..=15.0).contains(&s.seconds)) {
        return Err(fields(&[("scenes", "A scene lasts 1 to 15 seconds")]));
    }
    let mut media = Vec::new();
    for s in &p.scenes {
        let source = match s.media_url.trim() {
            "" => None,
            url => Some(super::library::from_url(url, &s.label)?),
        };
        if source
            .as_ref()
            .is_some_and(|m| m.mime.starts_with("audio/"))
        {
            return Err(fields(&[(
                "scenes",
                "A scene shows a picture or a video, not a sound",
            )]));
        }
        media.push(source);
    }
    let scenes = p.scenes.into_iter().map(|s| Scene {
        label: s.label,
        text: s.text,
        narration: s.narration,
        seconds: s.seconds,
    });
    let made = Made {
        name: p.name,
        caption: p.caption,
        scenes: scenes.collect(),
    };
    let (mut t, _) = plan(&made);
    for (clip, source) in t.tracks[0].clips.iter_mut().zip(media) {
        if source
            .as_ref()
            .is_some_and(|m| m.mime.starts_with("image/"))
        {
            clip.kind = "image".into();
        }
        clip.source = source;
    }
    let b = Begin {
        name: &made.name,
        aspect: shape,
        platform: &p.platform,
        caption: &made.caption,
        origin: "ai-create",
        note: "Made from a plan of an AI app",
    };
    begin(records, org, &b, t, Map::new(), by).await
}

/// A new reel from a prompt, or a new version of `into`.
pub async fn create(
    records: &Records,
    org: &str,
    w: &Wish<'_>,
    into: Option<&Reel>,
    by: &str,
) -> ApiResult<Reel> {
    let wanted = brief(w.prompt, "prompt")?;
    if !super::timeline::ASPECTS.contains(&w.aspect) {
        return Err(fields(&[("aspect", "Pick a shape")]));
    }
    if !(5..=180).contains(&w.seconds) {
        return Err(fields(&[("seconds", "Pick between 5 and 180 seconds")]));
    }
    super::platform_ok(w.platform)?;
    let platform = crate::planner::rule(w.platform).map_or("a social network", |n| n.name);
    let ask = ask_as(records, org, "social-rules", "reel-create", by)
        .await?
        .var("brief", wanted)
        .var("seconds", w.seconds)
        .var("platform", platform)
        .var("shape", w.aspect);
    let made: Made = crate::spend::ask_json(records, org, "reel-create", by, ask).await?;
    if made.scenes.is_empty() {
        return Err(refuse("The AI answer had no scenes. Try again."));
    }
    let (mut t, _) = plan(&made);
    t.aspect = w.aspect.to_owned();
    match into {
        Some(reel) => {
            let s = Saved {
                rev: None,
                origin: "ai-create",
                note: "Made with AI from a prompt",
                by,
            };
            save_timeline(records, org, reel, t, &s).await
        }
        None => {
            let name: String = made.name.trim().chars().take(60).collect();
            let name = if name.is_empty() {
                "New reel".to_owned()
            } else {
                name
            };
            let limit = crate::planner::rule(w.platform).map_or(5000, |n| n.max.min(5000));
            let caption: String = made.caption.trim().chars().take(limit).collect();
            let note = "Made with AI from a prompt";
            let b = Begin {
                name: &name,
                aspect: w.aspect,
                platform: w.platform,
                caption: &caption,
                origin: "ai-create",
                note,
            };
            begin(records, org, &b, t, Map::new(), by).await
        }
    }
}

/// What the timeline looks like to AI: ids, times and words; not the addresses of media.
fn compact(t: &Timeline) -> Value {
    let tracks: Vec<Value> = t
        .tracks
        .iter()
        .map(|tr| {
            let clips: Vec<Value> = tr
                .clips
                .iter()
                .map(|c| {
                    let media = c.source.as_ref().map(|s| s.name.clone());
                    json!({ "id": c.id, "kind": c.kind, "start": c.start, "duration": c.duration, "text": c.text, "label": c.label, "media": media })
                })
                .collect();
            json!({ "id": tr.id, "kind": tr.kind, "clips": clips })
        })
        .collect();
    json!({ "aspect": t.aspect, "tracks": tracks, "voiceScript": t.voice.script, "durationMs": t.duration() })
}

/// What AI would change, as the words of each change and the timeline that comes of it. Nothing is saved.
pub async fn propose(
    records: &Records,
    org: &str,
    id: &str,
    request: &str,
    by: &str,
) -> ApiResult<Value> {
    let wanted = brief(request, "message")?;
    let reel = load(records, org, id).await?;
    let ask = ask_as(records, org, "social-rules", "reel-edit", by)
        .await?
        .var("timeline", compact(&reel.timeline).to_string())
        .var("request", wanted)
        .var("most", MOST_OPS);
    let edit: Edit = crate::spend::ask_json(records, org, "reel-edit", by, ask).await?;
    let summary: String = edit.summary.trim().chars().take(500).collect();
    if edit.ops.is_empty() {
        return Ok(
            json!({ "summary": summary, "ops": [], "changes": [], "rev": super::version_of(&reel.rec) }),
        );
    }
    let ops: Vec<Op> = edit.ops.into_iter().take(MOST_OPS).collect();
    let (after, changes) = reel
        .timeline
        .apply(&ops)
        .map_err(|why| refuse(format!("AI proposed something that does not fit: {why}")))?;
    Ok(json!({
        "summary": summary, "ops": ops, "changes": changes, "rev": super::version_of(&reel.rec),
        "durationMs": after.duration(), "timeline": after,
    }))
}

/// Takes what was proposed: the same operations, applied again to the reel as it is now.
pub async fn accept(
    records: &Records,
    org: &str,
    id: &str,
    ops: &[Op],
    rev: Option<i64>,
    by: &str,
) -> ApiResult<Value> {
    if ops.is_empty() || ops.len() > MOST_OPS {
        return Err(refuse("There is nothing to take."));
    }
    let reel = load(records, org, id).await?;
    let (after, changes): (Timeline, Vec<Change>) = reel.timeline.apply(ops).map_err(refuse)?;
    let s = Saved {
        rev,
        origin: "chat-edit",
        note: "Changed by chat with AI",
        by,
    };
    let saved = save_timeline(records, org, &reel, after, &s).await?;
    Ok(json!({ "reel": saved.rec.json(), "timeline": saved.timeline, "changes": changes }))
}
