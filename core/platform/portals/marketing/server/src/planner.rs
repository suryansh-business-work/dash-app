//! The rules of the social post planner, without a database: what each network takes, the organization's posting
//! times, labels, hashtag groups and weekly goals, the next free times, the times that worked best, and the figures
//! a post is compared with.

use crate::util::{
    DAY_MS, HOUR_MS, MINUTE_MS, hour_of, instant, list, num, parse_instant, round1, text,
};
use portal_engine::mcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What one network takes.
pub struct Rule {
    pub id: &'static str,
    pub name: &'static str,
    pub max: usize,
    /// "any" (an image or a video), "video" or "" (none needed).
    pub media: &'static str,
    pub text: bool,
    /// What it can be: "post", "carousel", "reel" or "story".
    pub formats: &'static [&'static str],
    /// The most pictures and videos of a carousel.
    pub most: usize,
    /// A carousel takes pictures only.
    pub pictures: bool,
    /// A first comment can be written under the post.
    pub comment: bool,
    /// A published post can be deleted from here.
    pub removable: bool,
}

const ALL: [&str; 4] = ["post", "carousel", "reel", "story"];

pub const RULES: [Rule; 6] = [
    Rule {
        id: "instagram",
        name: "Instagram",
        max: 2200,
        media: "any",
        text: false,
        formats: &ALL,
        most: 10,
        pictures: false,
        comment: true,
        removable: false,
    },
    Rule {
        id: "facebook",
        name: "Facebook",
        max: 63_206,
        media: "",
        text: false,
        formats: &ALL,
        most: 10,
        pictures: true,
        comment: true,
        removable: true,
    },
    Rule {
        id: "threads",
        name: "Threads",
        max: 500,
        media: "",
        text: false,
        formats: &["post", "carousel"],
        most: 20,
        pictures: false,
        comment: true,
        removable: true,
    },
    Rule {
        id: "youtube",
        name: "YouTube",
        max: 5000,
        media: "video",
        text: true,
        formats: &["post", "reel"],
        most: 1,
        pictures: false,
        comment: false,
        removable: true,
    },
    Rule {
        id: "linkedin",
        name: "LinkedIn",
        max: 3000,
        media: "",
        text: true,
        formats: &["post", "carousel"],
        most: 20,
        pictures: true,
        comment: true,
        removable: true,
    },
    Rule {
        id: "x",
        name: "X",
        max: 280,
        media: "",
        text: false,
        formats: &["post", "carousel", "reel"],
        most: 4,
        pictures: true,
        comment: true,
        removable: true,
    },
];

pub fn rule(network: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.id == network)
}

/// The rules as the composer reads them.
pub fn rules_json() -> Value {
    RULES
        .iter()
        .map(|r| {
            json!({
                "id": r.id, "name": r.name, "max": r.max, "media": r.media, "text": r.text, "formats": r.formats,
                "most": r.most, "pictures": r.pictures, "comment": r.comment, "removable": r.removable,
            })
        })
        .collect()
}

const IMAGES: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "avif"];

const VIDEOS: [&str; 4] = ["mp4", "mov", "m4v", "webm"];

/// Does this address end like one of these? Nothing is known of one without an ending.
fn ends(url: &str, with: &[&str]) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    path.rsplit_once('.')
        .is_some_and(|(_, e)| with.contains(&e.to_lowercase().as_str()))
}

pub fn is_picture(url: &str) -> bool {
    ends(url, &IMAGES)
}

fn is_video(url: &str) -> bool {
    ends(url, &VIDEOS)
}

/// Every picture and video of a post in order: its first one, then the list (one address a line).
pub fn media(v: &Map<String, Value>) -> Vec<String> {
    let more = text(v, "mediaUrls").unwrap_or_default();
    let mut seen = HashSet::new();
    text(v, "mediaUrl")
        .iter()
        .map(String::as_str)
        .chain(more.lines())
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty() && seen.insert(l.clone()))
        .collect()
}

/// What the post goes out as: what was picked, else a carousel when it has several media and the network takes one.
fn format_of(r: &Rule, v: &Map<String, Value>, media: &[String]) -> String {
    text(v, "format").unwrap_or_else(|| {
        let several = media.len() > 1 && r.formats.contains(&"carousel");
        if several { "carousel" } else { "post" }.to_owned()
    })
}

/// What is wrong with the format, the pictures and videos and the first comment.
fn shape(r: &Rule, v: &Map<String, Value>, media: &[String]) -> Vec<(&'static str, String)> {
    let format = format_of(r, v, media);
    let mut out = Vec::new();
    if !r.formats.contains(&format.as_str()) {
        let name = &format;
        out.push(("format", format!("{} takes no {name} from here", r.name)));
        return out;
    }
    let comment = text(v, "firstComment").is_some();
    if media
        .iter()
        .any(|m| !m.starts_with("https://") && !m.starts_with("http://"))
    {
        out.push((
            "mediaUrls",
            "Give every picture and video by its full https:// address, one a line".into(),
        ));
    }
    match format.as_str() {
        "carousel" if !(2..=r.most).contains(&media.len()) => out.push((
            "mediaUrls",
            format!("A carousel on {} has 2 to {} pictures", r.name, r.most),
        )),
        "carousel" if r.pictures && media.iter().any(|m| is_video(m)) => out.push((
            "mediaUrls",
            format!("A carousel on {} takes pictures only", r.name),
        )),
        "reel" if media.first().is_none_or(|m| is_picture(m)) => {
            out.push(("mediaUrl", "A reel needs the address of a video".into()));
        }
        "story" if media.is_empty() => {
            out.push(("mediaUrl", "A story needs a picture or a video".into()));
        }
        "story" if comment => out.push((
            "firstComment",
            "A story has no comments: leave the first comment out".into(),
        )),
        "post" | "reel" | "story" if media.len() > 1 => out.push((
            "mediaUrls",
            format!("A {format} on {} takes one picture or video", r.name),
        )),
        _ => {}
    }
    if comment && !r.comment {
        out.push((
            "firstComment",
            format!("{} takes no first comment from here", r.name),
        ));
    }
    out
}

/// The statuses of a post that is on its way out; a draft may still be wrong.
pub fn going_out(status: &str) -> bool {
    matches!(status, "pending-approval" | "scheduled" | "queued")
}

/// What stands between this post and its network, by field.
pub fn problems(v: &Map<String, Value>) -> Vec<(&'static str, String)> {
    let Some(r) = rule(&text(v, "network").unwrap_or_default()) else {
        return vec![("network", "Pick a network".into())];
    };
    let words = text(v, "text");
    let all = media(v);
    let media = all.first();
    let mut out = Vec::new();
    let mut length = words.as_deref().map_or(0, |t| t.chars().count());
    // Threads has no field of its own for a link: it goes under the text.
    if let Some(l) = text(v, "link").filter(|_| r.id == "threads")
        && !words.as_deref().unwrap_or_default().contains(&l)
    {
        length += l.chars().count() + 2;
    }
    if length > r.max {
        out.push((
            "text",
            format!("{} takes at most {} characters", r.name, r.max),
        ));
    } else if words.is_none() && (r.text || media.is_none() && text(v, "link").is_none()) {
        out.push(("text", format!("Write the text for {}", r.name)));
    }
    match (r.media, media) {
        ("any", None) => out.push(("mediaUrl", format!("{} needs an image or a video", r.name))),
        ("video", None) => out.push(("mediaUrl", format!("{} needs a video", r.name))),
        ("video", Some(m)) if is_picture(m) => out.push((
            "mediaUrl",
            format!("{} needs a video, not a picture", r.name),
        )),
        _ => {}
    }
    let more = extras(r, v).into_iter().chain(settings(v));
    for (k, m) in shape(r, v, &all).into_iter().chain(more) {
        // One reason for a field is enough.
        if !out.iter().any(|(had, _)| *had == k) {
            out.push((k, m));
        }
    }
    out
}

/// Names of accounts as the networks write them: without `@`, each once.
pub fn handles(all: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    all.iter()
        .map(|h| h.trim().trim_start_matches('@').to_owned())
        .filter(|h| !h.is_empty() && seen.insert(h.to_lowercase()))
        .collect()
}

/// Instagram shows several accounts on one post; a story has no such thing.
pub fn takes_collaborators(network: &str, format: &str) -> bool {
    network == "instagram" && format != "story"
}

/// What a post may be set to beyond its words. Each setting goes only to the networks that have it.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// Label it as made with AI: Instagram, Threads, X and YouTube; on Facebook reels and video stories only.
    pub ai_generated: bool,
    /// Who may answer on Threads and X: "everyone", "following" or "mentioned".
    pub who_can_reply: String,
    /// The topic on Threads: up to 50 characters, without dots or "&".
    pub topic: String,
    /// Threads hides the picture or video behind a spoiler warning.
    pub spoiler: bool,
    /// X and YouTube say it is a paid promotion.
    pub paid_partnership: bool,
    /// An Instagram reel stays on the Reels tab and out of the feed.
    pub reels_tab_only: bool,
    /// LinkedIn: "public" or "connections".
    pub linkedin_visibility: String,
    /// LinkedIn lets nobody repost it.
    pub no_reshare: bool,
    /// YouTube: "public", "unlisted" or "private". Left out: what the connection says.
    pub youtube_visibility: String,
    /// The YouTube video is made for children.
    pub made_for_kids: bool,
    /// The tags of the YouTube video.
    pub video_tags: Vec<String>,
    /// YouTube does not tell subscribers about the video.
    pub quiet_upload: bool,
}

impl Settings {
    /// The fields of one network's post: what the network does not take is left empty.
    pub fn fields(&self, network: &str, format: &str, picture: bool) -> Vec<(&'static str, Value)> {
        let has = |on: &[&str]| on.contains(&network);
        let flag = |on: &[&str], set: bool| {
            if set && has(on) {
                json!(true)
            } else {
                Value::Null
            }
        };
        let word = |on: &[&str], set: &str| match set.trim() {
            "" => Value::Null,
            w if has(on) => json!(w),
            _ => Value::Null,
        };
        // Facebook has the label on the video calls of reels and stories only.
        let label = has(&["instagram", "threads", "x", "youtube"])
            || network == "facebook" && (format == "reel" || format == "story" && !picture);
        let tags: Vec<&str> = self
            .video_tags
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty() && network == "youtube")
            .collect();
        vec![
            (
                "aiGenerated",
                if self.ai_generated && label {
                    json!(true)
                } else {
                    Value::Null
                },
            ),
            ("whoCanReply", word(&["threads", "x"], &self.who_can_reply)),
            ("topic", word(&["threads"], &self.topic)),
            ("spoiler", flag(&["threads"], self.spoiler)),
            (
                "paidPartnership",
                flag(&["x", "youtube"], self.paid_partnership),
            ),
            ("reelsTabOnly", flag(&["instagram"], self.reels_tab_only)),
            (
                "linkedinVisibility",
                word(&["linkedin"], &self.linkedin_visibility),
            ),
            ("noReshare", flag(&["linkedin"], self.no_reshare)),
            (
                "youtubeVisibility",
                word(&["youtube"], &self.youtube_visibility),
            ),
            ("madeForKids", flag(&["youtube"], self.made_for_kids)),
            ("videoTags", json!(tags)),
            ("quietUpload", flag(&["youtube"], self.quiet_upload)),
        ]
    }
}

/// What is wrong with a post's settings.
fn settings(v: &Map<String, Value>) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if text(v, "topic").is_some_and(|t| t.chars().count() > 50 || t.contains(['.', '&'])) {
        out.push((
            "topic",
            "Keep the topic to 50 characters, without dots or \"&\"".into(),
        ));
    }
    let tags: usize = list(v, "videoTags")
        .iter()
        .map(|t| t.chars().count() + 1)
        .sum();
    if tags > 500 {
        out.push((
            "videoTags",
            "YouTube takes up to 500 characters of tags".into(),
        ));
    }
    let picks: [(&str, [&str; 3]); 3] = [
        ("whoCanReply", ["everyone", "following", "mentioned"]),
        ("linkedinVisibility", ["public", "connections", "public"]),
        ("youtubeVisibility", ["public", "unlisted", "private"]),
    ];
    for (key, all) in picks {
        if text(v, key).is_some_and(|w| !all.contains(&w.as_str())) {
            out.push((key, "Pick one of the choices".into()));
        }
    }
    out
}

/// What is wrong with the words about the picture and the accounts a post is made with.
fn extras(r: &Rule, v: &Map<String, Value>) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if text(v, "altText").is_some_and(|t| t.chars().count() > 1000) {
        out.push((
            "altText",
            "Describe the picture in at most 1,000 characters".into(),
        ));
    }
    let with = handles(&list(v, "collaborators"));
    let good = |h: &String| {
        h.len() <= 30
            && h.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'))
    };
    if with.is_empty() {
        return out;
    }
    if !takes_collaborators(r.id, &text(v, "format").unwrap_or_default()) {
        out.push((
            "collaborators",
            format!("{} names no other accounts on this post", r.name),
        ));
    } else if with.len() > 3 || !with.iter().all(good) {
        out.push((
            "collaborators",
            "Name up to 3 accounts, with letters, digits, dots and underscores".into(),
        ));
    }
    out
}

pub const MAX_LABELS: usize = 10;

/// Tidies a post's labels: trimmed, once each, at most ten of 40 characters.
pub fn labels(all: &[String]) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let out: Vec<String> = all
        .iter()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty() && seen.insert(l.to_lowercase()))
        .collect();
    if out.len() > MAX_LABELS {
        return Err(format!("Use at most {MAX_LABELS} labels on a post"));
    }
    if out.iter().any(|l| l.chars().count() > 40) {
        return Err("Keep each label under 40 characters".into());
    }
    Ok(out)
}

/// A time of the week posts go out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    /// 1 is Monday, 7 Sunday.
    pub weekday: i64,
    /// HH:MM on the organization's clock.
    pub time: String,
    /// One network, or empty for every one.
    #[serde(default)]
    pub network: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagGroup {
    pub name: String,
    pub tags: Vec<String>,
}

/// How an organization plans its posts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Planner {
    /// Members send posts for approval; only owners and admins schedule and publish.
    pub approval_required: bool,
    /// What the AI looks at when it checks a post.
    pub parameters: Vec<String>,
    /// Posts that score lower are marked.
    pub min_score: i64,
    /// A post is checked by itself after somebody saved it in the composer.
    pub auto_check: bool,
    pub times: Vec<Slot>,
    pub labels: Vec<String>,
    /// The colour of a label, like `#1565c0`; one without has the plain look.
    pub label_colors: BTreeMap<String, String>,
    pub hashtag_groups: Vec<TagGroup>,
    /// Posts a week, by network.
    pub goals: BTreeMap<String, i64>,
    /// How captions should sound, for the AI.
    pub voice: String,
    pub version: i64,
}

impl Default for Planner {
    fn default() -> Self {
        Self {
            approval_required: false,
            parameters: [
                "The first line makes people stop",
                "Clear and easy to read",
                "Fits the network",
                "Says what to do next",
                "Correct spelling and facts",
            ]
            .map(str::to_owned)
            .to_vec(),
            min_score: 70,
            auto_check: false,
            times: Vec::new(),
            labels: Vec::new(),
            label_colors: BTreeMap::new(),
            hashtag_groups: Vec::new(),
            goals: BTreeMap::new(),
            voice: String::new(),
            version: 0,
        }
    }
}

/// Minutes after midnight of "HH:MM".
pub fn minutes(time: &str) -> Option<i64> {
    let (h, m) = time.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m) = (h.parse::<u8>().ok()?, m.parse::<u8>().ok()?);
    (h < 24 && m < 60).then(|| i64::from(h) * 60 + i64::from(m))
}

impl Planner {
    /// Trims the texts and drops what is empty or there twice.
    pub fn tidy(mut self) -> Self {
        let clean = |all: Vec<String>| {
            let mut seen = HashSet::new();
            all.into_iter()
                .map(|x| x.trim().to_owned())
                .filter(|x| !x.is_empty() && seen.insert(x.to_lowercase()))
                .collect::<Vec<_>>()
        };
        self.parameters = clean(self.parameters);
        self.labels = clean(self.labels);
        let labels = &self.labels;
        self.label_colors.retain(|l, c| {
            *c = c.trim().to_lowercase();
            !c.is_empty() && labels.contains(l)
        });
        for g in &mut self.hashtag_groups {
            g.name = g.name.trim().to_owned();
            let tags = std::mem::take(&mut g.tags);
            g.tags = clean(
                tags.iter()
                    .map(|t| t.trim().trim_start_matches('#').replace(' ', ""))
                    .collect(),
            );
        }
        self.goals.retain(|_, n| *n != 0);
        self.voice = self.voice.trim().to_owned();
        self.times.sort_by(|a, b| {
            (a.weekday, &a.time, &a.network).cmp(&(b.weekday, &b.time, &b.network))
        });
        self.times.dedup();
        self
    }

    pub fn problems(&self) -> Vec<(&'static str, &'static str)> {
        let long = |s: &str, max: usize| s.chars().count() > max;
        let mut out = Vec::new();
        if !(1..=20).contains(&self.parameters.len())
            || self.parameters.iter().any(|p| long(p, 160))
        {
            out.push((
                "parameters",
                "List 1 to 20 things to check, each under 160 characters",
            ));
        }
        if !(0..=100).contains(&self.min_score) {
            out.push(("minScore", "Pick a score from 0 to 100"));
        }
        let good = |t: &Slot| {
            (1..=7).contains(&t.weekday)
                && minutes(&t.time).is_some()
                && (t.network.is_empty() || rule(&t.network).is_some())
        };
        if self.times.len() > 70 || !self.times.iter().all(good) {
            out.push((
                "times",
                "Use up to 70 posting times, each with a day and a time like 09:30",
            ));
        }
        if self.labels.len() > 30 || self.labels.iter().any(|l| long(l, 40)) {
            out.push(("labels", "Use up to 30 labels, each under 40 characters"));
        }
        let color = |c: &String| {
            c.len() == 7
                && c.strip_prefix('#')
                    .is_some_and(|x| x.chars().all(|c| c.is_ascii_hexdigit()))
        };
        if !self.label_colors.values().all(color) {
            out.push(("labelColors", "Pick a colour for the label, like #1565c0"));
        }
        let names: HashSet<String> = self
            .hashtag_groups
            .iter()
            .map(|g| g.name.to_lowercase())
            .collect();
        let group_ok = |g: &TagGroup| {
            !g.name.is_empty()
                && !long(&g.name, 60)
                && (1..=30).contains(&g.tags.len())
                && !g.tags.iter().any(|t| long(t, 60))
        };
        if self.hashtag_groups.len() > 20
            || names.len() != self.hashtag_groups.len()
            || !self.hashtag_groups.iter().all(group_ok)
        {
            out.push((
                "hashtagGroups",
                "Use up to 20 groups, each with its own name and 1 to 30 hashtags",
            ));
        }
        if !self
            .goals
            .iter()
            .all(|(n, g)| rule(n).is_some() && (1..=100).contains(g))
        {
            out.push(("goals", "Pick 1 to 100 posts a week"));
        }
        if long(&self.voice, 1000) {
            out.push(("voice", "Keep it under 1,000 characters"));
        }
        out
    }
}

/// Monday is 1, Sunday 7, on a clock `offset` minutes ahead of UTC.
pub fn weekday(ms: i64, offset: i64) -> i64 {
    // Day 0 of the epoch was a Thursday.
    ((ms + offset * MINUTE_MS).div_euclid(DAY_MS) + 3).rem_euclid(7) + 1
}

/// The next `count` posting times nothing is planned at yet, within 60 days.
pub fn free_times(
    times: &[Slot],
    taken: &[i64],
    network: &str,
    now: i64,
    offset: i64,
    count: usize,
) -> Vec<i64> {
    let busy: HashSet<i64> = taken.iter().map(|t| t.div_euclid(MINUTE_MS)).collect();
    let today = (now + offset * MINUTE_MS).div_euclid(DAY_MS) * DAY_MS - offset * MINUTE_MS;
    let mut out = BTreeSet::new();
    for day in 0..60 {
        let start = today + day * DAY_MS;
        for t in times {
            let Some(m) = minutes(&t.time) else { continue };
            let at = start + m * MINUTE_MS;
            if t.weekday == weekday(start, offset)
                && (t.network.is_empty() || network.is_empty() || t.network == network)
                && at > now
                && !busy.contains(&at.div_euclid(MINUTE_MS))
            {
                out.insert(at);
            }
        }
        if out.len() >= count {
            break;
        }
    }
    out.into_iter().take(count).collect()
}

/// Likes, comments and shares together.
pub fn engagement(v: &Map<String, Value>) -> f64 {
    ["likes", "comments", "shares"]
        .iter()
        .filter_map(|k| num(v, k))
        .sum()
}

fn published_at(v: &Map<String, Value>) -> Option<i64> {
    (text(v, "status").as_deref() == Some("published"))
        .then(|| text(v, "publishedAt").as_deref().and_then(parse_instant))
        .flatten()
}

/// The hours of the week whose posts did best in the last 90 days: at least two posts and some engagement.
#[allow(clippy::cast_precision_loss)]
pub fn best_times(posts: &[Map<String, Value>], now: i64, offset: i64) -> Value {
    let mut by: HashMap<(i64, u32), (usize, f64)> = HashMap::new();
    for v in posts {
        let Some(at) = published_at(v).filter(|a| now - a <= 90 * DAY_MS) else {
            continue;
        };
        let e = by
            .entry((weekday(at, offset), hour_of(at, offset)))
            .or_default();
        e.0 += 1;
        e.1 += engagement(v);
    }
    let mut rows: Vec<((i64, u32), usize, f64)> = by
        .into_iter()
        .filter(|(_, (n, e))| *n >= 2 && *e > 0.0)
        .map(|(k, (n, e))| (k, n, round1(e / n as f64)))
        .collect();
    rows.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    rows.iter()
        .take(7)
        .map(|((d, h), n, e)| json!({ "weekday": d, "time": format!("{h:02}:00"), "posts": n, "engagement": e }))
        .collect()
}

/// This week's goals (Monday to Sunday): what is out, what is still planned, and what was aimed for.
pub fn goal_progress(
    goals: &BTreeMap<String, i64>,
    posts: &[Map<String, Value>],
    now: i64,
    offset: i64,
) -> Value {
    let today = (now + offset * MINUTE_MS).div_euclid(DAY_MS) * DAY_MS - offset * MINUTE_MS;
    let start = today - (weekday(now, offset) - 1) * DAY_MS;
    let week = start..start + 7 * DAY_MS;
    goals
        .iter()
        .map(|(network, goal)| {
            let (mut published, mut planned) = (0, 0);
            for v in posts {
                if text(v, "network").as_deref() != Some(network) {
                    continue;
                }
                if published_at(v).is_some_and(|a| week.contains(&a)) {
                    published += 1;
                } else if going_out(&text(v, "status").unwrap_or_default())
                    && text(v, "scheduledAt")
                        .as_deref()
                        .and_then(parse_instant)
                        .is_some_and(|a| week.contains(&a))
                {
                    planned += 1;
                }
            }
            json!({ "network": network, "goal": goal, "published": published, "planned": planned })
        })
        .collect()
}

/// What a check or an analysis was made of; another mark means the post changed since.
pub fn content_mark(v: &Map<String, Value>) -> String {
    let mut h = Sha256::new();
    for k in ["network", "title", "text", "mediaUrl", "link"] {
        h.update(text(v, k).unwrap_or_default().as_bytes());
        h.update([0]);
    }
    // These came later: a post without them keeps the mark it had.
    for k in ["format", "mediaUrls", "firstComment"] {
        if let Some(t) = text(v, k) {
            h.update(format!("{k}\0{t}\0").as_bytes());
        }
    }
    hex::encode(h.finalize())
}

/// A published post's figures next to the average of the network's other published posts.
#[allow(clippy::cast_precision_loss)]
pub fn facts(post: &Map<String, Value>, others: &[Map<String, Value>], offset: i64) -> Value {
    let network = text(post, "network");
    let same: Vec<&Map<String, Value>> = others
        .iter()
        .filter(|o| text(o, "network") == network && published_at(o).is_some())
        .collect();
    let measure = |k: &str, of: &dyn Fn(&Map<String, Value>) -> f64| {
        let value = of(post);
        let average = if same.is_empty() {
            Value::Null
        } else {
            json!(round1(
                same.iter().map(|o| of(o)).sum::<f64>() / same.len() as f64
            ))
        };
        json!({ "key": k, "value": value, "average": average })
    };
    let one = |k: &'static str| move |v: &Map<String, Value>| num(v, k).unwrap_or(0.0);
    let at = published_at(post);
    json!({
        "comparedWith": same.len(),
        "weekday": at.map(|a| weekday(a, offset)),
        "hour": at.map(|a| hour_of(a, offset)),
        "characters": text(post, "text").map_or(0, |t| t.chars().count()),
        "hashtags": text(post, "text").map_or(0, |t| t.split_whitespace().filter(|w| w.starts_with('#') && w.len() > 1).count()),
        "figures": [
            measure("views", &one("views")),
            measure("likes", &one("likes")),
            measure("comments", &one("comments")),
            measure("shares", &one("shares")),
            measure("engagement", &engagement),
        ],
    })
}

/// The time a bulk "spread out" gives the `n`th post.
pub fn spread(first: i64, gap_hours: i64, n: usize) -> String {
    instant(first + gap_hours * HOUR_MS * i64::try_from(n).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_network_gets_only_the_settings_it_has() {
        let all = Settings {
            ai_generated: true,
            who_can_reply: "following".into(),
            topic: "Cars".into(),
            spoiler: true,
            paid_partnership: true,
            reels_tab_only: true,
            linkedin_visibility: "connections".into(),
            no_reshare: true,
            youtube_visibility: "unlisted".into(),
            made_for_kids: true,
            video_tags: vec![" ev ".into(), String::new()],
            quiet_upload: true,
        };
        let set = |network: &str, format: &str, picture: bool| -> Vec<&'static str> {
            all.fields(network, format, picture)
                .into_iter()
                .filter(|(_, v)| !v.is_null() && *v != json!([]))
                .map(|(k, _)| k)
                .collect()
        };
        assert_eq!(
            set("threads", "", false),
            ["aiGenerated", "whoCanReply", "topic", "spoiler"]
        );
        assert_eq!(
            set("x", "", false),
            ["aiGenerated", "whoCanReply", "paidPartnership"]
        );
        assert_eq!(
            set("instagram", "reel", false),
            ["aiGenerated", "reelsTabOnly"]
        );
        assert_eq!(
            set("linkedin", "", false),
            ["linkedinVisibility", "noReshare"]
        );
        assert_eq!(
            set("youtube", "", false),
            [
                "aiGenerated",
                "paidPartnership",
                "youtubeVisibility",
                "madeForKids",
                "videoTags",
                "quietUpload"
            ]
        );
        assert_eq!(set("facebook", "reel", false), ["aiGenerated"]);
        assert_eq!(set("facebook", "story", false), ["aiGenerated"]);
        assert!(set("facebook", "story", true).is_empty());
        assert!(set("facebook", "post", false).is_empty());
        assert!(
            Settings::default()
                .fields("youtube", "", false)
                .iter()
                .all(|(_, v)| v.is_null() || *v == json!([]))
        );
    }

    #[test]
    fn a_setting_the_network_would_refuse_is_said() {
        let bad = json!({ "topic": "A.B", "videoTags": ["a".repeat(501)], "whoCanReply": "nobody",
            "linkedinVisibility": "team", "youtubeVisibility": "friends" });
        let keys: Vec<&str> = settings(bad.as_object().unwrap())
            .iter()
            .map(|(k, _)| *k)
            .collect();
        assert_eq!(
            keys,
            [
                "topic",
                "videoTags",
                "whoCanReply",
                "linkedinVisibility",
                "youtubeVisibility"
            ]
        );
        let good = json!({ "topic": "Cars", "whoCanReply": "mentioned" });
        assert!(settings(good.as_object().unwrap()).is_empty());
    }

    fn v(j: Value) -> Map<String, Value> {
        j.as_object().unwrap().clone()
    }

    fn slot(weekday: i64, time: &str, network: &str) -> Slot {
        Slot {
            weekday,
            time: time.into(),
            network: network.into(),
        }
    }

    #[test]
    fn each_network_says_what_it_needs() {
        let p = |j: Value| {
            problems(&v(j))
                .into_iter()
                .map(|(k, m)| format!("{k}: {m}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(p(json!({})), ["network: Pick a network"]);
        assert_eq!(
            p(json!({ "network": "instagram", "text": "Hi" })),
            ["mediaUrl: Instagram needs an image or a video"]
        );
        assert_eq!(
            p(json!({ "network": "youtube" })),
            [
                "text: Write the text for YouTube",
                "mediaUrl: YouTube needs a video"
            ]
        );
        assert_eq!(
            p(json!({ "network": "youtube", "text": "x", "mediaUrl": "https://a.b/c.JPG?w=1" })),
            ["mediaUrl: YouTube needs a video, not a picture"]
        );
        assert_eq!(
            p(json!({ "network": "x", "text": "a".repeat(281) })),
            ["text: X takes at most 280 characters"]
        );
        assert_eq!(
            p(json!({ "network": "facebook" })),
            ["text: Write the text for Facebook"]
        );
        for ok in [
            json!({ "network": "facebook", "link": "https://a.b" }),
            json!({ "network": "x", "text": "a".repeat(280) }),
            json!({ "network": "instagram", "mediaUrl": "https://a.b/c.jpg" }),
            json!({ "network": "youtube", "text": "x", "mediaUrl": "https://a.b/c" }),
        ] {
            assert!(p(ok).is_empty());
        }
        assert_eq!(rules_json().as_array().unwrap().len(), 6);
    }

    #[test]
    fn a_post_says_what_it_shows_and_who_it_is_made_with() {
        let wrong = |network: &str, more: Value| {
            let mut all =
                v(json!({ "network": network, "text": "Hi", "mediaUrl": "https://a.b/c.jpg" }));
            all.extend(v(more));
            problems(&all).into_iter().map(|p| p.0).collect::<Vec<_>>()
        };
        let three = json!({ "altText": "A cup", "collaborators": ["@a.b", "c_d", "e1"] });
        assert!(wrong("instagram", three.clone()).is_empty());
        assert_eq!(wrong("facebook", three), ["collaborators"]);
        for with in [
            json!(["a", "b", "c", "d"]),
            json!(["a b"]),
            json!(["a".repeat(31)]),
        ] {
            assert_eq!(
                wrong("instagram", json!({ "collaborators": with })),
                ["collaborators"]
            );
        }
        let story = json!({ "collaborators": ["a"], "format": "story" });
        assert_eq!(wrong("instagram", story), ["collaborators"]);
        assert_eq!(
            wrong("x", json!({ "altText": "a".repeat(1001) })),
            ["altText"]
        );
        let names = ["@Asha", " asha", "", "ben"].map(str::to_owned);
        assert_eq!(handles(&names), ["Asha", "ben"]);
    }

    #[test]
    fn labels_have_colours() {
        let mut p = Planner {
            labels: vec!["Sale".into(), "Launch".into()],
            ..Planner::default()
        };
        for (label, color) in [("Sale", " #FF00aa "), ("Launch", ""), ("Gone", "#000000")] {
            p.label_colors.insert(label.into(), color.into());
        }
        let mut p = p.tidy();
        assert!(p.problems().is_empty());
        assert_eq!(
            p.label_colors.into_iter().collect::<Vec<_>>(),
            [("Sale".to_owned(), "#ff00aa".to_owned())]
        );
        for color in ["red", "#12345", "#12345g"] {
            p.label_colors = BTreeMap::from([("Sale".into(), color.into())]);
            assert_eq!(p.problems()[0].0, "labelColors", "{color}");
        }
    }

    #[test]
    fn each_network_takes_its_own_formats() {
        let wrong = |network: &str, more: Value| {
            let mut p = v(more);
            p.insert("network".into(), json!(network));
            p.insert("text".into(), json!("Hi"));
            let all = problems(&p);
            all.into_iter()
                .map(|(k, m)| format!("{k}: {m}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        let jpg = |n: usize| {
            let all: Vec<String> = (0..n).map(|i| format!("https://a.b/{i}.jpg")).collect();
            all.join("\n")
        };
        let clip = "https://a.b/c.mp4";
        for (network, more, said) in [
            (
                "x",
                json!({ "format": "story" }),
                "format: X takes no story from here",
            ),
            (
                "youtube",
                json!({ "format": "carousel", "mediaUrl": clip }),
                "format: YouTube takes no carousel from here",
            ),
            (
                "facebook",
                json!({ "format": "carousel", "mediaUrl": clip }),
                "mediaUrls: A carousel on Facebook has 2 to 10 pictures",
            ),
            (
                "instagram",
                json!({ "mediaUrls": jpg(11) }),
                "mediaUrls: A carousel on Instagram has 2 to 10 pictures",
            ),
            (
                "linkedin",
                json!({ "mediaUrls": format!("{}\n{clip}", jpg(2)) }),
                "mediaUrls: A carousel on LinkedIn takes pictures only",
            ),
            (
                "instagram",
                json!({ "format": "reel", "mediaUrl": "https://a.b/c.png" }),
                "mediaUrl: A reel needs the address of a video",
            ),
            (
                "facebook",
                json!({ "format": "reel" }),
                "mediaUrl: A reel needs the address of a video",
            ),
            (
                "facebook",
                json!({ "format": "story" }),
                "mediaUrl: A story needs a picture or a video",
            ),
            (
                "instagram",
                json!({ "format": "story" }),
                "mediaUrl: Instagram needs an image or a video",
            ),
            (
                "facebook",
                json!({ "format": "story", "mediaUrl": clip, "firstComment": "First" }),
                "firstComment: A story has no comments: leave the first comment out",
            ),
            (
                "facebook",
                json!({ "format": "post", "mediaUrls": jpg(2) }),
                "mediaUrls: A post on Facebook takes one picture or video",
            ),
            (
                "youtube",
                json!({ "mediaUrl": clip, "firstComment": "First" }),
                "firstComment: YouTube takes no first comment from here",
            ),
            (
                "facebook",
                json!({ "mediaUrls": "a.jpg" }),
                "mediaUrls: Give every picture and video by its full https:// address, one a line",
            ),
            (
                "threads",
                json!({ "link": format!("https://a.b/{}", "c".repeat(490)) }),
                "text: Threads takes at most 500 characters",
            ),
            (
                "facebook",
                json!({ "mediaUrls": jpg(10), "firstComment": "First" }),
                "",
            ),
            (
                "threads",
                json!({ "mediaUrl": clip, "mediaUrls": jpg(19), "link": "Hi" }),
                "",
            ),
            (
                "instagram",
                json!({ "format": "reel", "mediaUrl": "https://a.b/c" }),
                "",
            ),
            (
                "x",
                json!({ "mediaUrls": jpg(3), "firstComment": "First" }),
                "",
            ),
        ] {
            assert_eq!(wrong(network, more), said, "{network}");
        }
        let mut p = v(
            json!({ "network": "x", "mediaUrl": clip, "mediaUrls": format!(" {clip} \n\n{}", jpg(1)) }),
        );
        assert_eq!(media(&p), [clip, "https://a.b/0.jpg"]);
        p.insert("network".into(), json!("facebook"));
        let mark = content_mark(&p);
        p.insert("firstComment".into(), json!("First"));
        assert_ne!(mark, content_mark(&p));
    }

    #[test]
    fn labels_are_tidied() {
        let l = |all: &[&str]| labels(&all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(
            l(&[" Sale ", "sale", "", "New"]),
            Ok(vec!["Sale".into(), "New".into()])
        );
        assert!(l(&["a".repeat(41).as_str()]).unwrap_err().contains("40"));
        let many: Vec<String> = (0..11).map(|n| n.to_string()).collect();
        assert!(labels(&many).unwrap_err().contains("10"));
    }

    #[test]
    fn planner_settings_are_checked() {
        assert!(Planner::default().problems().is_empty());
        let bad = Planner {
            parameters: Vec::new(),
            min_score: 101,
            times: vec![slot(8, "09:00", "")],
            labels: vec!["a".repeat(41)],
            hashtag_groups: vec![TagGroup {
                name: "A".into(),
                tags: Vec::new(),
            }],
            goals: [("x".to_owned(), 101)].into(),
            voice: "a".repeat(1001),
            ..Planner::default()
        };
        let keys: Vec<&str> = bad.problems().iter().map(|p| p.0).collect();
        assert_eq!(
            keys,
            [
                "parameters",
                "minScore",
                "times",
                "labels",
                "hashtagGroups",
                "goals",
                "voice"
            ]
        );
        let tidy = Planner {
            times: vec![
                slot(2, "10:00", ""),
                slot(1, "09:00", "x"),
                slot(2, "10:00", ""),
            ],
            hashtag_groups: vec![TagGroup {
                name: " Food ".into(),
                tags: vec!["#Good Food".into(), "goodfood".into(), " ".into()],
            }],
            goals: [("x".to_owned(), 0), ("facebook".to_owned(), 2)].into(),
            labels: vec![" Sale".into(), "sale".into()],
            ..Planner::default()
        }
        .tidy();
        assert_eq!(
            tidy.times,
            vec![slot(1, "09:00", "x"), slot(2, "10:00", "")]
        );
        assert_eq!(tidy.hashtag_groups[0].tags, ["GoodFood"]);
        assert_eq!((tidy.goals.len(), tidy.labels.len()), (1, 1));
        assert!(tidy.problems().is_empty());
        for bad in ["9:00", "24:00", "10:60", "1000", "aa:bb"] {
            assert_eq!(minutes(bad), None);
        }
    }

    #[test]
    fn finds_free_and_good_times() {
        // Thursday 2026-12-17 06:30 UTC is 12:00 in India.
        let now = parse_instant("2026-12-17T06:30:00Z").unwrap();
        assert_eq!(weekday(now, 330), 4);
        let times = [
            slot(4, "11:00", ""),
            slot(4, "18:00", "x"),
            slot(5, "09:00", ""),
            slot(5, "bad", ""),
        ];
        let iso = |t: &[i64]| t.iter().map(|x| instant(*x)).collect::<Vec<_>>();
        let taken = [parse_instant("2026-12-18T03:30:20Z").unwrap()];
        assert_eq!(
            iso(&free_times(&times, &taken, "x", now, 330, 2)),
            ["2026-12-17T12:30:00Z", "2026-12-24T05:30:00Z"]
        );
        assert_eq!(
            iso(&free_times(&times, &[], "facebook", now, 330, 1)),
            ["2026-12-18T03:30:00Z"]
        );
        assert!(free_times(&[], &[], "", now, 330, 5).is_empty());

        let post = |at: &str, likes: i64, network: &str| {
            v(
                json!({ "status": "published", "publishedAt": at, "likes": likes, "comments": 1, "network": network }),
            )
        };
        let posts = [
            post("2026-12-14T04:00:00Z", 9, "x"),
            post("2026-12-07T04:10:00Z", 19, "x"),
            post("2026-12-15T04:00:00Z", 99, "x"),
            post("2025-12-15T04:00:00Z", 99, "x"),
            v(
                json!({ "status": "scheduled", "scheduledAt": "2026-12-18T04:00:00Z", "network": "x" }),
            ),
            v(
                json!({ "status": "scheduled", "scheduledAt": "2026-12-28T04:00:00Z", "network": "x" }),
            ),
            post("2026-12-16T04:00:00Z", 1, "facebook"),
        ];
        assert_eq!(
            best_times(&posts, now, 330),
            json!([{ "weekday": 1, "time": "09:00", "posts": 2, "engagement": 15.0 }])
        );
        assert_eq!(
            goal_progress(&[("x".to_owned(), 5)].into(), &posts, now, 330),
            json!([{ "network": "x", "goal": 5, "published": 2, "planned": 1 }])
        );
    }

    #[test]
    fn compares_a_post_with_the_others() {
        let post = v(
            json!({ "network": "x", "status": "published", "publishedAt": "2026-12-14T04:00:00Z", "text": "New #menu # today #food", "likes": 10, "views": 100 }),
        );
        let other = v(
            json!({ "network": "x", "status": "published", "publishedAt": "2026-12-13T04:00:00Z", "likes": 5, "shares": 1 }),
        );
        let f = facts(&post, &[other, v(json!({ "network": "facebook" }))], 330);
        assert_eq!(
            (
                &f["comparedWith"],
                &f["hashtags"],
                &f["weekday"],
                &f["hour"]
            ),
            (&json!(1), &json!(2), &json!(1), &json!(9))
        );
        assert_eq!(
            f["figures"][1],
            json!({ "key": "likes", "value": 10.0, "average": 5.0 })
        );
        assert_eq!(
            f["figures"][4],
            json!({ "key": "engagement", "value": 10.0, "average": 6.0 })
        );
        assert_eq!(facts(&post, &[], 330)["figures"][0]["average"], Value::Null);
        let mut changed = post.clone();
        changed.insert("text".into(), json!("Other"));
        assert_ne!(content_mark(&post), content_mark(&changed));
        assert_eq!(spread(0, 24, 2), "1970-01-03T00:00:00Z");
    }
}
