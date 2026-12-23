//! The renderer's settings, from its environment (`platform/reel-render.env`, written by deploy.sh).

use crate::places::Places;
use crate::platform::Platform;
use crate::render::Renderer;
use std::path::PathBuf;
use std::time::Duration;

/// `AMQP_URL` and `INTERNAL_TOKEN` are needed; the rest has defaults for the production stack.
pub fn from(get: impl Fn(&str) -> Option<String>) -> Result<(String, Renderer), String> {
    let get = |k: &str| {
        get(k)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let amqp = get("AMQP_URL").ok_or("AMQP_URL is required")?;
    let token = get("INTERNAL_TOKEN")
        .filter(|t| t.len() >= 24)
        .ok_or("INTERNAL_TOKEN of at least 24 characters is required")?;
    let places = Places::new(
        &get("PUBLIC_URL_PATTERN").unwrap_or_else(|| "https://{id}.dashapp.cloud".into()),
        &get("PRIVATE_URL_PATTERN").unwrap_or_else(|| "http://portal-{id}:8080".into()),
    )?;
    let number = |k: &str, or: u64| -> Result<u64, String> {
        get(k).map_or(Ok(or), |v| {
            v.parse()
                .ok()
                .filter(|n| *n > 0)
                .ok_or(format!("{k} must be a number above 0"))
        })
    };
    let mut platform = Platform::new(places, &token);
    platform.max_bytes = number("MAX_MEDIA_MB", 500)? * 1024 * 1024;
    let renderer = Renderer {
        platform,
        ffmpeg: get("FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
        ffprobe: get("FFPROBE").unwrap_or_else(|| "ffprobe".into()),
        font: get("REEL_FONT")
            .unwrap_or_else(|| "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into()),
        work: get("WORK_DIR")
            .map_or_else(|| std::env::temp_dir().join("reel-render"), PathBuf::from),
        threads: u32::try_from(number("RENDER_THREADS", 2)?).unwrap_or(2),
        limit: Duration::from_secs(number("RENDER_LIMIT_MINUTES", 60)? * 60),
    };
    Ok((amqp, renderer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| m.get(k).cloned()
    }

    const TOKEN: &str = "a-token-of-twenty-four-characters";

    #[test]
    fn the_settings_come_from_the_environment() {
        let (amqp, r) = from(env(&[
            ("AMQP_URL", " amqp://r "),
            ("INTERNAL_TOKEN", TOKEN),
        ]))
        .unwrap();
        assert_eq!(amqp, "amqp://r");
        assert_eq!(
            (r.ffmpeg.as_str(), r.ffprobe.as_str(), r.threads),
            ("ffmpeg", "ffprobe", 2)
        );
        assert_eq!(r.limit, Duration::from_secs(3600));
        assert_eq!(r.platform.max_bytes, 500 * 1024 * 1024);
        assert_eq!(
            r.platform.places.public("uploads"),
            "https://uploads.dashapp.cloud"
        );
        assert!(r.font.ends_with("DejaVuSans-Bold.ttf"));
        let (_, r) = from(env(&[
            ("AMQP_URL", "amqp://r"),
            ("INTERNAL_TOKEN", TOKEN),
            ("PUBLIC_URL_PATTERN", "https://{id}.example.com"),
            ("PRIVATE_URL_PATTERN", "http://{id}:8080"),
            ("FFMPEG", "/bin/ffmpeg"),
            ("FFPROBE", "/bin/ffprobe"),
            ("REEL_FONT", "/f.ttf"),
            ("WORK_DIR", "/work"),
            ("RENDER_THREADS", "4"),
            ("RENDER_LIMIT_MINUTES", "5"),
            ("MAX_MEDIA_MB", "10"),
        ]))
        .unwrap();
        assert_eq!(
            (
                r.ffmpeg.as_str(),
                r.font.as_str(),
                r.work,
                r.threads,
                r.limit
            ),
            (
                "/bin/ffmpeg",
                "/f.ttf",
                PathBuf::from("/work"),
                4,
                Duration::from_secs(300)
            )
        );
        assert_eq!(r.platform.places.private("uploads"), "http://uploads:8080");
        assert_eq!(r.platform.max_bytes, 10 * 1024 * 1024);
    }

    #[test]
    fn what_is_missing_or_wrong_is_named() {
        let says = |pairs: &[(&str, &str)]| from(env(pairs)).err().unwrap_or_default();
        assert_eq!(says(&[]), "AMQP_URL is required");
        assert!(
            says(&[("AMQP_URL", "a"), ("INTERNAL_TOKEN", "short")]).starts_with("INTERNAL_TOKEN")
        );
        assert!(
            says(&[
                ("AMQP_URL", "a"),
                ("INTERNAL_TOKEN", TOKEN),
                ("PUBLIC_URL_PATTERN", "http://x")
            ])
            .starts_with("The public pattern")
        );
        for k in ["MAX_MEDIA_MB", "RENDER_THREADS", "RENDER_LIMIT_MINUTES"] {
            for v in ["0", "many"] {
                assert_eq!(
                    says(&[("AMQP_URL", "a"), ("INTERNAL_TOKEN", TOKEN), (k, v)]),
                    format!("{k} must be a number above 0")
                );
            }
        }
    }
}
