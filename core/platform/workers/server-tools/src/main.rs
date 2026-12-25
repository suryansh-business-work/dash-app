//! The server tools (`core/platform/workers/server-tools`): the one program of the platform that may speak to Docker. It
//! takes and puts back database backups, copies masked data to staging, shows and switches containers, runs ready-made
//! commands, builds the phone apps and keeps their files, for the platform's admins, through the Tech portal. It has no page and no address
//! on the internet. See README.md.

mod apps;
mod backup;
mod builds;
mod clone;
mod commands;
mod docker;
mod http;
mod installers;
mod redact;
mod restore;
mod settings;
mod store;
#[cfg(test)]
mod tests;
mod work;

use std::process::ExitCode;
use std::sync::Arc;

/// Asks the running program whether it is well; the image has no curl.
async fn healthy(port: u16) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let ask = async {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        s.write_all(b"GET /health HTTP/1.0\r\nhost: localhost\r\n\r\n")
            .await?;
        let mut text = String::new();
        s.read_to_string(&mut text).await?;
        Ok::<_, std::io::Error>(text.contains(" 200 "))
    };
    tokio::time::timeout(std::time::Duration::from_secs(4), ask)
        .await
        .is_ok_and(|r| r.unwrap_or(false))
}

async fn serve() -> Result<(), String> {
    let settings = settings::from(|k| std::env::var(k).ok())?;
    let port = settings.port;
    let tools = Arc::new(work::Tools::new(settings)?);
    tools.recover().await;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .map_err(|e| format!("port {port}: {e}"))?;
    tracing::info!(port, "server tools ready");
    axum::serve(listener, http::router(tools))
        .with_graceful_shutdown(portal_engine::shutdown_signal())
        .await
        .map_err(|e| e.to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        let port = std::env::var("PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(8080);
        return if healthy(port).await {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("server-tools: {e}");
            ExitCode::FAILURE
        }
    }
}
