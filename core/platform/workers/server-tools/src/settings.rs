//! What the server tools may touch, from their environment (`platform/server-tools.env`, written by deploy.sh). The page
//! in Tech can never add a database, a container or a command: only this file on the server says what there is.

use std::path::PathBuf;

/// The label a container must carry before production data may be copied over its database.
pub const STAGING_LABEL: &str = "dashapp.role=staging-database";

#[derive(Debug, Clone)]
pub struct Settings {
    pub token: String,
    pub port: u16,
    /// The docker program.
    pub docker: String,
    /// The compose project whose containers are shown and handled; no other container is.
    pub project: String,
    /// Compose services that run MongoDB, the main one first.
    pub databases: Vec<String>,
    /// The compose project and service of the staging database.
    pub staging: Option<(String, String)>,
    /// Services nobody may stop from the page.
    pub guarded: Vec<String>,
    /// This program's own service.
    pub own: String,
    /// Backups, jobs and the audit log.
    pub store: PathBuf,
    /// Finished app builds, `<app>/<version>/`.
    pub installers: Option<PathBuf>,
    /// The same folder as the server itself names it: Docker mounts it into the container of a build.
    pub installers_host: String,
    /// The image that builds the apps; without it nothing is built here.
    pub builder: Option<String>,
    /// Memory a build may use, in megabytes. It does not start when the server has less than that to spare.
    pub builder_memory: u64,
    /// Room a build needs on the disk, in bytes, besides `spare`.
    pub builder_room: u64,
    /// Room that must stay free on the disk, in bytes.
    pub spare: u64,
}

/// A name that is safe as a compose service, a project or a database.
pub fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Only `SERVER_TOOLS_TOKEN` is needed; the rest has the defaults of the production stack.
pub fn from(get: impl Fn(&str) -> Option<String>) -> Result<Settings, String> {
    let get = |k: &str| {
        get(k)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let number = |k: &str, or: u64| -> Result<u64, String> {
        get(k).map_or(Ok(or), |v| {
            v.parse().map_err(|_| format!("{k} must be a number"))
        })
    };
    let token = get("SERVER_TOOLS_TOKEN")
        .filter(|t| t.len() >= 24)
        .ok_or("SERVER_TOOLS_TOKEN of at least 24 characters is required")?;
    let databases = list(&get("DATABASES").unwrap_or_else(|| "platform-mongo".into()));
    let project = get("PROJECT").unwrap_or_else(|| "dashapp".into());
    let staging = match get("STAGING_DATABASE") {
        None => None,
        Some(v) => Some(
            v.split_once('/')
                .map(|(p, s)| (p.to_owned(), s.to_owned()))
                .ok_or("STAGING_DATABASE is written as <compose project>/<service>")?,
        ),
    };
    let named = databases
        .iter()
        .chain([&project])
        .chain(staging.iter().flat_map(|(p, s)| [p, s]));
    if let Some(bad) = named.into_iter().find(|n| !plain(n)) {
        return Err(format!("\"{bad}\" is not a name of a project or service"));
    }
    if databases.is_empty() {
        return Err("DATABASES names no service".into());
    }
    if let Some((p, s)) = &staging
        && *p == project
        && databases.contains(s)
    {
        return Err(
            "STAGING_DATABASE is one of the DATABASES: production cannot be copied over itself"
                .into(),
        );
    }
    let own = get("OWN_SERVICE").unwrap_or_else(|| "worker-server-tools".into());
    let guarded = get("GUARDED").map_or_else(
        || {
            ["rabbitmq", "portal-tech", "portal"]
                .map(str::to_owned)
                .to_vec()
        },
        |v| list(&v),
    );
    Ok(Settings {
        token,
        port: u16::try_from(number("PORT", 8080)?).map_err(|_| "PORT is too high")?,
        docker: get("DOCKER").unwrap_or_else(|| "docker".into()),
        project,
        databases,
        staging,
        guarded,
        own,
        store: get("STORE_DIR").map_or_else(|| "/backups".into(), PathBuf::from),
        installers: get("INSTALLERS_DIR").map(PathBuf::from),
        installers_host: get("INSTALLERS_HOST_DIR").unwrap_or_else(|| "/srv/dashapp-builds".into()),
        builder: get("APP_BUILDER_IMAGE").filter(|v| !v.starts_with('-')),
        builder_memory: number("BUILDER_MEMORY_MB", 5120)?,
        builder_room: number("BUILDER_ROOM_MB", 8192)? * 1024 * 1024,
        spare: number("SPARE_MB", 2048)? * 1024 * 1024,
    })
}

impl Settings {
    /// Whether stopping this service from the page is refused.
    pub fn is_guarded(&self, service: &str) -> bool {
        service == self.own
            || self.databases.iter().any(|d| d == service)
            || self.guarded.iter().any(|g| g == service)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: (&str, &str) = ("SERVER_TOOLS_TOKEN", "a-token-of-twenty-four-characters");

    fn with(pairs: &[(&str, &str)]) -> Result<Settings, String> {
        from(|k| {
            pairs
                .iter()
                .chain([&TOKEN])
                .find(|p| p.0 == k)
                .map(|p| p.1.to_owned())
        })
    }

    #[test]
    fn the_defaults_are_the_production_stack() {
        let s = with(&[]).unwrap();
        assert_eq!((s.port, s.project.as_str()), (8080, "dashapp"));
        assert_eq!(s.databases, ["platform-mongo"]);
        assert!(s.staging.is_none() && s.installers.is_none() && s.builder.is_none());
        for kept in [
            "platform-mongo",
            "rabbitmq",
            "portal-tech",
            "worker-server-tools",
        ] {
            assert!(s.is_guarded(kept), "{kept}");
        }
        assert!(!s.is_guarded("portal-crm"));
    }

    #[test]
    fn what_cannot_work_is_refused_at_the_start() {
        assert!(from(|_| None).unwrap_err().contains("SERVER_TOOLS_TOKEN"));
        for (k, v, why) in [
            ("PORT", "x", "number"),
            ("PORT", "70000", "too high"),
            ("DATABASES", ",", "no service"),
            ("DATABASES", "a b", "not a name"),
            ("PROJECT", "--rm", "not a name"),
            ("STAGING_DATABASE", "mongo", "<compose project>/<service>"),
            ("STAGING_DATABASE", "dashapp/platform-mongo", "over itself"),
        ] {
            let e = with(&[(k, v)]).unwrap_err();
            assert!(e.contains(why), "{k}={v}: {e}");
        }
        let s = with(&[
            ("STAGING_DATABASE", "staging/platform-mongo"),
            ("GUARDED", "api"),
            ("INSTALLERS_DIR", "/installers"),
            ("SPARE_MB", "1"),
        ])
        .unwrap();
        assert_eq!(s.staging.as_ref().unwrap().0, "staging");
        assert!(s.is_guarded("api") && !s.is_guarded("rabbitmq"));
        assert_eq!(s.spare, 1024 * 1024);
    }
}
