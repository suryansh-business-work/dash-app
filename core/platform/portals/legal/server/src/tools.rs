//! The Legal portal's MCP tools: everything its pages do, for a person's AI app. They are for owners and admins (the
//! engine's rule for a portal's own tools) and call the same functions as the routes, so the same rules hold.
//! Whatever emails people, locks a record or cannot be taken back needs `confirm: true`.

use crate::content_check;
use crate::copies::{self, ShareInput};
use crate::reports::{self, MailInput, ReportInput, ReviewInput, VerdictInput};
use crate::routes::{self, DecisionInput, StatusInput};
use crate::rules::{
    AcceptanceInput, AppealInput, ContractInput, DocumentInput, GrievanceInput, PolicyInput,
};
use crate::settings::{self, Settings};
use crate::signing::{self, AskInput};
use crate::work::{self, RequestChange, RequestInput, TemplateInput, UseInput};
use crate::{apikeys, types};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

/// Arguments of the tools, with the schema the model reads.
macro_rules! arguments {
    ($($(#[$about:meta])* $name:ident { $($(#[$meta:meta])* $field:ident: $type:ty),* $(,)? })*) => {$(
        $(#[$about])*
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        struct $name { $($(#[$meta])* $field: $type),* }
    )*};
}

arguments! {
    Nothing {}
    Id {
        /// The record's id.
        id: String,
    }
    /// A document, contract or policy.
    Which {
        /// documents, contracts or policies.
        module: String,
        /// The record's id.
        id: String,
    }
    Ask {
        /// documents, contracts or policies.
        module: String,
        id: String,
        #[serde(flatten)]
        ask: AskInput,
    }
    Share {
        /// documents or contracts.
        module: String,
        id: String,
        #[serde(flatten)]
        share: ShareInput,
    }
    Tell {
        id: String,
        /// What changed, in a few sentences people will read.
        #[serde(default)]
        summary: String,
    }
    Appeal {
        /// A value of the organization's list of appeal reasons, such as `incorrect`.
        #[serde(rename = "appealReason")]
        appeal_reason: String,
        #[serde(flatten)]
        appeal: AppealInput,
    }
    Report {
        /// A value of the organization's list of reasons, such as `spam`.
        #[serde(rename = "reportReason")]
        report_reason: String,
        #[serde(flatten)]
        report: ReportInput,
    }
    SaveTemplate {
        /// The template to change; left out to make a new one.
        #[serde(default)]
        id: Option<String>,
        #[serde(flatten)]
        template: TemplateInput,
    }
}

/// A record's id and what to do with it.
#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct With<T> {
    /// The record's id.
    id: String,
    #[serde(flatten)]
    what: T,
}

fn shown(r: ApiResult<RecordView>) -> ApiResult<Value> {
    r.map(|r| r.json())
}

/// A tool that makes a record from its arguments.
macro_rules! makes {
    ($name:literal, $input:ty, $run:path, $about:literal) => {
        McpTool::write($name, $about, |c: ToolCall, input: $input| async move {
            shown($run(&c.state.records, &c.org, &c.actor.email, &input).await)
        })
    };
}

/// A tool that changes the record `id` from its other arguments.
macro_rules! changes {
    ($name:literal, $input:ty, $run:path, $about:literal) => {
        McpTool::write($name, $about, |c: ToolCall, a: With<$input>| async move {
            shown($run(&c.state.records, &c.org, &c.actor.email, &a.id, &a.what).await)
        })
    };
}

pub fn tools() -> Vec<McpTool> {
    let mut all = records();
    all.extend(signatures());
    all.extend(people());
    all.extend(content());
    all
}

fn content() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "check_listing_text",
            "Checks the text of a listing before it is published for a phone number, an email address, a link, a way to pay outside the platform, or a word the organization does not allow (and, when the organization switched it on, lets the AI read it too). Answers what was found; a text with findings is kept in Content checks.",
            |c: ToolCall, a: content_check::CheckInput| async move { content_check::check(&c.state.records, &c.org, &c.actor.email, "assistant", &a).await },
        ),
        McpTool::read(
            "content_report",
            "A report of content with its history, the other reports about the same content and how often its owner had content taken down.",
            |c: ToolCall, a: Id| async move { reports::detail(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::write(
            "report_content",
            "Logs that somebody reported content. The person who reported it gets a receipt when their email is given.",
            |c: ToolCall, a: Report| async move {
                let mut input = a.report;
                input.reason = a.report_reason;
                let (r, by) = (&c.state.records, &c.actor.email);
                shown(reports::receive(r, &c.org, by, &input, "portal").await)
            },
        )
        .confirmed(),
        changes!("review_content_report", ReviewInput, reports::review, "Says that a report is being looked at (`looking`), puts it back in the queue, or adds an internal note."),
        McpTool::write(
            "decide_content_report",
            "Takes reported content down (`take-down`) or finds it fine (`keep`). It answers every report about the same content and tells the app the content is in.",
            |c: ToolCall, a: With<VerdictInput>| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                reports::decide(r, &c.org, by, &a.id, &a.what).await
            },
        )
        .confirmed(),
        changes!("write_about_content_report", MailInput, reports::write_to, "Emails the person who reported content, or its owner, about it.")
            .confirmed(),
        McpTool::read(
            "legal_api_keys",
            "The keys the organization's own apps call Legal with: names, what they open and when they were last used. New ones are made on the settings page.",
            |c: ToolCall, _: Nothing| async move { apikeys::working(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "revoke_legal_api_key",
            "Ends a key at once: the app that uses it stops working with Legal.",
            |c: ToolCall, a: Id| async move {
                apikeys::revoke(&c.state.records, &c.org, &a.id, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::read(
            "count_legal_types",
            "How many documents and policies there are of each type, and which ones.",
            |c: ToolCall, _: Nothing| async move { types::count(&c.state.records, &c.org).await },
        ),
    ]
}

fn records() -> Vec<McpTool> {
    vec![
        makes!("create_document", DocumentInput, routes::new_document, "Makes a legal document with its own number. The content may be plain text or simple HTML."),
        changes!("edit_document", DocumentInput, routes::change_document, "Changes an unsigned document nobody was asked to sign. Earlier wording is kept as a version."),
        McpTool::write(
            "copy_document",
            "Makes a new unsigned document with the wording of another.",
            |c: ToolCall, a: Id| async move {
                shown(routes::copy_document(&c.state.records, &c.org, &c.actor.email, &a.id).await)
            },
        ),
        makes!("create_contract", ContractInput, routes::new_contract, "Makes a contract with its own number, as a draft unless another status is given."),
        changes!("edit_contract", ContractInput, routes::change_contract, "Changes an unsigned contract nobody was asked to sign."),
        McpTool::write(
            "archive_contract",
            "Takes a contract out of force. It stays on record; open signature requests are cancelled.",
            |c: ToolCall, a: Id| async move {
                let by = &c.actor.email;
                shown(routes::close_contract(&c.state.records, &c.org, by, &a.id, None).await)
            },
        )
        .confirmed(),
        McpTool::write(
            "delete_legal_record",
            "Deletes a document, contract, policy or template (module: documents, contracts, policies or templates). People asked to sign it no longer can; acceptances of a policy are kept.",
            |c: ToolCall, a: Which| async move {
                let r = &c.state.records;
                let record = routes::deletable(r, &c.org, &a.module, &a.id).await?;
                routes::remove(r, &c.org, &c.actor.email, &a.module, &record, None).await?;
                Ok(json!({ "deleted": a.id }))
            },
        )
        .confirmed(),
        McpTool::read(
            "template_variables",
            "A template with the names its wording asks for. Read this before use_template.",
            |c: ToolCall, a: Id| async move {
                work::template_variables(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "save_template",
            "Makes a template, or changes the one with `id`. Write variables as {{Customer name}}.",
            |c: ToolCall, a: SaveTemplate| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                shown(work::save_template(r, &c.org, by, a.id.as_deref(), &a.template).await)
            },
        ),
        McpTool::write(
            "use_template",
            "Makes a document or contract from a template, with a value for each of its variables.",
            |c: ToolCall, a: With<UseInput>| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                work::use_template(r, &c.org, by, &a.id, &a.what).await
            },
        ),
        makes!("create_policy", PolicyInput, routes::new_policy, "Makes a policy or, with the category `consent`, a consent form."),
        McpTool::write(
            "edit_policy",
            "Changes a policy. Earlier wording is kept. `notify: true` with a `notifySummary` emails everyone who accepted it: ask the user first.",
            |c: ToolCall, a: With<PolicyInput>| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                routes::change_policy(r, &c.org, by, &a.id, &a.what, true).await
            },
        )
        .confirmed(),
        McpTool::write(
            "tell_policy_change",
            "Emails everyone who accepted a published policy that its wording changed, once per wording.",
            |c: ToolCall, a: Tell| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                routes::tell_change(r, &c.org, by, &a.id, &a.summary).await
            },
        )
        .confirmed(),
    ]
}

fn signatures() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "signing_status",
            "Who was asked to sign a document or contract, or to accept a policy, and what each person did.",
            |c: ToolCall, a: Which| async move {
                let mut s = signing::standing(&c.state.records, &c.org, &a.module, &a.id).await?;
                // Addresses and browsers are evidence for the portal's own pages.
                for request in s["requests"].as_array_mut().into_iter().flatten() {
                    if let Some(v) = request["values"].as_object_mut() {
                        v.remove("ip");
                        v.remove("userAgent");
                    }
                }
                Ok(s)
            },
        ),
        McpTool::write(
            "ask_signatures",
            "Emails people a link to sign a document or contract, or to accept a published policy (`everyone: true` asks every member). The wording locks until they signed or signing is stopped.",
            |c: ToolCall, a: Ask| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                signing::ask(r, &c.org, by, &a.module, &a.id, &a.ask).await
            },
        )
        .confirmed(),
        McpTool::write(
            "remind_signer",
            "Emails a person again about a signature request (`id` is the request's). An expired one opens again.",
            |c: ToolCall, a: Id| async move {
                shown(signing::remind(&c.state.records, &c.org, &c.actor.email, &a.id).await)
            },
        )
        .confirmed(),
        McpTool::write(
            "cancel_signature_request",
            "Takes one person off what they were asked to sign (`id` is the request's). When everyone else has signed, that completes it.",
            |c: ToolCall, a: Id| async move {
                shown(signing::cancel(&c.state.records, &c.org, &c.actor.email, &a.id).await)
            },
        )
        .confirmed(),
        McpTool::write(
            "stop_signing",
            "Stops the signing of a document or contract: open requests end and signatures so far are dropped, so it can be edited again.",
            |c: ToolCall, a: Which| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                shown(signing::stop(r, &c.org, by, &a.module, &a.id).await)
            },
        )
        .confirmed(),
        McpTool::write(
            "send_signed_copy",
            "Emails a link to a signed document or contract, with its PDF and signatures, to up to 10 addresses.",
            |c: ToolCall, a: Share| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                copies::share(r, &c.org, by, &a.module, &a.id, &a.share).await
            },
        )
        .confirmed(),
    ]
}

fn people() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "record_acceptance",
            "Records that someone accepted the current wording of published policies. Only for what a person really agreed to.",
            |c: ToolCall, input: AcceptanceInput| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                let saved = routes::record_acceptance(r, &c.org, by, &input).await?;
                Ok(routes::items(&saved))
            },
        )
        .confirmed(),
        makes!("log_grievance", GrievanceInput, routes::new_grievance, "Logs a grievance and emails the person its number and the grievance officer's details.")
            .confirmed(),
        changes!("set_grievance_status", StatusInput, routes::move_grievance, "Moves a grievance to received, in-review, resolved or rejected, and emails the person.")
            .confirmed(),
        McpTool::write(
            "log_appeal",
            "Logs an appeal and emails the person its number.",
            |c: ToolCall, a: Appeal| async move {
                let mut input = a.appeal;
                input.reason = Some(a.appeal_reason);
                shown(routes::new_appeal(&c.state.records, &c.org, &c.actor.email, &input).await)
            },
        )
        .confirmed(),
        changes!("decide_appeal", DecisionInput, routes::settle_appeal, "Accepts or denies a pending appeal, once, and emails the decision.")
            .confirmed(),
        McpTool::write(
            "log_legal_request",
            "Logs what someone needs from the legal team and emails them its number.",
            |c: ToolCall, input: RequestInput| async move {
                shown(work::own_request(&c.state.records, &c.org, &c.actor.email, input).await)
            },
        )
        .confirmed(),
        changes!("update_legal_request", RequestChange, work::change_request, "Changes the status, handler, answer or links of a request to legal; the person who asked is emailed.")
            .confirmed(),
        McpTool::read(
            "legal_settings",
            "How signing, reminders, alerts and the public pages are set.",
            |c: ToolCall, _: Nothing| async move { settings::show(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "save_legal_settings",
            "Replaces the settings: read them with legal_settings first and send all of them back.",
            |c: ToolCall, settings: Settings| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                settings::store(r, &c.org, by, settings, None).await
            },
        )
        .confirmed(),
    ]
}
