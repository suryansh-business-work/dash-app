//! Tools for what stands on the shop's first page and deals page.

use crate::ai::{self, PageAsk};
use crate::menus;
use crate::sections::{self, Input};
use crate::store;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;

/// The tools every member of the shop's staff may use.
pub const STAFF: [&str; 4] = [
    "get_page_sections",
    "list_shop_links",
    "get_shop_menus",
    "write_shop_page",
];

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Name {
    Home,
    Deals,
}

impl Name {
    fn id(&self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Deals => "deals",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Which {
    page: Name,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Save {
    page: Name,
    content: Input,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_page_sections",
            "The sections of the shop's first page (home) or deals page from the top: slider, banners, products, sale with a countdown, categories, brands, points, text and free delivery. `hidden` says for each why shoppers do not see it now: off, later or over. `names` are the products, categories, brands and collections they name by id. Without sections the shop shows its own usual page.",
            |c: ToolCall, a: Which| async move {
                sections::view(&c.state.records, &c.org, a.page.id()).await
            },
        ),
        McpTool::read(
            "list_shop_links",
            "Where a button or menu of the shop can lead: its pages, categories, collections, brands and texts.",
            |c: ToolCall, _: Nothing| async move {
                store::sections::places(&c.state.records, &c.org).await
            },
        ),
        McpTool::write(
            "write_shop_page",
            "The AI writes a page of the shop, such as Delivery or About us, from its title and your notes. The page is kept turned off: read it, fill in what stands in square brackets, then turn it on in the module `pages`.",
            |c: ToolCall, a: PageAsk| async move {
                ai::write_page(&c.state.records, &c.org, &a, &c.actor).await
            },
        ),
        McpTool::read(
            "get_shop_menus",
            "The shop's own links: `header` under its name and `footer`, the columns at the foot of every page. Categories with \"Show in menu\" and pages with \"Show in footer\" stand there besides them.",
            |c: ToolCall, _: Nothing| async move { menus::view(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "save_shop_menus",
            "Puts these links in the place of all own links of the shop. Read them first and send their version back; list_shop_links says where a link can lead.",
            |c: ToolCall, a: menus::Input| async move {
                menus::save(&c.state.records, &c.org, &a, &c.actor).await
            },
        )
        .confirmed(),
        McpTool::write(
            "save_page_sections",
            "Puts these sections in the place of all sections of a page. Read the page first, change what is needed, keep the others with their ids, and send its version back. Shoppers see it at once.",
            |c: ToolCall, a: Save| async move {
                sections::save(&c.state.records, &c.org, a.page.id(), &a.content, &c.actor).await
            },
        )
        .confirmed(),
    ]
}
