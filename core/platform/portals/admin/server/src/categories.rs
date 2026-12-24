//! The three-level category tree: a super category has no parent, a category sits under a super category and a
//! sub-category under a category. Siblings may not share a name (compared by slug); deleting a category deletes
//! everything under it.

use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

pub const NAME_MIN: usize = 2;
pub const NAME_MAX: usize = 80;
pub const DESCRIPTION_MAX: usize = 2000;
pub const ICON_MAX: usize = 1000;
pub const SORT_MAX: i64 = 9999;
pub const SLUG_MAX: usize = 120;

/// `Dry Food & Treats!` → `dry-food-treats`; accents are folded first, so `Café Meetups` → `cafe-meetups`.
pub fn slugify(value: &str) -> String {
    let folded: String = value
        .nfkd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect::<String>()
        .to_lowercase();
    let slug = folded
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    slug.chars().take(SLUG_MAX).collect()
}

pub fn level_label(level: &str) -> &'static str {
    match level {
        "super" => "super category",
        "category" => "category",
        _ => "sub-category",
    }
}

/// Is `parent` (its level, or None for no parent) right for a record of `level`?
pub fn check_parent(level: &str, parent: Option<&str>) -> Result<(), String> {
    match (level, parent) {
        ("super", None) => Ok(()),
        ("super", Some(_)) => Err("A super category must not have a parent".into()),
        ("category" | "sub", None) => Err(format!("A {} needs a parent", level_label(level))),
        ("category", Some("super")) | ("sub", Some("category")) => Ok(()),
        ("category", Some(_)) => Err("A category's parent must be a super category".into()),
        ("sub", Some(_)) => Err("A sub-category's parent must be a category".into()),
        _ => Err("Choose super category, category or sub-category".into()),
    }
}

/// What is wrong with an icon: it is an icon name, an emoji or an image address, so an address has to be one.
pub fn icon_problem(icon: &str) -> Option<String> {
    let icon = icon.trim();
    if icon.chars().count() > ICON_MAX {
        Some(format!("Keep it under {ICON_MAX} characters"))
    } else if icon.contains(':') && !crate::settings::is_http_url(icon) {
        Some("Use an icon name, an emoji or an address that starts with https://".into())
    } else {
        None
    }
}

/// The checks the category form makes, by field: name length, description and icon length, sort order range.
pub fn check_fields(
    name: &str,
    description: &str,
    icon: &str,
    sort_order: Option<f64>,
) -> portal_engine::values::FieldErrors {
    let mut e = portal_engine::values::FieldErrors::new();
    let n = name.trim().chars().count();
    if n == 0 {
        e.insert("name".into(), "Name is required".into());
    } else if n < NAME_MIN {
        e.insert(
            "name".into(),
            format!("Name must be at least {NAME_MIN} characters"),
        );
    } else if n > NAME_MAX {
        e.insert(
            "name".into(),
            format!("Name must be {NAME_MAX} characters or fewer"),
        );
    }
    if description.trim().chars().count() > DESCRIPTION_MAX {
        e.insert(
            "description".into(),
            format!("Keep it under {DESCRIPTION_MAX} characters"),
        );
    }
    if let Some(m) = icon_problem(icon) {
        e.insert("icon".into(), m);
    }
    if let Some(s) = sort_order
        && (s.fract() != 0.0 || !(0.0..=9999.0).contains(&s))
    {
        e.insert(
            "sortOrder".into(),
            format!("Use a whole number from 0 to {SORT_MAX}"),
        );
    }
    if slugify(name).is_empty() && n > 0 {
        e.insert("name".into(), "Use at least one letter or digit".into());
    }
    e
}

/// Every record under `root` (not `root` itself), given `(id, parent)` pairs.
pub fn descendants(nodes: &[(String, Option<String>)], root: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_owned()];
    while let Some(parent) = stack.pop() {
        for (id, p) in nodes {
            if p.as_deref() == Some(parent.as_str()) && id != root && out.insert(id.clone()) {
                stack.push(id.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_fold_accents_and_punctuation() {
        assert_eq!(slugify("Dry Food & Treats!"), "dry-food-treats");
        assert_eq!(slugify("Café Meetups"), "cafe-meetups");
        assert_eq!(slugify("  Multiple   Spaces  "), "multiple-spaces");
        assert_eq!(slugify("UPPER_case 2"), "upper-case-2");
        assert_eq!(slugify("!!!"), "");
        assert_eq!(slugify(&"a".repeat(200)).len(), SLUG_MAX);
    }

    #[test]
    fn parents_follow_the_levels() {
        assert!(check_parent("super", None).is_ok());
        assert_eq!(
            check_parent("super", Some("super")).unwrap_err(),
            "A super category must not have a parent"
        );
        assert_eq!(
            check_parent("category", None).unwrap_err(),
            "A category needs a parent"
        );
        assert_eq!(
            check_parent("sub", None).unwrap_err(),
            "A sub-category needs a parent"
        );
        assert!(check_parent("category", Some("super")).is_ok());
        assert_eq!(
            check_parent("category", Some("category")).unwrap_err(),
            "A category's parent must be a super category"
        );
        assert!(check_parent("sub", Some("category")).is_ok());
        assert_eq!(
            check_parent("sub", Some("super")).unwrap_err(),
            "A sub-category's parent must be a category"
        );
        assert!(check_parent("other", None).is_err());
    }

    #[test]
    fn field_rules() {
        assert!(check_fields("Sports", "", "", Some(0.0)).is_empty());
        assert_eq!(check_fields("", "", "", None)["name"], "Name is required");
        assert_eq!(
            check_fields("A", "", "", None)["name"],
            "Name must be at least 2 characters"
        );
        assert_eq!(
            check_fields(&"a".repeat(81), "", "", None)["name"],
            "Name must be 80 characters or fewer"
        );
        assert_eq!(
            check_fields("Sports", "", "", Some(1.5))["sortOrder"],
            "Use a whole number from 0 to 9999"
        );
        assert!(check_fields("Sports", "", "", Some(10_000.0)).contains_key("sortOrder"));
        assert!(check_fields("Sports", "", "", Some(-1.0)).contains_key("sortOrder"));
        assert!(check_fields("Sports", &"d".repeat(2001), "", None).contains_key("description"));
        assert_eq!(
            check_fields("!!", "", "", None)["name"],
            "Use at least one letter or digit"
        );
    }

    #[test]
    fn finds_every_descendant() {
        let n = |id: &str, p: Option<&str>| (id.to_owned(), p.map(str::to_owned));
        let nodes = vec![
            n("sports", None),
            n("ball", Some("sports")),
            n("football", Some("ball")),
            n("cricket", Some("ball")),
            n("water", Some("sports")),
            n("arts", None),
            n("painting", Some("arts")),
        ];
        let d = descendants(&nodes, "sports");
        assert_eq!(
            d.into_iter().collect::<Vec<_>>(),
            vec!["ball", "cricket", "football", "water"]
        );
        assert!(descendants(&nodes, "football").is_empty());
    }
}
