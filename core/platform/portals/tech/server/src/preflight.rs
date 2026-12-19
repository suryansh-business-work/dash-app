//! The checks before a build of an app goes to a store. Each one passes, warns or stops: a stop cannot be passed over,
//! a warning has to be read and accepted. They look only at what Tech was told; nothing is asked of the stores.

use crate::clock::days_between;
use serde_json::{Value, json};
use std::cmp::Ordering;

/// A version as its numbers: `v2.10.1-rc.1` is 2, 10, 1.
pub fn numbers(version: &str) -> Vec<u64> {
    let plain = version.trim().trim_start_matches(['v', 'V']);
    let plain = plain.split(['-', '+', ' ']).next().unwrap_or_default();
    let mut all: Vec<u64> = plain.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    while all.len() > 1 && all.last() == Some(&0) {
        all.pop();
    }
    all
}

pub fn is_version(s: &str) -> bool {
    let core = s.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    (2..=4).contains(&parts.len())
        && s.len() <= 40
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() < 10 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Everything the checks look at.
#[derive(Debug, Default, Clone)]
pub struct Facts {
    pub production: bool,
    pub built: bool,
    /// The build was made for production.
    pub for_production: bool,
    pub app_identifier: String,
    pub build_identifier: String,
    pub version: String,
    pub number: i64,
    /// The highest build number that went out before, and the version people have now.
    pub last_number: Option<i64>,
    pub live_version: Option<String>,
    pub signing_expires: Option<String>,
    pub today: String,
    pub has_file: bool,
    pub has_notes: bool,
    /// This version was with testers before.
    pub tested: bool,
    pub open_errors: usize,
    /// The version of a production release that is not over yet.
    pub running: Option<String>,
}

/// One check: its key, its name, pass, warn or stop, and the words.
type Check = (&'static str, &'static str, &'static str, String);

fn yes_or(
    key: &'static str,
    label: &'static str,
    yes: bool,
    otherwise: &'static str,
    words: (&str, &str),
) -> Check {
    if yes {
        (key, label, "pass", words.0.to_owned())
    } else {
        (key, label, otherwise, words.1.to_owned())
    }
}

fn identity(f: &Facts) -> Check {
    let (got, want) = (&f.build_identifier, &f.app_identifier);
    let (state, said) = if got.is_empty() {
        ("warn", "The build does not say which app it is.".to_owned())
    } else if got == want {
        ("pass", format!("It is {want}."))
    } else {
        ("stop", format!("It is {got}, but this app is {want}."))
    };
    ("identity", "It is this app", state, said)
}

fn number(f: &Facts) -> Check {
    let (state, said) = match f.last_number {
        Some(last) if f.number <= last => (
            "stop",
            format!("Build {last} went out already. Stores refuse a number that is not higher."),
        ),
        Some(last) => ("pass", format!("Build {} follows {last}.", f.number)),
        None => ("pass", "It is the first build that goes out.".to_owned()),
    };
    ("number", "Its number is higher", state, said)
}

fn version(f: &Facts) -> Check {
    let (state, said) = match f.live_version.as_deref() {
        None => ("pass", "No version is live yet.".to_owned()),
        Some(live) => match numbers(&f.version).cmp(&numbers(live)) {
            Ordering::Less => ("stop", format!("{live} is live, which is newer.")),
            Ordering::Equal => (
                "warn",
                format!("{live} is live already, with another build."),
            ),
            Ordering::Greater => ("pass", format!("It follows {live}.")),
        },
    };
    ("version", "Its version is newer", state, said)
}

fn signing(f: &Facts) -> Check {
    let ends = f.signing_expires.as_deref();
    let (state, said) = match ends.and_then(|d| days_between(&f.today, d)) {
        None => (
            "warn",
            "Nobody wrote down when the signing certificate ends.".to_owned(),
        ),
        Some(d) if d < 0 => ("stop", "The signing certificate has ended.".to_owned()),
        Some(d) if d < 30 => ("warn", format!("The signing certificate ends in {d} days.")),
        Some(d) => (
            "pass",
            format!("The signing certificate lasts {d} more days."),
        ),
    };
    ("signing", "It is signed for long enough", state, said)
}

fn errors(f: &Facts) -> Check {
    let (state, said) = match f.open_errors {
        0 => ("pass", "No open error began with this version.".to_owned()),
        n => (
            "warn",
            format!("Open errors that began with this version: {n}."),
        ),
    };
    ("errors", "No new errors", state, said)
}

fn running(f: &Facts) -> Check {
    let (state, said) = match &f.running {
        None => ("pass", "Nothing else is on its way.".to_owned()),
        Some(v) => (
            "stop",
            format!("{v} is not over yet. Finish or cancel it first."),
        ),
    };
    ("running", "One release at a time", state, said)
}

pub fn checks(f: &Facts) -> Vec<Value> {
    let built = (
        "It was built without a problem.",
        "This build failed. Make a new one.",
    );
    let place = (
        "It talks to production.",
        "It was made for staging. Customers would see test data.",
    );
    let file = (
        "The build has a link to its file.",
        "The build has no link to its file.",
    );
    let notes = ("There are notes.", "Write what is new first.");
    let tested = (
        "This version was with testers.",
        "This version was never with testers.",
    );
    let unnoted = if f.production { "stop" } else { "warn" };
    let mut all = vec![
        yes_or("built", "The build is finished", f.built, "stop", built),
        identity(f),
        number(f),
        signing(f),
        yes_or("file", "The file can be found", f.has_file, "warn", file),
        yes_or(
            "notes",
            "People can read what is new",
            f.has_notes,
            unnoted,
            notes,
        ),
    ];
    if f.production {
        let label = "It is a production build";
        all.extend([
            yes_or("environment", label, f.for_production, "stop", place),
            version(f),
            yes_or("tested", "Testers had it", f.tested, "warn", tested),
            errors(f),
            running(f),
        ]);
    }
    all.into_iter()
        .map(|(key, label, state, detail)| {
            json!({ "key": key, "label": label, "state": state, "detail": detail })
        })
        .collect()
}

/// The worst of the checks: pass, warn or stop.
pub fn verdict(checks: &[Value]) -> &'static str {
    let any = |state: &str| checks.iter().any(|c| c["state"] == state);
    if any("stop") {
        "stop"
    } else if any("warn") {
        "warn"
    } else {
        "pass"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Facts {
        Facts {
            production: true,
            built: true,
            for_production: true,
            app_identifier: "cloud.acme.app".into(),
            build_identifier: "cloud.acme.app".into(),
            version: "2.1.0".into(),
            number: 21,
            last_number: Some(20),
            live_version: Some("2.0".into()),
            signing_expires: Some("2027-12-31".into()),
            today: "2026-12-19".into(),
            has_file: true,
            has_notes: true,
            tested: true,
            open_errors: 0,
            running: None,
        }
    }

    fn state(f: &Facts, key: &str) -> String {
        let all = checks(f);
        let one = all.iter().find(|c| c["key"] == key).unwrap();
        one["state"].as_str().unwrap().to_owned()
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(numbers("2.10") > numbers("2.9.9"));
        assert_eq!(numbers("v1.4.0"), numbers("1.4"));
        assert_eq!(numbers("1.4.0-rc.1"), [1, 4]);
        for ok in ["1.0", "1.4.0", "1.4.0-rc.1", "26.12.1.4"] {
            assert!(is_version(ok), "{ok}");
        }
        for no in ["1", "v1.0", "1..2", "1.2.3.4.5", "one.two", "1.99999999999"] {
            assert!(!is_version(no), "{no}");
        }
    }

    #[test]
    fn a_good_build_passes_and_each_fault_is_named() {
        assert_eq!(verdict(&checks(&good())), "pass");
        let with = |change: fn(&mut Facts)| {
            let mut f = good();
            change(&mut f);
            f
        };
        type Case = (&'static str, &'static str, fn(&mut Facts));
        let cases: [Case; 17] = [
            ("built", "stop", |f| f.built = false),
            ("environment", "stop", |f| f.for_production = false),
            ("identity", "warn", |f| f.build_identifier.clear()),
            ("identity", "stop", |f| f.build_identifier = "x.y".into()),
            ("number", "stop", |f| f.number = 20),
            ("number", "pass", |f| f.last_number = None),
            ("version", "stop", |f| f.version = "1.9".into()),
            ("version", "warn", |f| f.version = "2.0.0".into()),
            ("version", "pass", |f| f.live_version = None),
            ("signing", "warn", |f| f.signing_expires = None),
            ("signing", "stop", |f| {
                f.signing_expires = Some("2026-12-01".into())
            }),
            ("signing", "warn", |f| {
                f.signing_expires = Some("2027-01-01".into())
            }),
            ("file", "warn", |f| f.has_file = false),
            ("notes", "stop", |f| f.has_notes = false),
            ("tested", "warn", |f| f.tested = false),
            ("errors", "warn", |f| f.open_errors = 2),
            ("running", "stop", |f| f.running = Some("2.0".into())),
        ];
        for (key, expected, change) in cases {
            assert_eq!(state(&with(change), key), expected, "{key}");
        }
        // Testers may have what customers may not.
        let test = with(|f| {
            f.production = false;
            f.for_production = false;
            f.has_notes = false;
        });
        assert_eq!(verdict(&checks(&test)), "warn");
    }
}
