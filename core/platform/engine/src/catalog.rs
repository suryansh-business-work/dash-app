//! The platform catalog (`catalog/apps.json`): every portal's id, name, group, host port and use case.

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, Deserialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub group: String,
    pub port: u16,
    pub summary: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SuperAdmin {
    pub name: String,
    pub host: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    pub domain: String,
    pub superadmin: SuperAdmin,
    pub apps: Vec<App>,
}

impl Catalog {
    pub fn app(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn ids(&self) -> Vec<String> {
        self.apps.iter().map(|a| a.id.clone()).collect()
    }
}

pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../catalog/apps.json"))
            .expect("catalog/apps.json is checked in CI")
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_catalog() {
        let c = super::catalog();
        assert_eq!(c.domain, "dashapp.cloud");
        assert_eq!(c.apps.len(), 28);
        assert_eq!(c.app("client").unwrap().port, 9117);
        assert_eq!(c.app("integrations").unwrap().port, 9116);
        assert_eq!(c.app("crm").unwrap().port, 9105);
        assert!(c.app("nope").is_none());
        assert!(c.ids().contains(&"hr".to_owned()));
    }
}
