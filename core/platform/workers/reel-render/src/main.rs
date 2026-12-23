//! The reel renderer (`core/platform/workers/reel-render`): turns Marketing's reel export jobs into video files with
//! FFmpeg and keeps them in Uploads. It has no database and no web port: it hears and tells events, and calls the
//! portals on the private network. See README.md.

mod bus;
mod places;
mod plan;
mod platform;
mod render;
mod settings;
#[cfg(test)]
mod tests;
mod timeline;

use std::process::ExitCode;
use std::time::Duration;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let (url, renderer) = match settings::from(|k| std::env::var(k).ok()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("reel-render: {e}");
            return ExitCode::FAILURE;
        }
    };
    let worker = bus::Bus { renderer };
    let keys = [bus::HEARS.to_owned()];
    let mut wait = Duration::from_secs(1);
    loop {
        if let Err(e) = portal_engine::workers::serve(&url, platform::NAME, &keys, &worker).await {
            tracing::warn!(error = %e, "event connection lost; reconnecting");
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(30));
    }
}
