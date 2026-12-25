//! The apps whose files this server keeps, each in a folder of its own named by its id. A request names an app by that id
//! only; everything a build is started with comes from this list.

use serde_json::{Value, json};

/// How an app is built here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    /// One of the kinds of `core/platform/mobile`, which is its id.
    Kind,
    /// A Gradle project of its own, in this folder of `core/platform`.
    Project(&'static str),
    /// Not here: its workflow sends the files.
    Elsewhere,
}

#[derive(Debug, Clone, Copy)]
pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    /// Who uses it.
    pub about: &'static str,
    pub made: Made,
}

const fn app(id: &'static str, name: &'static str, about: &'static str, made: Made) -> App {
    App {
        id,
        name,
        about,
        made,
    }
}

pub const APPS: [App; 15] = [
    app("salon", "DashApp Salon", "Customers of a salon", Made::Kind),
    app(
        "salon-team",
        "DashApp Salon Team",
        "The team of a salon",
        Made::Kind,
    ),
    app("food", "DashApp Food", "Guests of a restaurant", Made::Kind),
    app(
        "food-team",
        "DashApp Food Team",
        "The team of a restaurant",
        Made::Kind,
    ),
    app(
        "laundry",
        "DashApp Laundry",
        "Customers of a laundry",
        Made::Kind,
    ),
    app(
        "laundry-team",
        "DashApp Laundry Team",
        "The team of a laundry",
        Made::Kind,
    ),
    app("rider", "DashApp Rider", "Delivery partners", Made::Kind),
    app(
        "realestate",
        "DashApp Real Estate",
        "Buyers of a property",
        Made::Kind,
    ),
    app(
        "shop",
        "DashApp Shop",
        "Shoppers of an online store",
        Made::Kind,
    ),
    app(
        "bookings",
        "DashApp Bookings",
        "Guests of events and rentals",
        Made::Kind,
    ),
    app("employee", "DashApp Employee", "Employees", Made::Kind),
    app("crm", "DashApp CRM", "The sales team", Made::Kind),
    app(
        "client",
        "DashApp Client",
        "Clients of an agency",
        Made::Project("portals/client/app"),
    ),
    app(
        "tracker-phone",
        "DashApp Time Tracker",
        "Employees, on a phone",
        Made::Project("portals/tracker/app"),
    ),
    app(
        "tracker",
        "Time Tracker for computers",
        "Employees, on Windows, Mac and Linux",
        Made::Elsewhere,
    ),
];

pub fn find(id: &str) -> Option<&'static App> {
    APPS.iter().find(|a| a.id == id)
}

impl App {
    pub fn is_built_here(&self) -> bool {
        self.made != Made::Elsewhere
    }

    /// The Gradle project it is built from.
    pub fn project(&self) -> &'static str {
        match self.made {
            Made::Project(dir) => dir,
            _ => "mobile",
        }
    }

    /// The start of its file names: `DashApp-Food`.
    pub fn file(&self) -> String {
        self.name.replace(' ', "-")
    }

    pub fn shown(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "about": self.about, "buildable": self.is_built_here() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_kind_of_the_phone_app_is_in_the_list() {
        let platform = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let config =
            platform.join("mobile/composeApp/src/commonMain/kotlin/cloud/dashapp/mobile/Config.kt");
        let text = std::fs::read_to_string(config).unwrap();
        let kinds = text
            .split_once("enum class Kind(")
            .and_then(|(_, t)| t.split_once(") {"))
            .unwrap()
            .1;
        // An entry is `Name(` on a line of its own, and its id on the next one.
        let lines: Vec<&str> = kinds.lines().map(str::trim).collect();
        let mut there: Vec<&str> = lines
            .windows(2)
            .filter(|w| w[0].ends_with('(') && w[0].starts_with(char::is_uppercase))
            .filter_map(|w| w[1].strip_prefix('"')?.strip_suffix("\","))
            .collect();
        let mut ours: Vec<&str> = APPS
            .iter()
            .filter(|a| a.made == Made::Kind)
            .map(|a| a.id)
            .collect();
        there.sort_unstable();
        ours.sort_unstable();
        assert_eq!(ours, there);
        for a in APPS.iter().filter(|a| a.is_built_here()) {
            assert!(
                platform.join(a.project()).join("gradlew").is_file(),
                "{}",
                a.id
            );
        }
    }
}
