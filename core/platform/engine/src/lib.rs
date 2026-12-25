//! `portal-engine`: everything a dashapp.cloud organization portal runs on. A portal crate only supplies its
//! definition: `fn main() -> ExitCode { portal_engine::run(include_str!("../../portal.json")) }`.

pub mod access;
pub mod aggregate;
pub mod ai;
pub mod asks;
pub mod auth;
pub mod bell;
pub mod blobs;
pub mod boards;
pub mod brand;
pub mod bulk;
pub mod cache;
pub mod calendar;
pub mod catalog;
pub mod changes;
pub mod checkout;
pub mod clock;
pub mod config;
pub mod customer;
pub mod def;
pub mod definitions;
pub mod docx;
pub mod error;
pub mod events;
pub mod extension;
pub mod file_checks;
mod file_events;
pub mod files;
pub mod film;
pub mod geo;
pub mod http;
pub mod i18n;
pub mod imports;
pub mod internal;
#[cfg(test)]
mod it;
pub mod jobs;
pub mod kit;
pub mod limits;
pub mod links;
pub mod live;
pub mod lookups;
pub mod mail;
pub mod mcp;
pub mod mcp_access;
pub mod media;
pub mod modes;
pub mod money;
pub mod net;
pub mod own_fields;
pub mod pace;
pub mod payslip;
pub mod pdf;
pub mod presence;
pub mod ratelimit;
pub mod reactions;
mod record_actions;
pub mod records;
pub mod revoked;
pub mod schedule;
pub mod screen_errors;
pub mod seal;
pub mod search;
pub mod sender;
pub mod setup;
pub mod sheets;
pub mod sisters;
pub mod staff;
pub mod tenancy;
#[cfg(test)]
pub(crate) mod testdata;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod tours;
pub mod usage;
pub mod values;
pub mod vault;
pub mod views;
pub mod workers;
pub mod writes;

use auth::Auth;
use axum::middleware;
use config::Config;
use def::PortalDef;
use events::EventStatus;
use futures::FutureExt;
use mongodb::Client;
use mongodb::bson::doc;
use mongodb::options::ClientOptions;
use records::Records;
use sha2::{Digest, Sha256};
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::sync::Notify;

/// This process's id: who holds a job's or a schedule's lease, and which replica wrote a relayed live event.
pub fn instance() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| uuid::Uuid::new_v4().simple().to_string())
}

/// Parses the definition, reads the environment and serves until SIGTERM or Ctrl+C.
pub fn run(definition: &str) -> ExitCode {
    run_with(definition, None)
}

/// [`run`] for a portal with an [`extension::Extension`].
pub fn run_with(definition: &str, ext: Option<Arc<dyn extension::Extension>>) -> ExitCode {
    // `portal healthcheck`: the container's health check (distroless images have no curl).
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return healthcheck(
            std::env::var("PORT")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(8080),
        );
    }
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();
    let def = match PortalDef::parse(definition) {
        Ok(d) => d,
        Err(e) => return fail(&e),
    };
    let cfg = match Config::from_env(&def.id) {
        Ok(c) => c,
        Err(e) => return fail(&e),
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => return fail(&e.to_string()),
    };
    match runtime.block_on(serve(def, cfg, ext, shutdown_signal())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

/// Asks this container's own `/health` and succeeds on HTTP 200.
pub fn healthcheck(port: u16) -> ExitCode {
    use std::io::{Read, Write};
    let probe = || -> std::io::Result<bool> {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let mut s = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        s.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut head = [0_u8; 12];
        s.read_exact(&mut head)?;
        Ok(head.starts_with(b"HTTP/1.1 200") || head.starts_with(b"HTTP/1.0 200"))
    };
    if probe().unwrap_or(false) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn fail(e: &str) -> ExitCode {
    tracing::error!(error = %e, "portal failed to start");
    eprintln!("{e}");
    ExitCode::FAILURE
}

/// Connects to MongoDB (waiting until it is ready), starts the event loop and serves HTTP until `shutdown`.
pub async fn serve(
    def: PortalDef,
    cfg: Config,
    ext: Option<Arc<dyn extension::Extension>>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), String> {
    let shutdown = shutdown.boxed().shared();
    let (records, auth) = connect(def, &cfg, ext, shutdown.clone()).await?;
    let Some(records) = records else {
        return Ok(());
    };
    let status = Arc::new(EventStatus::default());
    if let Some(url) = cfg.amqp_url.clone() {
        status.set("down");
        tokio::spawn(events::run(records.clone(), url, status.clone()));
        if let Err(e) = mcp_access::tell_tools(&records).await {
            tracing::warn!(error = %e, "telling the MCP portal about this portal's tools failed");
        }
        if let Err(e) = definitions::start(&records).await {
            tracing::warn!(error = %e, "telling the other portals what this portal is made of failed");
        }
    }
    tokio::spawn(sweep_files(records.clone()));
    tokio::spawn(jobs::run(records.clone()));
    tokio::spawn(schedule::run(records.clone()));
    tokio::spawn(setup::watch(records.clone()));
    tokio::spawn(live::relay(records.live.clone()));
    tokio::spawn(limits::run(records.clone()));
    tokio::spawn(pace::run(records.clone()));
    tokio::spawn(modes::watch(records.clone()));
    tokio::spawn(revoked::watch(records.clone()));
    tokio::spawn(presence::run(records.clone()));
    tokio::spawn(records.cache.clone().run());
    tokio::spawn(tell_texts(records.clone(), cfg.static_dir.clone()));
    let app = router(records, Arc::new(cfg.clone()), auth, status);
    let listener = tokio::net::TcpListener::bind(cfg.bind)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!(addr = %cfg.bind, portal = %cfg.portal, "portal listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
        .map_err(|e| e.to_string())
}

/// Every hour, removes uploaded files that no record has used for a day (`files::sweep`) and tells other portals about
/// the ones they have not heard of (`file_events::announce`).
async fn sweep_files(records: Records) {
    let mut every = tokio::time::interval(Duration::from_secs(3600));
    loop {
        every.tick().await;
        let cutoff = mongodb::bson::DateTime::from_millis(
            mongodb::bson::DateTime::now().timestamp_millis() - files::ORPHAN_AFTER_MS,
        );
        match files::sweep(&records, cutoff).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(removed = n, "removed unused files"),
            Err(e) => tracing::warn!(error = %e, "removing unused files failed"),
        }
        match file_events::announce(&records).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(files = n, "told other portals about stored files"),
            Err(e) => tracing::warn!(error = %e, "telling about stored files failed"),
        }
    }
}

/// Tells the Localization portal which texts this portal shows (`i18n::announce`).
async fn tell_texts(records: Records, web: std::path::PathBuf) {
    if let Err(e) = i18n::announce(&records, &web).await {
        tracing::warn!(error = %e, "telling which texts the portal shows failed");
    }
}

/// MongoDB, indexes and sign-in. `None` when shutdown came first.
pub async fn connect(
    def: PortalDef,
    cfg: &Config,
    ext: Option<Arc<dyn extension::Extension>>,
    shutdown: impl Future<Output = ()> + Clone + Send,
) -> Result<(Option<Records>, Arc<Auth>), String> {
    let cache = match &cfg.redis_url {
        Some(url) => cache::Cache::redis(url, &cfg.mongodb_db, &def),
        None => cache::Cache::default(),
    };
    connect_with(def, cfg, ext, shutdown, cache).await
}

/// [`connect`] with a response cache that is already made.
pub(crate) async fn connect_with(
    def: PortalDef,
    cfg: &Config,
    ext: Option<Arc<dyn extension::Extension>>,
    shutdown: impl Future<Output = ()> + Clone + Send,
    cache: cache::Cache,
) -> Result<(Option<Records>, Arc<Auth>), String> {
    config::remember_app_urls(&cfg.app_url_pattern);
    // The extension's MCP tools (names, schemas) are checked before anything else, so a bad one stops the portal.
    mcp::extension_tools(ext.as_ref())?;
    // So are the building blocks it turns on (job kinds, schedules, prompts, …).
    let hooks = Arc::new(extension::Hooks::build(&def, ext.as_ref())?);
    let revoked = Arc::new(revoked::Revoked::default());
    let auth = Arc::new(match (&cfg.dev_user, &cfg.sso_public_key) {
        (Some(email), _) => {
            tracing::warn!(
                email,
                "PORTAL_DEV: every request is signed in as a platform admin"
            );
            Auth::dev(email)
        }
        (None, Some(pem)) => Auth::sso_unless(pem, revoked.clone())?,
        (None, None) => return Err("no SSO public key".into()),
    });
    let mut options = ClientOptions::parse(&cfg.mongodb_uri)
        .await
        .map_err(|e| e.to_string())?;
    cache.watch(&mut options);
    let client = Client::with_options(options).map_err(|e| e.to_string())?;
    let db = client.database(&cfg.mongodb_db);
    let live = live::Live::new(&db, &def.id).knowing(revoked.clone());
    let mut records = Records {
        db: db.clone(),
        client,
        def: Arc::new(def),
        org_defs: setup::OrgDefs::default(),
        transactions: false,
        events: cfg.amqp_url.is_some(),
        outbox_ready: Arc::new(Notify::new()),
        ext,
        hooks,
        live,
        jobs_wake: Arc::new(Notify::new()),
        lookup_state: Arc::default(),
        cache,
        shelf: Arc::default(),
        faults: Arc::default(),
        traffic: Arc::default(),
        pace: Arc::default(),
        mode: Arc::default(),
        presence: Arc::default(),
    };
    let mut attempt = 0_u32;
    loop {
        let ready = async {
            let hello = db.run_command(doc! { "hello": 1 }).await?;
            records.ensure_indexes().await?;
            events::ensure_indexes(&db).await?;
            files::ensure_indexes(&db).await?;
            jobs::ensure_indexes(&db).await?;
            changes::ensure_indexes(&db).await?;
            bulk::ensure_indexes(&db).await?;
            imports::ensure_indexes(&db).await?;
            ai::ensure_indexes(&db).await?;
            lookups::ensure_indexes(&db).await?;
            views::ensure_indexes(&db).await?;
            sender::ensure_indexes(&db).await?;
            links::ensure_indexes(&db).await?;
            media::ensure_indexes(&db).await?;
            geo::ensure_indexes(&records).await?;
            mcp_access::ensure_indexes(&db).await?;
            schedule::ensure(&records).await?;
            setup::load(&records).await?;
            definitions::load(&records).await?;
            limits::load(&records).await?;
            modes::load(&records).await?;
            revoked::ensure_indexes(&db).await?;
            brand::ensure_indexes(&db).await?;
            revoked.load(&db, None).await?;
            Ok::<bool, mongodb::error::Error>(hello.get_str("setName").is_ok())
        };
        match ready.await {
            Ok(replica_set) => {
                records.transactions = replica_set;
                break;
            }
            Err(e) => {
                attempt += 1;
                tracing::warn!(error = %e, attempt, "MongoDB not ready, retrying");
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(2)) => {}
                    () = shutdown.clone() => return Ok((None, auth)),
                }
            }
        }
    }
    if !records.transactions {
        tracing::warn!(
            "MongoDB is not a replica set: records and their events are written without a transaction"
        );
    }
    if cfg.dev_user.is_some() {
        tenancy::ensure_demo(&db).await.map_err(|e| e.to_string())?;
    }
    if let Some(ext) = &records.ext {
        ext.init(&records).await?;
    }
    Ok((Some(records), auth))
}

/// The full app: API, web, and `/mcp` for signed-in people's AI apps and the operator (`MCP_TOKEN`).
pub fn router(
    records: Records,
    cfg: Arc<Config>,
    auth: Arc<Auth>,
    status: Arc<EventStatus>,
) -> axum::Router {
    app(http::AppState {
        records,
        cfg,
        auth,
        status,
        limiter: Arc::new(ratelimit::RateLimiter::default()),
    })
}

/// [`router`] from a ready state, which the API, the extension's routes and its MCP tools all share.
pub fn app(state: http::AppState) -> axum::Router {
    let cfg = state.cfg.clone();
    let guard = middleware::from_fn_with_state(state.clone(), limits::guard);
    let pace = middleware::from_fn_with_state(state.clone(), pace::measure);
    let closed = middleware::from_fn_with_state(state.clone(), modes::guard);
    let app = http::router(state.clone());
    let app = match mcp::service(state.clone(), &cfg.public_host()) {
        Ok(service) => axum::Router::new()
            .nest_service("/mcp", service)
            .layer(middleware::from_fn_with_state(state, mcp_access::gate))
            .merge(app),
        // `connect` refuses to start with such tools, so only an app built without it gets here.
        Err(e) => {
            tracing::error!(error = %e, "MCP is off: the extension's tools are not valid");
            app
        }
    };
    app.layer(closed).layer(guard).layer(pace)
}

/// Constant-time bearer-token check (over fixed-length hashes).
pub fn token_matches(expected: &str, authorization: Option<&str>) -> bool {
    let Some(presented) = authorization.and_then(|h| h.strip_prefix("Bearer ")) else {
        return false;
    };
    Sha256::digest(expected.as_bytes())
        .ct_eq(&Sha256::digest(presented.trim().as_bytes()))
        .into()
}

/// Resolves on SIGTERM (Docker stop) or SIGINT (Ctrl+C).
pub async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("installing the SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    tracing::info!("shutting down");
}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_bearer_tokens() {
        assert!(super::token_matches("secret", Some("Bearer secret")));
        assert!(!super::token_matches("secret", Some("Bearer nope")));
        assert!(!super::token_matches("secret", Some("secret")));
        assert!(!super::token_matches("secret", None));
    }

    /// Every portal definition in the repo parses and passes the engine's checks.
    #[test]
    fn all_portal_definitions_parse() {
        for app in &super::catalog::catalog().apps {
            let path = format!(
                "{}/../portals/{}/portal.json",
                env!("CARGO_MANIFEST_DIR"),
                app.id
            );
            let json = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
            let def = super::def::PortalDef::parse(&json).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(def.id, app.id);
        }
    }
}
