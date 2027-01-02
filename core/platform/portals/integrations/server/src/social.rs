//! Social networks: publishing a post, a carousel, a reel or a story, its first comment, and taking a post down again.
//!
//! What a network cannot do is refused before anything is sent. A first comment is written after the post is out: when
//! that fails, the post stays published and the reason is told with it.

use crate::adapters::{Outbound, PostExtra, PostSettings, Sent};
use crate::dispatch::MODULE;
use crate::http::{Ctx, json_or_error, truncate};
use crate::oauth::{self, META, value_str};
use crate::pages::{author, company};
use crate::providers::Category;
use crate::social_read as read;
use crate::store::{self, Conn};
use crate::{Integrations, calls, dispatch};
use futures::StreamExt;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};
use std::time::Duration;

/// Marketing asks to take a published post down.
pub const REMOVALS: &str = "marketing.post-removals.created";
pub const REMOVAL_ANSWER: &str = "integrations.post-removal-answers.created";
/// The setting that asks for the permission to comment, reply, hide and delete.
pub const SETTING: &str = "manage_posts";
/// The settings that tell Marketing of figures and comments, of chats, and of mentions.
pub const READ: &str = "read_social";
pub const MESSAGES: &str = "direct_messages";
pub const MENTIONS: &str = "read_mentions";
/// The setting that asks to read what was spent on boosted posts and ads.
pub const ADS: &str = "read_ads";
/// LinkedIn takes pictures and videos as files.
const PICTURE_BYTES: usize = 10 * 1024 * 1024;

/// The permissions a connection needs for what is switched on in it, each once.
pub fn scopes(conn: &Conn) -> Vec<&'static str> {
    let mut all = Vec::new();
    for setting in [SETTING, READ, MESSAGES, MENTIONS, ADS] {
        if !on(conn, setting) {
            continue;
        }
        let more: &[&str] = match (conn.provider.id.as_str(), setting) {
            ("facebook", SETTING) => &["pages_manage_engagement"],
            ("facebook", ADS) => &["ads_read"],
            ("facebook", READ) => &[
                "pages_read_user_content",
                "pages_manage_metadata",
                "read_insights",
            ],
            ("facebook", MESSAGES) => &["pages_messaging", "pages_manage_metadata"],
            ("facebook", MENTIONS) => &[
                "instagram_basic",
                "instagram_manage_comments",
                "pages_read_user_content",
            ],
            ("instagram", SETTING) => &["instagram_business_manage_comments"],
            ("instagram", READ) => &[
                "instagram_business_manage_comments",
                "instagram_business_manage_insights",
            ],
            ("instagram", MESSAGES) => &["instagram_business_manage_messages"],
            ("threads", SETTING) => &["threads_manage_replies", "threads_delete"],
            ("threads", READ) => &["threads_read_replies", "threads_manage_insights"],
            ("threads", MENTIONS) => &["threads_manage_mentions"],
            ("youtube", SETTING) => &["https://www.googleapis.com/auth/youtube.force-ssl"],
            ("youtube", READ) => &[
                "https://www.googleapis.com/auth/youtube.force-ssl",
                "https://www.googleapis.com/auth/yt-analytics.readonly",
            ],
            ("linkedin", SETTING) => &["w_organization_social_feed"],
            ("linkedin", READ) => &["r_organization_social", "r_organization_social_feed"],
            ("x", SETTING) => &["tweet.moderate.write"],
            _ => &[],
        };
        for s in more {
            if !all.contains(s) {
                all.push(*s);
            }
        }
    }
    all
}

/// Is one of these settings switched on, and does the provider have it? LinkedIn has them for a Page only.
pub fn on(conn: &Conn, setting: &str) -> bool {
    let has = conn.provider.id != "linkedin" || company(conn);
    has && conn.provider.field(setting).is_some() && conn.cfg(setting) == "yes"
}

/* ----------------------------------- calls --------------------------------- */

pub async fn sent(req: crate::http::Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

/// A form to one of Meta's networks.
pub async fn form(
    ctx: &Ctx,
    url: &str,
    token: &str,
    fields: &[(&str, String)],
) -> Result<Value, String> {
    let mut all = fields.to_vec();
    all.push(("access_token", token.to_owned()));
    sent(ctx.http.post(ctx.url(url)).form(&all)).await
}

/// Polls a container until the network has read the picture or the video.
async fn wait_ready(
    ctx: &Ctx,
    url: &str,
    token: &str,
    field: &str,
    tries: u32,
) -> Result<(), String> {
    for attempt in 0..tries {
        let s = sent(ctx.http.get(ctx.url(url)).bearer_auth(token)).await?;
        match s[field].as_str() {
            Some("FINISHED" | "PUBLISHED") | None => return Ok(()),
            Some("ERROR" | "EXPIRED") => {
                return Err(format!(
                    "The media could not be processed: {}",
                    value_str(&s["error_message"])
                ));
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(if attempt == 0 { 500 } else { 3000 })).await;
    }
    Err("The media was still processing after some minutes.".into())
}

/* ----------------------------------- media --------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Picture,
    Video,
    Unknown,
}

/// What an address leads to, by its name.
fn kind(address: &str) -> Kind {
    let path = url::Url::parse(address).map_or_else(|_| String::new(), |u| u.path().to_owned());
    let ending = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ending.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" => Kind::Picture,
        "mp4" | "mov" | "m4v" | "webm" => Kind::Video,
        _ => Kind::Unknown,
    }
}

/// Does a post carry a video, which a network takes minutes to read?
pub fn slow(values: &Map<String, Value>) -> bool {
    let s = |k: &str| values.get(k).map(value_str).unwrap_or_default();
    let many = values
        .get("mediaUrls")
        .is_some_and(|m| !matches!(value_str(m).as_str(), "" | "[]") || m.is_array());
    many || !matches!(s("format").as_str(), "" | "post")
        || s("network") == "youtube"
        || kind(&s("mediaUrl")) == Kind::Video
}

struct Post<'a> {
    text: &'a str,
    title: &'a str,
    media: Vec<&'a str>,
    link: Option<&'a str>,
    format: &'a str,
    /// What the first picture shows.
    alt: &'a str,
    /// Instagram accounts the post is shared with.
    with: &'a [String],
    set: &'a PostSettings,
}

impl Post<'_> {
    /// The field for what a picture shows, for the first one: the words are about that one.
    fn alt_of(&self, at: usize, field: &'static str) -> Option<(&'static str, String)> {
        let picture = self.media.get(at).is_some_and(|m| kind(m) != Kind::Video);
        (at == 0 && picture && !self.alt.is_empty()).then(|| (field, self.alt.to_owned()))
    }

    /// The text with the link under it, for networks without a field for it.
    fn words(&self) -> String {
        match self.link {
            Some(l) if !self.text.contains(l) => format!("{}\n\n{l}", self.text),
            _ => self.text.to_owned(),
        }
    }

    fn first(&self) -> Option<&str> {
        self.media.first().copied()
    }

    fn video(&self) -> bool {
        self.first().is_some_and(|m| kind(m) == Kind::Video)
    }
}

/// The formats a network takes from here.
fn takes(network: &str) -> &'static [&'static str] {
    match network {
        "facebook" | "instagram" => &["post", "carousel", "reel", "story"],
        "threads" | "linkedin" => &["post", "carousel"],
        "youtube" => &["post", "reel"],
        "x" => &["post", "carousel", "reel"],
        _ => &["post"],
    }
}

/// What is wrong with the accounts a post is shared with. Instagram takes up to three, and none on a story.
fn check_with(network: &str, name: &str, p: &Post<'_>) -> Result<(), String> {
    if p.with.is_empty() {
        return Ok(());
    }
    if network != "instagram" || p.format == "story" {
        return Err(format!(
            "{name} shares no {} with other accounts.",
            p.format
        ));
    }
    let good = |h: &String| {
        (1..=30).contains(&h.len())
            && h.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'))
    };
    if p.with.len() > 3 || !p.with.iter().all(good) {
        return Err("Name up to 3 Instagram accounts by their user name.".into());
    }
    Ok(())
}

/// Can the network take it? Asked before anything is sent.
fn check(network: &str, name: &str, p: &Post<'_>, comment: &str) -> Result<(), String> {
    let takes = takes(network);
    if !["post", "carousel", "reel", "story"].contains(&p.format) {
        return Err(format!("Unknown format \"{}\".", p.format));
    }
    if !takes.contains(&p.format) {
        return Err(format!("{name} takes no {} from here.", p.format));
    }
    let most = match network {
        "threads" | "linkedin" => 20,
        "x" => 4,
        _ => 10,
    };
    match p.format {
        "carousel" if !(2..=most).contains(&p.media.len()) => {
            return Err(format!("A carousel has 2 to {most} pictures."));
        }
        "carousel"
            if matches!(network, "facebook" | "linkedin" | "x")
                && p.media.iter().any(|m| kind(m) == Kind::Video) =>
        {
            return Err(format!("A carousel on {name} takes pictures only."));
        }
        "reel" if p.media.is_empty() || kind(p.media[0]) == Kind::Picture => {
            return Err("A reel needs the address of a video.".into());
        }
        "story" if p.media.is_empty() => {
            return Err("A story needs a picture or a video.".into());
        }
        "story" if !comment.is_empty() => {
            return Err("A story has no comments: leave the first comment out.".into());
        }
        _ => {}
    }
    check_with(network, name, p)?;
    if p.alt.chars().count() > 1000 {
        return Err("Describe the picture in at most 1,000 characters.".into());
    }
    if p.media.iter().any(|m| !m.starts_with("http")) {
        return Err("Pictures and videos are given by their https address.".into());
    }
    match network {
        "instagram" if p.media.is_empty() => {
            Err("Instagram needs an image URL (public JPEG).".into())
        }
        "youtube" if p.media.is_empty() => Err("YouTube needs a video URL.".into()),
        "threads" if p.words().chars().count() > 500 => {
            Err("Threads posts are at most 500 characters.".into())
        }
        _ => Ok(()),
    }
}

/* --------------------------------- publishing ------------------------------- */

pub async fn publish(ctx: &Ctx, conn: &mut Conn, out: &Outbound) -> Result<Sent, String> {
    let Outbound::Post {
        text,
        title,
        media_url,
        link,
        extra,
    } = out
    else {
        return Err("Social connections only publish posts.".into());
    };
    let PostExtra {
        format,
        media,
        first_comment,
        alt_text,
        collaborators,
        settings,
    } = extra.as_ref();
    let mut all: Vec<&str> = media.iter().map(String::as_str).collect();
    // The picture of the post leads, unless it is in the list already.
    if let Some(m) = media_url.as_deref()
        && !all.contains(&m)
    {
        all.insert(0, m);
    }
    let network = conn.provider.id.clone();
    let several = all.len() > 1 && takes(&network).contains(&"carousel");
    let post = Post {
        text,
        title,
        media: all,
        link: link.as_deref(),
        format: match format.as_str() {
            "" if several => "carousel",
            "" => "post",
            f => f,
        },
        alt: alt_text.trim(),
        with: collaborators,
        set: settings,
    };
    let comment = first_comment.trim();
    check(&network, &conn.provider.name, &post, comment)?;
    let mut sent = match network.as_str() {
        "facebook" => facebook(ctx, conn, &post).await,
        "instagram" => instagram(ctx, conn, &post).await,
        "threads" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            threads(ctx, conn, &token, &post).await
        }
        "linkedin" => linkedin(ctx, conn, &post).await,
        "x" => x_post(ctx, conn, &post).await,
        "youtube" => youtube(ctx, conn, &post).await,
        other => Err(format!("{other} cannot publish posts.")),
    }?;
    let mut notes: Vec<String> = sent.detail.take().into_iter().collect();
    if !comment.is_empty()
        && let Err(e) = say_first(ctx, conn, &sent.reference, comment).await
    {
        notes.push(format!(
            "The post is out, its first comment is not: {}",
            truncate(&e, 250)
        ));
    }
    if !notes.is_empty() {
        sent.detail = Some(notes.join(" "));
    }
    Ok(sent)
}

fn published(reference: String, link: Option<String>) -> Sent {
    Sent {
        link,
        ..Sent::new(reference, "published")
    }
}

async fn facebook(ctx: &Ctx, conn: &Conn, p: &Post<'_>) -> Result<Sent, String> {
    let token = conn.secret("page_token");
    let page = format!("https://graph.facebook.com/{META}/{}", conn.account("id"));
    let open = |id: &str| Some(format!("https://www.facebook.com/{id}"));
    let hidden = async |at: usize| {
        let mut fields = vec![
            ("url", p.media[at].to_owned()),
            ("published", "false".to_owned()),
        ];
        fields.extend(p.alt_of(at, "alt_text_custom"));
        let v = form(ctx, &format!("{page}/photos"), &token, &fields).await?;
        Ok::<_, String>(value_str(&v["id"]))
    };
    // The id of the post, where the answer has one beside the picture's.
    let of = |v: &Value| {
        let post = value_str(&v["post_id"]);
        if post.is_empty() {
            value_str(&v["id"])
        } else {
            post
        }
    };
    if p.format == "reel" || (p.format == "story" && p.video()) {
        let edge = if p.format == "reel" {
            format!("{page}/video_reels")
        } else {
            format!("{page}/video_stories")
        };
        let start = [("upload_phase", "start".to_owned())];
        let opened = form(ctx, &edge, &token, &start).await?;
        let (id, to) = (
            value_str(&opened["video_id"]),
            value_str(&opened["upload_url"]),
        );
        if !to.starts_with("https://rupload.facebook.com/") {
            return Err("Facebook did not open an upload.".into());
        }
        let load = ctx
            .http
            .post(ctx.url(&to))
            .header("Authorization", format!("OAuth {token}"))
            .header("file_url", p.media[0]);
        sent(load).await?;
        let mut end = vec![
            ("upload_phase", "finish".to_owned()),
            ("video_id", id.clone()),
            ("video_state", "PUBLISHED".to_owned()),
            ("description", p.words()),
        ];
        if p.set.ai_generated {
            end.push(("is_ai_generated", "true".to_owned()));
        }
        let v = form(ctx, &edge, &token, &end).await?;
        let post = of(&v);
        let link = (p.format == "reel").then(|| format!("https://www.facebook.com/reel/{id}"));
        return Ok(published(if post.is_empty() { id } else { post }, link));
    }
    if p.format == "story" {
        let photo = [("photo_id", hidden(0).await?)];
        let v = form(ctx, &format!("{page}/photo_stories"), &token, &photo).await?;
        return Ok(published(of(&v), None));
    }
    let mut fields = vec![("message", p.text.to_owned())];
    if p.format == "carousel" {
        fields[0].1 = p.words();
        let mut pictures = Vec::new();
        for at in 0..p.media.len() {
            pictures.push(json!({ "media_fbid": hidden(at).await? }));
        }
        fields.push(("attached_media", json!(pictures).to_string()));
    } else if p.link.is_none() && !p.media.is_empty() {
        let (edge, at, words) = if p.video() {
            ("videos", "file_url", "description")
        } else {
            ("photos", "url", "message")
        };
        let mut fields = vec![(words, p.text.to_owned()), (at, p.media[0].to_owned())];
        fields.extend(p.alt_of(0, "alt_text_custom"));
        let id = of(&form(ctx, &format!("{page}/{edge}"), &token, &fields).await?);
        let link = open(&id);
        return Ok(published(id, link));
    }
    if let Some(l) = p.link.filter(|_| p.format != "carousel") {
        fields.push(("link", l.to_owned()));
    }
    let v = form(ctx, &format!("{page}/feed"), &token, &fields).await?;
    let id = value_str(&v["id"]);
    let link = open(&id);
    Ok(published(id, link))
}

async fn instagram(ctx: &Ctx, conn: &mut Conn, p: &Post<'_>) -> Result<Sent, String> {
    let (token, _) = oauth::access_token(ctx, conn).await?;
    let user = read::insta(conn, &conn.account("id"));
    let at_network = |id: &str| read::insta(conn, id);
    let ready = async |id: &str, video: bool| {
        let url = format!("{}?fields=status_code", at_network(id));
        wait_ready(ctx, &url, &token, "status_code", tries(video)).await
    };
    let make = async |fields: &[(&str, String)]| {
        let v = form(ctx, &format!("{user}/media"), &token, fields).await?;
        Ok::<_, String>(value_str(&v["id"]))
    };
    let at = |m: &str| {
        if kind(m) == Kind::Video {
            ("video_url", m.to_owned())
        } else {
            ("image_url", m.to_owned())
        }
    };
    // The accounts named here are asked by Instagram whether the post is theirs too.
    let mut shown = vec![("caption", p.words())];
    // On the post's own container: never on the pictures inside a carousel.
    let label = p
        .set
        .ai_generated
        .then(|| ("is_ai_generated", "true".to_owned()));
    shown.extend(label.clone());
    if !p.with.is_empty() {
        shown.push(("collaborators", json!(p.with).to_string()));
    }
    let container = match p.format {
        "carousel" => {
            let mut children = Vec::new();
            for (n, m) in p.media.iter().enumerate() {
                let mut fields = vec![at(m), ("is_carousel_item", "true".to_owned())];
                fields.extend(p.alt_of(n, "alt_text"));
                if kind(m) == Kind::Video {
                    fields.push(("media_type", "VIDEO".to_owned()));
                }
                let id = make(&fields).await?;
                ready(&id, kind(m) == Kind::Video).await?;
                children.push(id);
            }
            shown.push(("media_type", "CAROUSEL".to_owned()));
            shown.push(("children", children.join(",")));
            make(&shown).await?
        }
        "story" => {
            let mut fields = vec![("media_type", "STORIES".to_owned()), at(p.media[0])];
            fields.extend(label);
            make(&fields).await?
        }
        _ if p.format == "reel" || p.video() => {
            shown.push(("media_type", "REELS".to_owned()));
            shown.push(("video_url", p.media[0].to_owned()));
            if p.set.reels_tab_only {
                shown.push(("share_to_feed", "false".to_owned()));
            }
            make(&shown).await?
        }
        _ => {
            shown.push(at(p.media[0]));
            shown.extend(p.alt_of(0, "alt_text"));
            make(&shown).await?
        }
    };
    ready(&container, p.format == "reel" || p.video()).await?;
    let done = [("creation_id", container)];
    let v = form(ctx, &format!("{user}/media_publish"), &token, &done).await?;
    Ok(published(value_str(&v["id"]), None))
}

/// How often a container is asked: a minute for pictures, four for videos.
fn tries(video: bool) -> u32 {
    if video { 80 } else { 20 }
}

pub const THREADS: &str = "https://graph.threads.com/v1.0";

/// Publishes one container of Threads.
pub async fn thread(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
    fields: &[(&str, String)],
    video: bool,
) -> Result<String, String> {
    let user = format!("{THREADS}/{}", conn.account("id"));
    let made = form(ctx, &format!("{user}/threads"), token, fields).await?;
    let id = value_str(&made["id"]);
    let status = format!("{THREADS}/{id}?fields=status");
    wait_ready(ctx, &status, token, "status", tries(video)).await?;
    if fields.iter().any(|(k, _)| *k == "is_carousel_item") {
        return Ok(id);
    }
    let done = [("creation_id", id)];
    let v = form(ctx, &format!("{user}/threads_publish"), token, &done).await?;
    Ok(value_str(&v["id"]))
}

async fn threads(ctx: &Ctx, conn: &Conn, token: &str, p: &Post<'_>) -> Result<Sent, String> {
    let of = |m: &str| {
        if kind(m) == Kind::Video {
            [
                ("media_type", "VIDEO".to_owned()),
                ("video_url", m.to_owned()),
            ]
        } else {
            [
                ("media_type", "IMAGE".to_owned()),
                ("image_url", m.to_owned()),
            ]
        }
    };
    let mut fields = vec![("text", p.words())];
    if p.format == "carousel" {
        let mut children = Vec::new();
        for (n, m) in p.media.iter().enumerate() {
            let mut one = of(m).to_vec();
            one.extend(p.alt_of(n, "alt_text"));
            one.push(("is_carousel_item", "true".to_owned()));
            children.push(thread(ctx, conn, token, &one, kind(m) == Kind::Video).await?);
        }
        fields.push(("media_type", "CAROUSEL".to_owned()));
        fields.push(("children", children.join(",")));
    } else {
        match p.first() {
            Some(m) => {
                fields.extend(of(m));
                fields.extend(p.alt_of(0, "alt_text"));
            }
            None => fields.push(("media_type", "TEXT".to_owned())),
        }
    }
    if p.set.ai_generated {
        fields.push(("is_made_with_ai", "true".to_owned()));
    }
    if p.set.spoiler && !p.media.is_empty() {
        fields.push(("is_spoiler_media", "true".to_owned()));
    }
    if !p.set.topic.is_empty() {
        fields.push(("topic_tag", p.set.topic.clone()));
    }
    let may = match p.set.who_can_reply.as_str() {
        "everyone" => Some("everyone"),
        "following" => Some("accounts_you_follow"),
        "mentioned" => Some("mentioned_only"),
        _ => None,
    };
    fields.extend(may.map(|m| ("reply_control", m.to_owned())));
    let id = thread(ctx, conn, token, &fields, p.video()).await?;
    Ok(published(id, None))
}

pub fn linked(conn: &Conn, req: crate::http::Req, token: &str) -> crate::http::Req {
    req.bearer_auth(token)
        .header("Linkedin-Version", conn.cfg("linkedin_version"))
        .header("X-Restli-Protocol-Version", "2.0.0")
}

/// Hands LinkedIn a picture as a file: its id there.
async fn linkedin_picture(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
    picture: &str,
) -> Result<String, String> {
    let res = ctx
        .http
        .get(picture)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!(
            "Could not download the picture ({}).",
            res.status()
        ));
    }
    let mut bytes = Vec::new();
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        bytes.extend_from_slice(&chunk.map_err(|_| "The picture broke off while it was read.")?);
        if bytes.len() > PICTURE_BYTES {
            return Err("The picture is larger than 10 MB.".into());
        }
    }
    let ask = json!({ "initializeUploadRequest": { "owner": author(conn) } });
    let url = ctx.url("https://api.linkedin.com/rest/images?action=initializeUpload");
    let v = sent(linked(conn, ctx.http.post(url), token).json(&ask)).await?;
    let to = value_str(&v["value"]["uploadUrl"]);
    if !to.starts_with("https://www.linkedin.com/") {
        return Err("LinkedIn did not open an upload.".into());
    }
    let put = ctx.http.put(ctx.url(&to)).bearer_auth(token).body(bytes);
    let done = put.send().await.map_err(|e| e.to_string())?;
    if !done.status().is_success() {
        return Err(format!(
            "LinkedIn did not take the picture ({}).",
            done.status()
        ));
    }
    Ok(value_str(&v["value"]["image"]))
}

/// The largest video LinkedIn takes.
const VIDEO_BYTES: u64 = 500 * 1024 * 1024;
/// How long a video may travel, from where it is to LinkedIn.
const MOVING: Duration = Duration::from_secs(1800);

/// Is this address a video? One whose name does not say so is asked for its type.
async fn is_video(ctx: &Ctx, address: &str) -> bool {
    match kind(address) {
        Kind::Video => true,
        Kind::Picture => false,
        Kind::Unknown => ctx.http.get(address).send().await.is_ok_and(|r| {
            r.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.starts_with("video/"))
        }),
    }
}

/// Hands LinkedIn a video as a file: its id there, once LinkedIn can play it. LinkedIn says which bytes go where; they
/// are read and sent one part (4 MB) after another, so the whole video is never in memory.
async fn linkedin_video(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
    video: &str,
) -> Result<String, String> {
    let src = ctx
        .http
        .get(video)
        .timeout(MOVING)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !src.status().is_success() {
        return Err(format!("Could not download the video ({}).", src.status()));
    }
    let size = src
        .content_length()
        .ok_or("The video URL must report its size (Content-Length).")?;
    if size > VIDEO_BYTES {
        return Err("LinkedIn takes videos of at most 500 MB.".into());
    }
    let ask = json!({ "initializeUploadRequest": {
        "owner": author(conn), "fileSizeBytes": size, "uploadCaptions": false, "uploadThumbnail": false,
    } });
    let url = ctx.url("https://api.linkedin.com/rest/videos?action=initializeUpload");
    let v = sent(linked(conn, ctx.http.post(url), token).json(&ask)).await?;
    let id = value_str(&v["value"]["video"]);
    let parts = v["value"]["uploadInstructions"].as_array();
    let parts = parts
        .filter(|p| !p.is_empty() && !id.is_empty())
        .ok_or("LinkedIn did not open an upload.")?;
    let mut body = src.bytes_stream();
    let mut waiting: Vec<u8> = Vec::new();
    let mut done = Vec::new();
    for part in parts {
        let to = value_str(&part["uploadUrl"]);
        let (first, last) = (part["firstByte"].as_u64(), part["lastByte"].as_u64());
        let length = first
            .zip(last)
            .and_then(|(a, b)| usize::try_from((b + 1).checked_sub(a)?).ok())
            .filter(|_| to.starts_with("https://www.linkedin.com/"))
            .ok_or("LinkedIn did not open an upload.")?;
        while waiting.len() < length {
            let Some(chunk) = body.next().await else {
                return Err("The video ended before all of it was read.".into());
            };
            waiting
                .extend_from_slice(&chunk.map_err(|_| "The video broke off while it was read.")?);
        }
        let rest = waiting.split_off(length);
        let bytes = std::mem::replace(&mut waiting, rest);
        let put = ctx.http.put(ctx.url(&to)).timeout(MOVING);
        let put = put.header("Content-Type", "application/octet-stream");
        let took = put.body(bytes).send().await.map_err(|e| e.to_string())?;
        let mark = took.headers().get("etag").and_then(|v| v.to_str().ok());
        match mark.filter(|_| took.status().is_success()) {
            Some(mark) => done.push(mark.to_owned()),
            None => {
                return Err(format!(
                    "LinkedIn did not take the video ({}).",
                    took.status()
                ));
            }
        }
    }
    let ask = json!({ "finalizeUploadRequest": {
        "video": id, "uploadToken": value_str(&v["value"]["uploadToken"]), "uploadedPartIds": done,
    } });
    let url = ctx.url("https://api.linkedin.com/rest/videos?action=finalizeUpload");
    sent(linked(conn, ctx.http.post(url), token).json(&ask)).await?;
    let at = ctx.url(&format!(
        "https://api.linkedin.com/rest/videos/{}",
        crate::storage::encode(&id)
    ));
    for attempt in 0..tries(true) {
        let s = sent(linked(conn, ctx.http.get(&at), token)).await?;
        match s["status"].as_str() {
            Some("AVAILABLE") => return Ok(id),
            Some("PROCESSING_FAILED") => {
                return Err(format!(
                    "LinkedIn could not process the video: {}",
                    value_str(&s["processingFailureReason"])
                ));
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(if attempt == 0 { 500 } else { 3000 })).await;
    }
    Err("LinkedIn was still processing the video after some minutes.".into())
}

/// A picture at LinkedIn, with what it shows.
fn described(id: String, alt: Option<(&'static str, String)>) -> Value {
    let mut picture = json!({ "id": id });
    if let Some((field, words)) = alt {
        picture[field] = json!(words);
    }
    picture
}

async fn linkedin(ctx: &Ctx, conn: &mut Conn, p: &Post<'_>) -> Result<Sent, String> {
    let (token, _) = oauth::access_token(ctx, conn).await?;
    let seen = if p.set.linkedin_visibility == "connections" {
        "CONNECTIONS"
    } else {
        "PUBLIC"
    };
    let mut body = json!({
        "author": author(conn), "commentary": p.words(), "visibility": seen,
        "distribution": { "feedDistribution": "MAIN_FEED", "targetEntities": [], "thirdPartyDistributionChannels": [] },
        "lifecycleState": "PUBLISHED", "isReshareDisabledByAuthor": p.set.no_reshare
    });
    if p.format == "carousel" {
        let mut pictures = Vec::new();
        for (n, m) in p.media.iter().enumerate() {
            let id = linkedin_picture(ctx, conn, &token, m).await?;
            pictures.push(described(id, p.alt_of(n, "altText")));
        }
        body["content"] = json!({ "multiImage": { "images": pictures } });
    } else if let Some(m) = p.first()
        && is_video(ctx, m).await
    {
        let id = linkedin_video(ctx, conn, &token, m).await?;
        body["content"] = json!({ "media": { "id": id, "title": truncate(p.title, 200) } });
    } else if let Some(m) = p.first() {
        let id = linkedin_picture(ctx, conn, &token, m).await?;
        body["content"] = json!({ "media": described(id, p.alt_of(0, "altText")) });
    }
    let url = ctx.url("https://api.linkedin.com/rest/posts");
    let res = linked(conn, ctx.http.post(url), &token)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let urn = res
        .headers()
        .get("x-restli-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    json_or_error(res).await?;
    let link = (!urn.is_empty()).then(|| format!("https://www.linkedin.com/feed/update/{urn}/"));
    Ok(published(urn, link))
}

pub async fn tweet(ctx: &Ctx, conn: &mut Conn, body: &Value) -> Result<Sent, String> {
    let (token, _) = oauth::access_token(ctx, conn).await?;
    let url = ctx.url("https://api.x.com/2/tweets");
    let v = sent(ctx.http.post(url).bearer_auth(token).json(body)).await?;
    let id = value_str(&v["data"]["id"]);
    let link = Some(format!("https://x.com/i/web/status/{id}"));
    Ok(published(id, link))
}

/// Who sees a new video on YouTube: what the connection says, and nobody else unless it says so.
fn visibility(conn: &Conn) -> &'static str {
    match conn.cfg("visibility").as_str() {
        "public" => "public",
        "unlisted" => "unlisted",
        _ => "private",
    }
}

/// X takes a file in pieces of this size.
const X_PIECE: usize = 4 * 1024 * 1024;
/// What X takes from an account without a subscription.
const X_PICTURE: u64 = 5 * 1024 * 1024;
const X_VIDEO: u64 = 512 * 1024 * 1024;
const X_UPLOAD: &str = "https://api.x.com/2/media/upload";

/// A post on X, with its pictures or its video handed over first.
async fn x_post(ctx: &Ctx, conn: &mut Conn, p: &Post<'_>) -> Result<Sent, String> {
    let mut body = json!({ "text": p.words() });
    if !p.media.is_empty() {
        let (token, _) = oauth::access_token(ctx, conn).await?;
        let mut ids = Vec::new();
        for address in &p.media {
            ids.push(x_upload(ctx, &token, address).await?);
        }
        body["media"] = json!({ "media_ids": ids });
    }
    if p.set.ai_generated {
        body["made_with_ai"] = json!(true);
    }
    if p.set.paid_partnership {
        body["paid_partnership"] = json!(true);
    }
    match p.set.who_can_reply.as_str() {
        "following" => body["reply_settings"] = json!("following"),
        "mentioned" => body["reply_settings"] = json!("mentionedUsers"),
        _ => {}
    }
    tweet(ctx, conn, &body).await
}

/// Reads the file at an address and gives it to X piece by piece: its id there, once X has read it.
async fn x_upload(ctx: &Ctx, token: &str, address: &str) -> Result<String, String> {
    let src = ctx
        .http
        .get(address)
        .timeout(Duration::from_secs(3600))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !src.status().is_success() {
        return Err(format!("Could not download the media ({}).", src.status()));
    }
    let len = src
        .content_length()
        .ok_or("The address of the media must report its size (Content-Length).")?;
    let said = src
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let mime = x_mime(said, address).ok_or("X takes JPEG, PNG, WebP, GIF, MP4 and MOV files.")?;
    let (category, most) = match mime {
        "image/gif" => ("tweet_gif", X_PICTURE * 3),
        m if m.starts_with("image/") => ("tweet_image", X_PICTURE),
        _ => ("tweet_video", X_VIDEO),
    };
    if len > most {
        return Err(format!(
            "X takes a file of this kind of at most {} MB.",
            most / 1024 / 1024
        ));
    }
    let start = json!({ "media_type": mime, "total_bytes": len, "media_category": category });
    let url = ctx.url(&format!("{X_UPLOAD}/initialize"));
    let v = sent(ctx.http.post(url).bearer_auth(token).json(&start))
        .await
        .map_err(|e| {
            if e.starts_with("403") {
                format!("{e} When this account was connected before pictures and videos could be sent to X, press Authorize on it in Integrations again.")
            } else {
                e
            }
        })?;
    let id = value_str(&v["data"]["id"]);
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("X did not open an upload.".into());
    }
    let mut body = src.bytes_stream();
    let (mut held, mut piece) = (Vec::new(), 0u32);
    loop {
        let next = body.next().await;
        let last = next.is_none();
        if let Some(chunk) = next {
            held.extend_from_slice(&chunk.map_err(|_| "The media broke off while it was read.")?);
        }
        while held.len() >= X_PIECE || (last && !held.is_empty()) {
            let rest = held.split_off(held.len().min(X_PIECE));
            x_append(ctx, token, &id, piece, std::mem::replace(&mut held, rest)).await?;
            piece += 1;
        }
        if last {
            break;
        }
    }
    let url = ctx.url(&format!("{X_UPLOAD}/{id}/finalize"));
    let mut v = sent(
        ctx.http
            .post(url)
            .bearer_auth(token)
            .header("Content-Length", "0"),
    )
    .await?;
    // A video is read at X for a while; it can be posted once that succeeded.
    for _ in 0..120 {
        let info = &v["data"]["processing_info"];
        match info["state"].as_str() {
            None | Some("succeeded") => return Ok(id),
            Some("failed") => return Err("X could not process the media.".into()),
            _ => {}
        }
        let wait = info["check_after_secs"].as_u64().unwrap_or(5).min(30);
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let q = [("command", "STATUS"), ("media_id", id.as_str())];
        let url = ctx.url(X_UPLOAD);
        v = sent(ctx.http.get(url).query(&q).bearer_auth(token)).await?;
    }
    Err("The media was still processing at X after some minutes.".into())
}

/// One piece of a file, as the form X wants it in.
async fn x_append(
    ctx: &Ctx,
    token: &str,
    id: &str,
    piece: u32,
    bytes: Vec<u8>,
) -> Result<(), String> {
    let edge = format!("dashapp{}", uuid::Uuid::new_v4().simple());
    let mut form = format!(
        "--{edge}\r\nContent-Disposition: form-data; name=\"segment_index\"\r\n\r\n{piece}\r\n\
         --{edge}\r\nContent-Disposition: form-data; name=\"media\"; filename=\"piece\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    form.extend(bytes);
    form.extend(format!("\r\n--{edge}--\r\n").into_bytes());
    let url = ctx.url(&format!("{X_UPLOAD}/{id}/append"));
    let req = ctx
        .http
        .post(url)
        .bearer_auth(token)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={edge}"),
        )
        .body(form)
        .timeout(Duration::from_secs(600));
    let res = req.send().await.map_err(|e| e.to_string())?;
    if res.status().is_success() {
        return Ok(());
    }
    json_or_error(res).await.map(|_| ())
}

/// The kind of file as X names it, from what the server says, else from the address.
fn x_mime(said: &str, address: &str) -> Option<&'static str> {
    const TAKEN: [&str; 6] = [
        "image/jpeg",
        "image/png",
        "image/webp",
        "image/gif",
        "video/mp4",
        "video/quicktime",
    ];
    let said = said.split(';').next().unwrap_or_default().trim();
    if let Some(m) = TAKEN.iter().find(|m| m.eq_ignore_ascii_case(said)) {
        return Some(m);
    }
    let path = url::Url::parse(address).ok()?.path().to_ascii_lowercase();
    let ending = path.rsplit_once('.')?.1;
    Some(match ending {
        "jpg" | "jpeg" => TAKEN[0],
        "png" => TAKEN[1],
        "webp" => TAKEN[2],
        "gif" => TAKEN[3],
        "mp4" | "m4v" => TAKEN[4],
        "mov" => TAKEN[5],
        _ => return None,
    })
}

async fn youtube(ctx: &Ctx, conn: &mut Conn, p: &Post<'_>) -> Result<Sent, String> {
    let wanted = match p.set.youtube_visibility.as_str() {
        "public" => "public",
        "unlisted" => "unlisted",
        "private" => "private",
        _ => visibility(conn),
    };
    let video = p.media[0];
    let (token, _) = oauth::access_token(ctx, conn).await?;
    let src = ctx
        .http
        .get(video)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !src.status().is_success() {
        return Err(format!("Could not download the video ({}).", src.status()));
    }
    let len = src
        .content_length()
        .ok_or("The video URL must report its size (Content-Length).")?;
    let mime = src
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let title = if p.title.is_empty() {
        truncate(p.text, 90)
    } else {
        p.title.to_owned()
    };
    let mut about = json!({
        "snippet": { "title": title, "description": p.words(), "categoryId": "22" },
        "status": { "privacyStatus": wanted }
    });
    let mut url =
        "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status"
            .to_owned();
    // What was not ticked is not declared: the channel's own defaults stand.
    if p.set.paid_partnership {
        url.push_str(",paidProductPlacementDetails");
        about["paidProductPlacementDetails"] = json!({ "hasPaidProductPlacement": true });
    }
    if p.set.quiet_upload {
        url.push_str("&notifySubscribers=false");
    }
    if p.set.ai_generated {
        about["status"]["containsSyntheticMedia"] = json!(true);
    }
    if p.set.made_for_kids {
        about["status"]["selfDeclaredMadeForKids"] = json!(true);
    }
    if !p.set.video_tags.is_empty() {
        about["snippet"]["tags"] = json!(p.set.video_tags);
    }
    let init = ctx
        .http
        .post(ctx.url(&url))
        .bearer_auth(&token)
        .header("X-Upload-Content-Length", len.to_string())
        .header("X-Upload-Content-Type", &mime)
        .json(&about)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let session = init
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    json_or_error(init).await?;
    let session = session.ok_or("YouTube did not open an upload session.")?;
    let put = ctx
        .http
        .put(session)
        .header("Content-Type", mime)
        .header("Content-Length", len.to_string())
        .body(reqwest::Body::wrap_stream(src.bytes_stream()))
        .timeout(Duration::from_secs(3600));
    let made = sent(put).await?;
    let id = value_str(&made["id"]);
    let link = Some(format!("https://youtu.be/{id}"));
    let mut out = published(id, link);
    // YouTube says what it made of it: a project Google has not audited gets private videos only.
    if let Some(got) = made["status"]["privacyStatus"].as_str()
        && got != wanted
    {
        out.detail = Some(format!(
            "YouTube made this video {got}, not {wanted}. Until Google has audited the API project, its videos stay private."
        ));
    }
    Ok(out)
}

/* ------------------------------- first comment ------------------------------ */

async fn say_first(ctx: &Ctx, conn: &mut Conn, post: &str, text: &str) -> Result<(), String> {
    let message = [("message", text.to_owned())];
    match conn.provider.id.clone().as_str() {
        "facebook" => {
            let url = format!("https://graph.facebook.com/{META}/{post}/comments");
            form(ctx, &url, &conn.secret("page_token"), &message).await?;
        }
        "instagram" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let url = read::insta(conn, &format!("{post}/comments"));
            form(ctx, &url, &token, &message).await?;
        }
        "threads" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let fields = [
                ("media_type", "TEXT".to_owned()),
                ("text", text.to_owned()),
                ("reply_to_id", post.to_owned()),
            ];
            thread(ctx, conn, &token, &fields, false).await?;
        }
        "linkedin" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let url = format!(
                "https://api.linkedin.com/rest/socialActions/{}/comments",
                crate::storage::encode(post)
            );
            let body =
                json!({ "actor": author(conn), "object": post, "message": { "text": text } });
            sent(linked(conn, ctx.http.post(ctx.url(&url)), &token).json(&body)).await?;
        }
        "x" => {
            let body = json!({ "text": text, "reply": { "in_reply_to_tweet_id": post } });
            tweet(ctx, conn, &body).await?;
        }
        _ => return Err("a private video takes no comments.".into()),
    }
    Ok(())
}

/* ---------------------------------- removal --------------------------------- */

/// Deletes a post at its network. One that is gone already counts as deleted.
async fn delete(ctx: &Ctx, conn: &mut Conn, post: &str) -> Result<(), String> {
    let http = &ctx.http;
    let id = crate::storage::encode(post);
    let req = match conn.provider.id.clone().as_str() {
        "facebook" => http
            .delete(ctx.url(&format!("https://graph.facebook.com/{META}/{id}")))
            .bearer_auth(conn.secret("page_token")),
        "threads" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            http.delete(ctx.url(&format!("{THREADS}/{id}")))
                .bearer_auth(token)
        }
        "linkedin" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let url = ctx.url(&format!("https://api.linkedin.com/rest/posts/{id}"));
            linked(conn, http.delete(url), &token)
        }
        "x" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            http.delete(ctx.url(&format!("https://api.x.com/2/tweets/{id}")))
                .bearer_auth(token)
        }
        "youtube" => {
            let (token, _) = oauth::access_token(ctx, conn).await?;
            let url = ctx.url("https://youtube.googleapis.com/youtube/v3/videos");
            http.delete(url).query(&[("id", post)]).bearer_auth(token)
        }
        _ => {
            return Err(format!(
                "{} lets nobody delete a post from outside: delete it in its app.",
                conn.provider.name
            ));
        }
    };
    let res = req.send().await.map_err(|e| e.to_string())?;
    if res.status().as_u16() == 404 {
        return Ok(());
    }
    json_or_error(res).await.map(|_| ())
}

/// Takes a published post down, by its delivery. The portal that published it hears of it from the delivery.
pub async fn remove(
    ext: &Integrations,
    records: &Records,
    org: &str,
    d: &RecordView,
) -> Result<RecordView, String> {
    let s = |k: &str| d.values.get(k).map(value_str).unwrap_or_default();
    match (s("channel").as_str(), s("status").as_str()) {
        ("post", "removed") => return Ok(d.clone()),
        ("post", "published") => {}
        _ => return Err("This is not a published post.".into()),
    }
    let (post, at) = (s("reference"), s("connectionId"));
    if post.is_empty() {
        return Err("The network gave this post no id, so it cannot be deleted from here.".into());
    }
    let doc = store::coll(&records.db)
        .find_one(doc! { "_id": &at, "org": org })
        .await
        .map_err(|e| e.to_string())?
        .ok_or("The connection that published it is no longer in Integrations.")?;
    let mut conn = store::open(&ext.vault, &doc)?;
    if conn.provider.category != Category::Social {
        return Err("This is not a published post.".into());
    }
    let before = conn.secrets.clone();
    let shadow = conn.clone();
    let done = calls::logged(
        records,
        &shadow,
        "remove",
        delete(&ext.ctx, &mut conn, &post),
    )
    .await;
    if conn.secrets != before {
        store::save_secrets(&records.db, &ext.vault, &conn)
            .await
            .map_err(|e| e.to_string())?;
    }
    let mut v = d.values.clone();
    let said = match &done {
        Ok(()) => {
            v.insert("status".into(), json!("removed"));
            String::new()
        }
        Err(e) => format!("The post could not be deleted: {}", truncate(e, 300)),
    };
    v.insert("error".into(), json!(said));
    let by = Actor::person("integrations@events");
    records
        .update(org, MODULE, &d.id, &v, d.version, &by)
        .await
        .map_err(|e| e.message)?;
    if done.is_err() {
        return Err(said);
    }
    let now = records.get(org, MODULE, &d.id).await;
    now.map_err(|e| e.message)?
        .ok_or_else(|| "The delivery is gone.".into())
}

/// The same for an agent, by the delivery's id.
pub async fn remove_by_hand(
    ext: &Integrations,
    records: &Records,
    org: &str,
    id: &str,
) -> ApiResult<Value> {
    let d = records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such delivery."))?;
    let now = remove(ext, records, org, &d)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(
        json!({ "id": now.id, "status": now.values.get("status"), "summary": now.values.get("summary") }),
    )
}

/// `{ "status": "queued", "post": "<id of the marketing post>" }`
pub async fn on_removal(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
) -> Result<(), String> {
    let values = &ev.data["values"];
    if values["status"] != "queued" {
        return Ok(());
    }
    let source = source_ref(ev).ok_or("the event has no record id")?;
    let post = value_str(&values["post"]);
    let outcome = async {
        let d = records
            .find_by_source(&ev.org_id, MODULE, &format!("marketing.posts:{post}"))
            .await
            .map_err(|e| e.message)?
            .ok_or("Integrations did not publish this post.")?;
        remove(ext, records, &ev.org_id, &d).await
    }
    .await;
    let done = if outcome.is_ok() {
        "completed"
    } else {
        "failed"
    };
    let back = json!({ "status": done, "post": post, "error": outcome.err() });
    dispatch::reply(records, ev, REMOVAL_ANSWER, &source, &post, back).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_tell_what_they_lead_to() {
        assert_eq!(kind("https://x.example/a.JPG?sig=1"), Kind::Picture);
        assert_eq!(kind("https://x.example/a.mp4"), Kind::Video);
        assert_eq!(kind("https://x.example/a"), Kind::Unknown);
        assert_eq!(kind("a.mp4"), Kind::Unknown);
        let v = |x: Value| x.as_object().unwrap().clone();
        assert!(!slow(&v(json!({ "mediaUrl": "https://x.example/a.jpg" }))));
        assert!(slow(&v(json!({ "mediaUrl": "https://x.example/a.mov" }))));
        assert!(slow(&v(json!({ "format": "story" }))));
        assert!(slow(&v(json!({ "network": "youtube" }))));
        assert!(slow(&v(
            json!({ "mediaUrls": ["https://x.example/a.jpg"] })
        )));
        assert!(!slow(&v(json!({ "format": "post", "mediaUrls": "" }))));
    }
}
