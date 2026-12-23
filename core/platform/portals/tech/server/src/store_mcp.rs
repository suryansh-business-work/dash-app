//! MCP tools of the apps in the stores: the status table, the checklist of an app, its store settings, its listing,
//! the listing files of the repository, the countries and App Review. They do what the pages do, through the same
//! functions; what writes to a store needs `confirm: true`.

use crate::appstores::{self, StoreInput};
use crate::storework::{self, ListingInput, ReviewInput};
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Fresh {
    /// true: ask the stores again now instead of using what they said in the last 15 minutes.
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AppArgs {
    /// The app's id (from list_apps or store_status).
    app: String,
    /// true: ask the store again now.
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SettingsArgs {
    /// The app's id.
    app: String,
    /// The whole settings: countries (all or only), territories (the store's country codes: USA for the App Store, US for Google Play), distribution (public or custom), repo, path and ref of the listing files, and the App Review contact.
    settings: StoreInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ListingArgs {
    /// The app's id.
    app: String,
    /// The language, like en-US.
    locale: String,
    listing: ListingInput,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ReviewArgs {
    /// The app's id.
    app: String,
    /// The id of a production build of the app.
    build: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "store_status",
            "Every app in the App Store or Google Play in one table: the newest build, what the store says, the live version, when it was last sent, and what stops the next release",
            |c: ToolCall, a: Fresh| async move { appstores::status(&c.state.records, &c.org, a.refresh, &c.actor.email).await },
        )
        .for_members(),
        McpTool::read(
            "store_checklist",
            "One app as its store sees it: the pre-flight checklist (pass, warn, stop or unknown, each with the exact fix), its store settings, its listing per language and the App Review log",
            |c: ToolCall, a: AppArgs| async move {
                appstores::detail(&c.state.records, &c.org, &a.app, a.refresh, &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "save_store_settings",
            "Save where an app is sold, whether it is a custom app, where its listing files are and whom App Review contacts. Nothing is sent to the store by this",
            |c: ToolCall, a: SettingsArgs| async move {
                appstores::save_settings(&c.state.records, &c.org, &a.app, &a.settings, &c.actor.email).await
            },
        ),
        McpTool::write(
            "push_store_countries",
            "Sell an App Store app in the countries of its store settings. Google Play refuses: its countries are set in Play Console",
            |c: ToolCall, a: AppArgs| async move {
                appstores::push_availability(&c.state.records, &c.org, &a.app, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "save_store_listing",
            "Write one language of an app's store listing here (title, subtitle, short description, description, keywords, promotional text, what's new, screenshot addresses). push_store_listing sends it",
            |c: ToolCall, a: ListingArgs| async move {
                storework::save_listing(&c.state.records, &c.org, &a.app, &a.locale, &a.listing, &c.actor.email).await
            },
        ),
        McpTool::write(
            "push_store_listing",
            "Send every language of the listing written here to the app's store",
            |c: ToolCall, a: AppArgs| async move { storework::push_listing(&c.state.records, &c.org, &a.app, &c.actor.email).await },
        )
        .confirmed(),
        McpTool::write(
            "sync_store_files",
            "Send the listing texts and pictures kept in the repository of the store settings (fastlane's folders) to the app's store",
            |c: ToolCall, a: AppArgs| async move { storework::sync_assets(&c.state.records, &c.org, &a.app, &c.actor.email).await },
        )
        .confirmed(),
        McpTool::write(
            "send_to_app_review",
            "Send the version of a production build to App Review: the build is attached once Apple processed it, the contact is checked, and every step is logged. A build Apple is still processing waits; try again later",
            |c: ToolCall, a: ReviewArgs| async move {
                storework::submit_review(&c.state.records, &c.org, &a.app, &ReviewInput { build: a.build }, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}
