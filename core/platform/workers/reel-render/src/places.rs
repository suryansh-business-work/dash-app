//! Where the renderer may reach: only this platform's own portals, over the private network. A clip's media address is
//! one a person's browser uses (`https://uploads.dashapp.cloud/api/o/acme/library/files/f1/content`, or `/api/...` of
//! Marketing itself); the renderer fetches the same path from the portal's private address instead
//! (`http://portal-uploads:8080/api/...`). An address anywhere else is refused: the renderer downloads nothing from the
//! open web.

use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The public address of a portal, `{id}` for its id: `https://{id}.dashapp.cloud`.
    public: String,
    /// Its private address: `http://portal-{id}:8080`.
    private: String,
}

fn portal_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Places {
    pub fn new(public: &str, private: &str) -> Result<Self, String> {
        let public = public.trim().trim_end_matches('/');
        let private = private.trim().trim_end_matches('/');
        let shaped = |p: &str| p.matches("{id}").count() == 1;
        if !public.starts_with("https://{id}.") || !shaped(public) || !shaped(private) {
            return Err(
                "The public pattern is https://{id}.<domain> and the private one holds {id} once."
                    .into(),
            );
        }
        Ok(Self {
            public: public.to_owned(),
            private: private.to_owned(),
        })
    }

    /// A portal's address for people.
    pub fn public(&self, portal: &str) -> String {
        self.public.replace("{id}", portal)
    }

    /// A portal's address on the private network.
    pub fn private(&self, portal: &str) -> String {
        self.private.replace("{id}", portal)
    }

    /// The portal a public address belongs to, and its path with the query.
    fn portal_of(&self, address: &str) -> Option<(String, String)> {
        let url = Url::parse(address).ok()?;
        let domain = self.public.strip_prefix("https://{id}")?;
        let host = url.host_str()?;
        let id = host.strip_suffix(domain)?;
        let plain = url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none();
        if !plain || !portal_id(id) {
            return None;
        }
        let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
        Some((id.to_owned(), format!("{}{query}", url.path())))
    }

    /// Where to fetch a clip's media from: the private address of the portal that keeps it. `home` is the portal that
    /// relative addresses (`/api/...`) belong to.
    pub fn fetch(&self, address: &str, home: &str) -> Result<String, String> {
        let address = address.trim();
        if address.starts_with('/') && !address.starts_with("//") {
            return Ok(format!("{}{address}", self.private(home)));
        }
        self.portal_of(address)
            .map(|(id, path)| format!("{}{path}", self.private(&id)))
            .ok_or_else(|| {
                format!("{address} is not a file of this platform: put it in Uploads and use it from there.")
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places::new("https://{id}.dashapp.cloud/", "http://portal-{id}:8080").unwrap()
    }

    #[test]
    fn only_the_platforms_own_files_are_fetched_and_over_the_private_network() {
        let p = places();
        assert_eq!(p.public("uploads"), "https://uploads.dashapp.cloud");
        assert_eq!(p.private("uploads"), "http://portal-uploads:8080");
        assert_eq!(
            p.fetch(
                " https://uploads.dashapp.cloud/api/o/acme/library/files/f1/content?v=2 ",
                "marketing"
            )
            .unwrap(),
            "http://portal-uploads:8080/api/o/acme/library/files/f1/content?v=2"
        );
        assert_eq!(
            p.fetch("https://uploads.dashapp.cloud/api/f/k1", "marketing")
                .unwrap(),
            "http://portal-uploads:8080/api/f/k1"
        );
        assert_eq!(
            p.fetch("/api/o/acme/files/x", "marketing").unwrap(),
            "http://portal-marketing:8080/api/o/acme/files/x"
        );
        for bad in [
            "//evil.example.com/a.mp4",
            "https://cdn.example.com/a.mp4",
            "http://uploads.dashapp.cloud/a.mp4",
            "https://uploads.dashapp.cloud:8443/a.mp4",
            "https://me:pw@uploads.dashapp.cloud/a.mp4",
            "https://evil.uploads.dashapp.cloud.example.com/a.mp4",
            "https://Up_loads.dashapp.cloud/a.mp4",
            "https://dashapp.cloud/a.mp4",
            "not an address",
            "ftp://uploads.dashapp.cloud/a",
        ] {
            let e = p.fetch(bad, "marketing").unwrap_err();
            assert!(
                e.ends_with("put it in Uploads and use it from there."),
                "{bad}: {e}"
            );
        }
    }

    #[test]
    fn the_patterns_have_one_place_for_the_id() {
        for (public, private) in [
            ("http://{id}.dashapp.cloud", "http://portal-{id}:8080"),
            ("https://{id}.{id}.cloud", "http://portal-{id}:8080"),
            ("https://{id}.dashapp.cloud", "http://portal:8080"),
        ] {
            assert!(Places::new(public, private).is_err(), "{public} {private}");
        }
    }
}
