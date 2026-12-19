//! What the AI is asked: to write product texts, and to list the postal codes of a place ([`postcodes`]). It only
//! suggests: nothing is saved until a person does.

use crate::guard::free_slug;
use crate::notices::shop_name;
use crate::postcodes;
use crate::products::{Content, Detail, MISSING, MODULE};
use crate::settings::Settings;
use crate::tx;
use crate::util::{Values, bad_field, clean, s};
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SYSTEM: &str = "ecomm.product_writer";
const ASK: &str = "ecomm.product_writer_request";
const PAGE: &str = "ecomm.page_writer";
const PAGE_ASK: &str = "ecomm.page_writer_request";

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(
            SYSTEM,
            "Product writer",
            "You write product pages for an online shop. Use only the facts you are given: never invent materials, sizes, certificates, prices or promises. Plain, friendly, short sentences, no markdown.\nAnswer with strict JSON: shortDescription (at most 200 characters), description (two to four short paragraphs), highlights (3 to 6 short points), specifications (name and value, only known facts), questions (name is the question, value the answer, at most 4), howToUse, care, seoTitle (at most 60 characters), seoDescription (at most 155 characters). Leave a text empty when the facts do not cover it.",
        )
        .describe("How the AI writes the texts of a product's page."),
        PromptDef::user(
            ASK,
            "Product writer: request",
            "Product: {{name}}\nBrand: {{brand}}\nCategory: {{category}}\nOptions: {{options}}\nTags: {{tags}}\nTexts now:\n{{texts}}\nWhat the shop says about it and what is wanted:\n{{notes}}",
        )
        .describe("Carries what is known about the product and what the person asked for.")
        .require(&["name"]),
        PromptDef::system(
            PAGE,
            "Shop page writer",
            "You write pages of an online shop, such as About us, Delivery or Returns. Use only the facts you are given: never invent addresses, days, prices, laws or promises. Where a fact is missing that shoppers need, write it in square brackets for the shop to fill in. Plain, friendly, short sentences.\nAnswer with strict JSON: content (a line starting with # is a heading, with - a list item, an empty line between paragraphs; no other markdown, and not the title again) and seoDescription (at most 155 characters).",
        )
        .describe("How the AI writes a page of the shop."),
        PromptDef::user(
            PAGE_ASK,
            "Shop page writer: request",
            "Shop: {{shop}}\nTitle of the page: {{title}}\nReturns are taken for (days, 0 means no returns): {{returnDays}}\nWhat should be on it:\n{{notes}}",
        )
        .describe("Carries the title of the page and what the person wants on it.")
        .require(&["title"]),
        PromptDef::system(
            postcodes::SYSTEM,
            "Postal codes of a place",
            "You list postal codes for a shop that says where it delivers. Use only codes you are sure of, in the country that is named or meant; leave out what you would have to guess.\nAnswer with strict JSON: places, a list of at most 200 items with code, area (the part of the city it covers), city and region (the state).",
        )
        .describe("How the AI fills in postal codes the shop delivers to."),
        PromptDef::user(
            postcodes::ASK,
            "Postal codes of a place: request",
            "List the postal codes of: {{place}}",
        )
        .describe("Carries the place the person named.")
        .require(&["place"]),
    ]
}

/// What the AI suggests for a product's page.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Texts {
    pub short_description: String,
    pub description: String,
    pub seo_title: String,
    pub seo_description: String,
    #[serde(flatten)]
    pub content: Content,
}

fn cut(t: &str, max: usize) -> String {
    t.trim().chars().take(max).collect()
}

/// Suggests texts for a product from what the shop knows about it and `notes`.
pub async fn describe(
    records: &Records,
    org: &str,
    id: &str,
    notes: &str,
    by: &str,
) -> ApiResult<Texts> {
    let notes = clean(notes, 2000, "notes")?;
    let p = tx::read(records, org, MODULE, id, MISSING).await?;
    let d: Detail = p.detail()?;
    let mut record = [p.view.clone()];
    records
        .with_refs(org, records.module(MODULE)?, &mut record)
        .await?;
    let title = |k: &str| {
        record[0]
            .refs
            .get(k)
            .and_then(|r| r["title"].as_str())
            .unwrap_or("not given")
            .to_owned()
    };
    let options: Vec<String> = d
        .options
        .iter()
        .map(|o| format!("{}: {}", o.name, o.values.join(", ")))
        .collect();
    let tags: Vec<&str> = p.values()["tags"]
        .as_array()
        .map(|t| t.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let texts = [
        s(p.values(), "shortDescription").to_owned(),
        s(p.values(), "description").to_owned(),
        serde_json::to_string(&d.content).unwrap_or_default(),
    ]
    .join("\n");
    let ask = AiAsk::new(ASK)
        .system(SYSTEM)
        .var("name", s(p.values(), "name"))
        .var("brand", title("brand").as_str())
        .var("category", title("category").as_str())
        .var("options", options.join("; ").as_str())
        .var("tags", tags.join(", ").as_str())
        .var("texts", texts.as_str())
        .var("notes", notes.as_str())
        .by(by);
    let t: Texts = records.ai().ask_json(org, ask).await?;
    if t.description.trim().is_empty() {
        return Err(ApiError::new(
            axum::http::StatusCode::BAD_GATEWAY,
            "The AI did not answer with usable texts. Try again, or say more about the product.",
        ));
    }
    let mut content = t.content;
    content.highlights.truncate(12);
    content.specifications.truncate(40);
    content.questions.truncate(40);
    Ok(Texts {
        short_description: cut(&t.short_description, 500),
        description: cut(&t.description, 9000),
        seo_title: cut(&t.seo_title, 120),
        seo_description: cut(&t.seo_description, 400),
        content,
    })
}

/// A page of the shop for the AI to write.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct PageAsk {
    /// Like "Delivery" or "About us".
    pub title: String,
    /// What should be on it, up to 2000 characters. The more facts, the fewer gaps.
    pub notes: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
struct PageText {
    content: String,
    seo_description: String,
}

/// Writes a shop page and keeps it turned off, for somebody to read and correct first.
pub async fn write_page(
    records: &Records,
    org: &str,
    i: &PageAsk,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let title = clean(&i.title, 120, "title")?;
    if title.is_empty() {
        return Err(bad_field("title", "Fill this in."));
    }
    let notes = clean(&i.notes, 2000, "notes")?;
    let settings = Settings::of(records, org).await?;
    let shop = shop_name(records, org, &settings).await?;
    let days = if settings.returns_on {
        settings.return_days
    } else {
        0
    };
    let ask = AiAsk::new(PAGE_ASK)
        .system(PAGE)
        .var("shop", shop.as_str())
        .var("title", title.as_str())
        .var("returnDays", days.to_string().as_str())
        .var("notes", notes.as_str())
        .by(&actor.email);
    let t: PageText = records.ai().ask_json(org, ask).await?;
    let content = cut(&t.content, 40_000);
    if content.is_empty() {
        return Err(ApiError::new(
            axum::http::StatusCode::BAD_GATEWAY,
            "The AI did not answer with a usable page. Try again, or say more about it.",
        ));
    }
    let mut page = Values::new();
    for (key, value) in [
        ("title", json!(title)),
        ("content", json!(content)),
        ("seoDescription", json!(cut(&t.seo_description, 400))),
        ("active", json!(false)),
    ] {
        page.insert(key.into(), value);
    }
    free_slug(records, org, "pages", "", &mut page, "title").await?;
    records.create(org, "pages", &page, None, actor).await
}
