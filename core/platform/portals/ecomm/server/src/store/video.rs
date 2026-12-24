//! The video of a product: a link to YouTube or Vimeo, or to a video file. The page of the product plays it in its
//! gallery; only the players of those two may be shown in a frame ([`CSP`]).

use serde_json::{Value, json};

/// Videos and their players may come from outside, nothing else.
pub const CSP: &str = "default-src 'self'; img-src 'self' data: https:; media-src 'self' https:; style-src 'self' 'unsafe-inline'; \
font-src 'self' data:; connect-src 'self'; frame-src https://www.youtube-nocookie.com https://player.vimeo.com; \
frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";

/// How the page plays a link: `{ kind: frame | file, src }`, or null when it cannot.
pub fn played(link: &str) -> Value {
    let Some(rest) = link.trim().strip_prefix("https://") else {
        return Value::Null;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let host = host.strip_prefix("m.").unwrap_or(host);
    let frame = |start: &str, id: &str, digits: bool| {
        let fits = |c: char| {
            c.is_ascii_digit() || (!digits && (c.is_ascii_alphanumeric() || "-_".contains(c)))
        };
        let id: String = id.chars().take_while(|c| fits(*c)).take(20).collect();
        if id.len() < 5 {
            Value::Null
        } else {
            json!({ "kind": "frame", "src": format!("{start}{id}") })
        }
    };
    let youtube = |id: &str| frame("https://www.youtube-nocookie.com/embed/", id, false);
    match host {
        "youtu.be" => youtube(path),
        "youtube.com" | "youtube-nocookie.com" => {
            let named = ["shorts/", "embed/", "live/"]
                .iter()
                .find_map(|p| path.strip_prefix(p));
            let asked = path.split_once('?').map_or("", |(_, q)| q);
            let watched = asked.split('&').find_map(|p| p.strip_prefix("v="));
            named.or(watched).map_or(Value::Null, youtube)
        }
        "vimeo.com" | "player.vimeo.com" => {
            let id = path.strip_prefix("video/").unwrap_or(path);
            frame("https://player.vimeo.com/video/", id, true)
        }
        _ => {
            let file = path.split(['?', '#']).next().unwrap_or("").to_lowercase();
            if [".mp4", ".webm", ".mov", ".m4v"]
                .iter()
                .any(|e| file.ends_with(e))
            {
                json!({ "kind": "file", "src": link.trim() })
            } else {
                Value::Null
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_what_it_knows() {
        let src = |link: &str| played(link)["src"].as_str().unwrap_or("").to_owned();
        let tube = "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ";
        for link in [
            "https://www.youtube.com/watch?list=x&v=dQw4w9WgXcQ&t=3",
            "https://youtu.be/dQw4w9WgXcQ?si=1",
            "https://m.youtube.com/shorts/dQw4w9WgXcQ",
        ] {
            assert_eq!(src(link), tube, "{link}");
        }
        let vimeo = "https://player.vimeo.com/video/76979871";
        assert_eq!(src("https://vimeo.com/76979871/abc"), vimeo);
        let file = "https://cdn.example/Tee.MP4?v=2";
        assert_eq!(played(file), json!({ "kind": "file", "src": file }));
        for link in [
            "",
            "http://youtu.be/dQw4w9WgXcQ",
            "https://youtube.com/@shop",
            "https://youtu.be/a\"b",
            "https://x.example/page",
        ] {
            assert!(played(link).is_null(), "{link}");
        }
    }
}
