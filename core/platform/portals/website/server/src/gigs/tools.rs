//! MCP tools of the gigs. They do what the pages do, for the same people.

use super::{people, posts, reveal, setup};
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Map, Value, json};

macro_rules! args {
    ($name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

args!(NoArgs {});
args!(GigArgs {
    /// The gig's record id.
    gig: String,
});
args!(SaveGigArgs {
    /// The gig to change; a new one is made when left out.
    #[serde(default)]
    gig: Option<String>,
    /// The fields to set: title, description, category (an id of get_gig_setup), roles, workStart, workEnd, city, area,
    /// place, budget, budgetPer (gig, day or hour), openings. No contacts: the board is public.
    values: Map<String, Value>,
});
args!(GigStatusArgs {
    /// The gig's record id.
    gig: String,
    /// open, closed or rejected.
    status: String,
    /// Why a partner's gig was not accepted; the partner reads it.
    #[serde(default)]
    note: String,
});
args!(SetupArgs {
    /// The public board and the freelancer sign-up answer.
    #[serde(default)]
    open: Option<bool>,
    /// off, review or publish.
    #[serde(default)]
    partner_posts: Option<String>,
    /// managers or members.
    #[serde(default)]
    reveal_by: Option<String>,
    #[serde(default)]
    alert_email: Option<String>,
    #[serde(default)]
    intro: Option<String>,
    #[serde(default)]
    consent: Option<String>,
    /// The whole list, in its order: send back what get_gig_setup answered with your changes.
    #[serde(default)]
    categories: Option<Vec<setup::Category>>,
});
args!(BlockArgs {
    /// The freelancer's id, from find_freelancers.
    freelancer: String,
    blocked: bool,
});

fn manages(call: &ToolCall) -> bool {
    call.person.as_ref().is_none_or(|p| p.manages())
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_gigs",
            "Every gig with its standing and how many freelancers are interested, and the numbers of the gig dashboard.",
            |call: ToolCall, _: NoArgs| async move {
                posts::list(&call.state.records, &call.org).await
            },
        )
        .for_members(),
        McpTool::write(
            "save_gig",
            "Makes a gig, or changes the fields you name of one. An open gig is on the public board at once.",
            |call: ToolCall, a: SaveGigArgs| async move {
                let (id, by) = (a.gig.as_deref(), &call.actor.email);
                posts::save(&call.state.records, &call.org, id, &a.values, None, by).await
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "set_gig_status",
            "Closes a gig, opens it again, or decides on a partner's post (open or rejected with a note).",
            |call: ToolCall, a: GigStatusArgs| async move {
                let (records, by) = (&call.state.records, &call.actor.email);
                posts::set_status(records, &call.org, &a.gig, &a.status, &a.note, by).await
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "delete_gig",
            "Deletes a gig and the interest people showed in it.",
            |call: ToolCall, a: GigArgs| async move {
                posts::delete(&call.state.records, &call.org, &a.gig, &call.actor.email).await?;
                Ok(json!({ "ok": true }))
            },
        )
        .confirmed()
        .for_members(),
        McpTool::read(
            "list_gig_interests",
            "Who is interested in a gig: name, skills, city and message. Contacts need show_gig_contact.",
            |call: ToolCall, a: GigArgs| async move {
                let records = &call.state.records;
                posts::live(records, &call.org, &a.gig).await?;
                let items = people::interested(records, &call.org, &a.gig).await?;
                Ok(json!({ "items": items }))
            },
        )
        .for_members(),
        McpTool::read(
            "find_freelancers",
            "The freelancer directory: search by name, skill or words of the profile, by category, city and who is free now. Contacts need show_gig_contact.",
            |call: ToolCall, a: people::Wanted| async move {
                people::directory(&call.state.records, &call.org, &a).await
            },
        )
        .for_members(),
        McpTool::write(
            "show_gig_contact",
            "Shows the phone number and email of a freelancer, or of the partner who posted a gig. Your reason is written down with your name.",
            |call: ToolCall, a: reveal::Whose| async move {
                let reason = call.reason.clone().unwrap_or_default();
                let (records, by) = (&call.state.records, &call.actor.email);
                reveal::by_staff(records, &call.org, by, manages(&call), &a, &reason).await
            },
        )
        .confirmed()
        .for_members(),
        McpTool::read(
            "list_contact_views",
            "Who looked at which freelancer's or partner's contact, when and why.",
            |call: ToolCall, _: NoArgs| async move {
                reveal::log(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "block_freelancer",
            "Takes a freelancer out of the directory and off every gig, or lets them back in.",
            |call: ToolCall, a: BlockArgs| async move {
                people::block(&call.state.records, &call.org, &a.freelancer, a.blocked).await?;
                Ok(json!({ "ok": true }))
            },
        )
        .confirmed(),
        McpTool::read(
            "get_gig_setup",
            "How gigs work here: the categories and their roles, whether the board is open, whether partners may post and who may look at contacts.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(setup::load(&call.state.records, &call.org).await?.json())
            },
        )
        .for_members(),
        McpTool::write(
            "save_gig_setup",
            "Changes the gig settings you name. The rest stays.",
            |call: ToolCall, a: SetupArgs| async move {
                let given = json!({
                    "open": a.open, "partnerPosts": a.partner_posts, "revealBy": a.reveal_by, "alertEmail": a.alert_email,
                    "intro": a.intro, "consent": a.consent, "categories": a.categories,
                });
                let mut set = given.as_object().cloned().unwrap_or_default();
                set.retain(|_, v| !v.is_null());
                let saved = setup::save(&call.state.records, &call.org, &set, None).await?;
                Ok(saved.json())
            },
        )
        .confirmed(),
    ]
}
