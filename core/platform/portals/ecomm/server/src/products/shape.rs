//! What a product is made of besides its plain fields, and the checks on what callers send for it.

use crate::money::{self, Money};
use crate::settings::clean_weeks;
use crate::util::{day_in, new_id};
use portal_engine::values::{FieldErrors, is_date};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const MAX_VARIANTS: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct OptionSet {
    /// Such as Size or Colour.
    pub name: String,
    /// Such as S, M, L.
    pub values: Vec<String>,
}

/// One sellable kind of a product, amounts in minor units.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Variant {
    pub id: String,
    pub sku: String,
    pub barcode: String,
    /// One value per option of the product, in the same order.
    pub options: Vec<String>,
    pub price: i64,
    pub compare_at_price: Option<i64>,
    pub cost: Option<i64>,
    pub weight: Option<i64>,
    /// The packed parcel in whole centimetres.
    pub length: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// One of the product's photos.
    pub image: Option<String>,
    pub active: bool,
    pub stock: i64,
    /// Of what is on the shelf now: the batch, and the days it was made and is good until.
    pub batch: String,
    pub made_on: Option<String>,
    pub expires_on: Option<String>,
    /// How many one order may hold; none: whatever the shop allows.
    pub least: Option<i64>,
    pub most: Option<i64>,
}

impl Variant {
    pub fn label(&self) -> String {
        self.options.join(" / ")
    }

    /// Past the day it was good until.
    pub fn expired(&self) -> bool {
        self.expires_on.as_deref().is_some_and(|d| *d < *day_in(0))
    }

    /// The fewest and the most pieces one order may hold.
    pub fn per_order(&self, shop: i64) -> (i64, i64) {
        let least = self.least.unwrap_or(1);
        (least, self.most.unwrap_or(shop).min(shop).max(least))
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id, "sku": self.sku, "barcode": self.barcode, "options": self.options, "label": self.label(),
            "price": money::major(self.price), "compareAtPrice": money::major_opt(self.compare_at_price),
            "cost": money::major_opt(self.cost), "weight": self.weight,
            "length": self.length, "width": self.width, "height": self.height, "image": self.image, "active": self.active,
            "stock": self.stock, "batch": self.batch, "madeOn": self.made_on, "expiresOn": self.expires_on,
            "least": self.least, "most": self.most, "expired": self.expired(),
        })
    }

    /// The same variant for a copy of its product: no id, SKU, barcode or stock.
    pub fn again(self) -> VariantInput {
        VariantInput {
            options: self.options,
            price: Money(self.price),
            compare_at_price: self.compare_at_price.map(Money),
            cost: self.cost.map(Money),
            weight: self.weight,
            length: self.length,
            width: self.width,
            height: self.height,
            image: self.image,
            active: Some(self.active),
            least: self.least,
            most: self.most,
            ..VariantInput::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Pair {
    pub name: String,
    pub value: String,
}

/// What a product has of one of the shop's filters: Material is Cotton and Linen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Facet {
    /// The filter's record id.
    pub filter: String,
    /// Some of the filter's values.
    pub values: Vec<String>,
}

/// The longer texts of a product's page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Content {
    /// Short selling points.
    pub highlights: Vec<String>,
    /// Facts such as Material: cotton.
    pub specifications: Vec<Pair>,
    /// Questions (name) and answers (value).
    pub questions: Vec<Pair>,
    pub how_to_use: String,
    pub care: String,
}

/// Whether shoppers can get the product again every few weeks, and what it then costs less.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Subscribe {
    pub on: bool,
    /// Every so many weeks, up to 6 choices from 1 to 52; empty: those of the shop.
    pub weeks: Vec<i64>,
    /// Whole percent from 0 to 90 a subscriber pays less; left out: that of the shop.
    pub percent: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    pub options: Vec<OptionSet>,
    pub variants: Vec<Variant>,
    pub content: Content,
    pub facets: Vec<Facet>,
    pub subscribe: Subscribe,
    /// The warehouse it lies in; empty: the main one.
    pub warehouse: String,
    /// Its seller took it off the shop page for a while, and may put it back; staff who change where it stands end this.
    pub paused: bool,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct VariantInput {
    /// The variant to change; leave it out for a new one.
    pub id: Option<String>,
    /// Left empty, one is made.
    pub sku: String,
    pub barcode: String,
    /// One value per option of the product, in the same order; empty for a product without options.
    pub options: Vec<String>,
    pub price: Money,
    /// The old or printed price.
    pub compare_at_price: Option<Money>,
    /// What one piece costs the shop.
    pub cost: Option<Money>,
    /// In grams.
    pub weight: Option<i64>,
    /// The packed parcel in whole centimetres.
    pub length: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// The file id of one of the product's photos.
    pub image: Option<String>,
    /// Left out or true: on sale.
    pub active: Option<bool>,
    /// Starting stock of a new variant. Later changes go through the stock tools.
    pub stock: Option<i64>,
    /// The batch number of what is on the shelf.
    pub batch: String,
    /// The day it was made, 2026-01-31.
    pub made_on: Option<String>,
    /// The last day it is good. After it, the variant cannot be ordered.
    pub expires_on: Option<String>,
    /// The fewest pieces one order may hold.
    pub least: Option<i64>,
    /// The most pieces one order may hold.
    pub most: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// The version read before changing it.
    pub version: Option<i64>,
    /// Plain fields to set: name, slug, status (draft, active, archived), productType, category, brand, tags,
    /// lowStockAt, trackStock, allowBackorder, taxRate, taxCode, images (file ids), shortDescription, description,
    /// badge, featured, returnable, noCod (true: not payable on delivery), video (a YouTube, Vimeo or MP4 link),
    /// videoFile (an uploaded one, shown instead), seoTitle, seoDescription. What is left out stays as it is.
    pub values: Map<String, Value>,
    /// Up to three options (Size, Colour); left out stays as it is.
    pub options: Option<Vec<OptionSet>>,
    /// Every variant of the product; left out stays as it is. A variant that is missing from the list is removed.
    pub variants: Option<Vec<VariantInput>>,
    pub content: Option<Content>,
    /// What the product has of the shop's filters; left out stays as it is.
    pub facets: Option<Vec<Facet>>,
    /// Whether shoppers can subscribe to it; left out stays as it is.
    pub subscribe: Option<Subscribe>,
    /// The id of the warehouse it lies in, empty for the main one; left out stays as it is.
    pub warehouse: Option<String>,
}

fn text(errors: &mut FieldErrors, key: &str, t: &str, max: usize) -> String {
    let t = t.trim();
    if t.chars().count() > max {
        errors.insert(key.to_owned(), format!("Use at most {max} characters."));
    }
    t.to_owned()
}

pub fn clean_options(input: &[OptionSet], errors: &mut FieldErrors) -> Vec<OptionSet> {
    if input.len() > 3 {
        errors.insert("options".into(), "Use at most three options.".into());
    }
    let mut out: Vec<OptionSet> = Vec::new();
    for (i, o) in input.iter().enumerate() {
        let key = format!("options.{i}.name");
        let name = text(errors, &key, &o.name, 40);
        if name.is_empty() {
            errors.insert(key, "Name the option.".into());
        } else if out.iter().any(|x| x.name.eq_ignore_ascii_case(&name)) {
            errors.insert(key, "This option is there twice.".into());
        }
        let key = format!("options.{i}.values");
        let mut values: Vec<String> = Vec::new();
        for v in &o.values {
            let v = text(errors, &key, v, 60);
            if !v.is_empty() && !values.contains(&v) {
                values.push(v);
            }
        }
        if values.is_empty() {
            errors.insert(key, "Add at least one value.".into());
        }
        out.push(OptionSet { name, values });
    }
    out
}

fn clean_pairs(list: &[Pair], key: &str, errors: &mut FieldErrors) -> Vec<Pair> {
    if list.len() > 40 {
        errors.insert(key.to_owned(), "Use at most 40.".into());
    }
    list.iter()
        .map(|p| Pair {
            name: text(errors, key, &p.name, 300),
            value: text(errors, key, &p.value, 2000),
        })
        .filter(|p| !p.name.is_empty() && !p.value.is_empty())
        .collect()
}

pub fn clean_content(c: &Content, errors: &mut FieldErrors) -> Content {
    if c.highlights.len() > 12 {
        errors.insert("highlights".into(), "Use at most 12.".into());
    }
    Content {
        highlights: c
            .highlights
            .iter()
            .map(|h| text(errors, "highlights", h, 200))
            .filter(|h| !h.is_empty())
            .collect(),
        specifications: clean_pairs(&c.specifications, "specifications", errors),
        questions: clean_pairs(&c.questions, "questions", errors),
        how_to_use: text(errors, "howToUse", &c.how_to_use, 3000),
        care: text(errors, "care", &c.care, 3000),
    }
}

pub fn clean_subscribe(s: &Subscribe, errors: &mut FieldErrors) -> Subscribe {
    let weeks = clean_weeks(&s.weeks).unwrap_or_else(|why| {
        errors.insert("subscribe.weeks".into(), why);
        Vec::new()
    });
    if s.percent.is_some_and(|p| !(0..=90).contains(&p)) {
        let why = "Enter a whole number from 0 to 90.";
        errors.insert("subscribe.percent".into(), why.into());
    }
    Subscribe { weeks, ..s.clone() }
}

/// The product's variants from the caller's list. One that is in `before` keeps its id, SKU (when none is given) and
/// stock.
pub fn clean_variants(
    input: &[VariantInput],
    options: &[OptionSet],
    before: &[Variant],
    errors: &mut FieldErrors,
) -> Vec<Variant> {
    let all = if input.is_empty() {
        Some("A product needs at least one variant.".to_owned())
    } else if input.len() > MAX_VARIANTS {
        Some(format!("Use at most {MAX_VARIANTS} variants."))
    } else if options.is_empty() && input.len() > 1 {
        Some("Add an option such as Size to sell more than one variant.".to_owned())
    } else if input.iter().all(|v| v.active == Some(false)) {
        Some("Keep at least one variant on sale.".to_owned())
    } else {
        None
    };
    if let Some(problem) = all {
        errors.insert("variants".into(), problem);
    }
    let mut out: Vec<Variant> = Vec::new();
    for (i, v) in input.iter().enumerate() {
        let was = before
            .iter()
            .find(|b| v.id.as_deref() == Some(b.id.as_str()));
        let one = clean_variant(i, v, options, was, &out, errors);
        out.push(one);
    }
    out
}

fn clean_variant(
    i: usize,
    v: &VariantInput,
    options: &[OptionSet],
    was: Option<&Variant>,
    others: &[Variant],
    errors: &mut FieldErrors,
) -> Variant {
    let key = |k: &str| format!("variants.{i}.{k}");
    if v.id.is_some() && was.is_none() {
        errors.insert(key("id"), "This variant is not there any more.".into());
    }
    let mut sku = text(errors, &key("sku"), &v.sku, 60).to_uppercase();
    if sku.is_empty() {
        sku = was.map(|w| w.sku.clone()).unwrap_or_default();
    }
    if !sku
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
    {
        errors.insert(key("sku"), "Use letters, digits and - _ . / only.".into());
    }
    if !sku.is_empty() && others.iter().any(|x| x.sku == sku) {
        errors.insert(key("sku"), "Two variants have this SKU.".into());
    }
    let picked: Vec<String> = v.options.iter().map(|o| o.trim().to_owned()).collect();
    let fits = picked.len() == options.len()
        && picked
            .iter()
            .zip(options)
            .all(|(p, o)| o.values.contains(p));
    if !fits {
        errors.insert(key("options"), "Choose one value of every option.".into());
    } else if others.iter().any(|x| x.options == picked) && !options.is_empty() {
        errors.insert(key("options"), "This variant is there twice.".into());
    }
    if v.compare_at_price.is_some_and(|c| c.0 > 0 && c <= v.price) {
        errors.insert(
            key("compareAtPrice"),
            "Must be higher than the price.".into(),
        );
    }
    let in_range = |n: Option<i64>| n.is_none_or(|n| (0..=10_000_000).contains(&n));
    if !in_range(v.weight) {
        errors.insert(key("weight"), "Enter whole grams.".into());
    }
    for (k, n) in [
        ("length", v.length),
        ("width", v.width),
        ("height", v.height),
    ] {
        if !in_range(n) {
            errors.insert(key(k), "Enter whole centimetres.".into());
        }
    }
    if !in_range(v.stock) {
        errors.insert(key("stock"), "Enter a whole number from 0.".into());
    }
    let mut day = |k: &str, d: &Option<String>| {
        let d = d.clone().filter(|d| !d.is_empty());
        if d.as_deref().is_some_and(|d| !is_date(d)) {
            errors.insert(key(k), "Enter a day such as 2026-01-31.".into());
        }
        d
    };
    let (made_on, expires_on) = (day("madeOn", &v.made_on), day("expiresOn", &v.expires_on));
    if made_on.is_some() && expires_on.is_some() && expires_on < made_on {
        errors.insert(
            key("expiresOn"),
            "Must be after the day it was made.".into(),
        );
    }
    for (k, n) in [("least", v.least), ("most", v.most)] {
        if n.is_some_and(|n| !(0..=10_000).contains(&n)) {
            errors.insert(key(k), "Enter a whole number from 0 to 10000.".into());
        }
    }
    let (least, most) = (v.least.filter(|n| *n > 1), v.most.filter(|n| *n > 0));
    if most.is_some_and(|m| m < least.unwrap_or(1)) {
        errors.insert(key("most"), "Must not be less than the fewest.".into());
    }
    Variant {
        id: was.map_or_else(new_id, |w| w.id.clone()),
        sku,
        barcode: text(errors, &key("barcode"), &v.barcode, 60),
        options: picked,
        price: v.price.0,
        compare_at_price: v.compare_at_price.map(|m| m.0).filter(|m| *m > 0),
        cost: v.cost.map(|m| m.0),
        weight: v.weight.filter(|w| *w > 0),
        length: v.length.filter(|n| *n > 0),
        width: v.width.filter(|n| *n > 0),
        height: v.height.filter(|n| *n > 0),
        image: v.image.clone().filter(|x| !x.is_empty()),
        active: v.active.unwrap_or(true),
        stock: was.map_or(v.stock.unwrap_or(0), |w| w.stock),
        batch: text(errors, &key("batch"), &v.batch, 60),
        made_on,
        expires_on,
        least,
        most,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(name: &str, values: &[&str]) -> OptionSet {
        OptionSet {
            name: name.into(),
            values: values.iter().map(|v| (*v).to_owned()).collect(),
        }
    }
    fn variant(size: &str, price: i64) -> VariantInput {
        VariantInput {
            options: vec![size.into()],
            price: Money(price),
            ..VariantInput::default()
        }
    }
    fn pair(n: &str, v: &str) -> Pair {
        Pair {
            name: n.into(),
            value: v.into(),
        }
    }

    #[test]
    fn cleans_options_and_variants() {
        let mut e = FieldErrors::new();
        let o = clean_options(&[set(" Size ", &["S", " M ", "S", ""])], &mut e);
        assert_eq!(o, [set("Size", &["S", "M"])]);
        let old = Variant {
            id: "v1".into(),
            sku: "A-1".into(),
            stock: 7,
            ..Variant::default()
        };
        let keep = VariantInput {
            id: Some("v1".into()),
            stock: Some(99),
            ..variant("S", 100)
        };
        let v = clean_variants(&[keep, variant("M", 200)], &o, &[old], &mut e);
        assert!(e.is_empty(), "{e:?}");
        assert_eq!((v[0].sku.as_str(), v[0].stock), ("A-1", 7));
        assert_eq!((v[1].sku.as_str(), v[1].stock, v[1].active), ("", 0, true));
        assert_eq!(v[1].label(), "M");
    }

    #[test]
    fn names_the_problems_of_options() {
        let mut e = FieldErrors::new();
        let list = [
            set("Size", &["S"]),
            set("size", &[]),
            set("", &["x"]),
            set("Other", &["x"]),
        ];
        clean_options(&list, &mut e);
        for k in [
            "options",
            "options.1.name",
            "options.1.values",
            "options.2.name",
        ] {
            assert!(e.contains_key(k), "{k}: {e:?}");
        }
    }

    #[test]
    fn names_the_problems_of_variants() {
        let mut e = FieldErrors::new();
        let off = |size| VariantInput {
            active: Some(false),
            ..variant(size, 100)
        };
        let list = [
            VariantInput {
                id: Some("gone".into()),
                sku: "a b".into(),
                weight: Some(-1),
                height: Some(-1),
                stock: Some(-1),
                compare_at_price: Some(Money(50)),
                ..off("S")
            },
            VariantInput {
                sku: "x".into(),
                ..off("S")
            },
            VariantInput {
                sku: "X".into(),
                ..off("L")
            },
        ];
        clean_variants(&list, &[set("Size", &["S", "M"])], &[], &mut e);
        for k in [
            "variants",
            "variants.0.id",
            "variants.0.sku",
            "variants.0.weight",
            "variants.0.height",
            "variants.0.stock",
            "variants.0.compareAtPrice",
            "variants.1.options",
            "variants.2.options",
            "variants.2.sku",
        ] {
            assert!(e.contains_key(k), "{k}: {e:?}");
        }
        let many = vec![VariantInput::default(); 61];
        for (n, part) in [(0, "at least one"), (61, "60"), (2, "Add an option")] {
            let mut e = FieldErrors::new();
            clean_variants(&many[..n], &[], &[], &mut e);
            assert!(e["variants"].contains(part), "{e:?}");
        }
    }

    #[test]
    fn cleans_the_page_texts() {
        let mut e = FieldErrors::new();
        let c = clean_content(
            &Content {
                highlights: vec![" Soft ".into(), String::new()],
                specifications: vec![pair("Material", "Cotton"), pair("", "x")],
                ..Content::default()
            },
            &mut e,
        );
        assert!(e.is_empty());
        assert_eq!((c.highlights.len(), c.specifications.len()), (1, 1));
        let long = Content {
            highlights: vec!["x".into(); 13],
            questions: vec![pair("q", "a"); 41],
            care: "x".repeat(3001),
            ..Content::default()
        };
        clean_content(&long, &mut e);
        for k in ["highlights", "questions", "care"] {
            assert!(e.contains_key(k), "{k}");
        }
    }
}
