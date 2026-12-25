//! MCP tools of the Client portal: what its pages do, through the same functions, so the same rules hold. Every
//! member opens and answers tickets; owners and admins report and make payments; the DashApp team (and the operator)
//! runs projects and bills. Lists are read with the engine's generic tools.

use crate::store::{Viewer, field_error};
use crate::{Client, razorpay, screens, work};
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Id {
    /// The record's id.
    id: String,
}

/// A record and what to write to it; `what` becomes the body the page sends.
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct With<T> {
    /// The record's id.
    id: String,
    #[serde(flatten)]
    what: T,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct NewTicket {
    subject: String,
    /// What is needed.
    body: String,
    /// general, billing, project, technical or feature-request.
    category: Option<String>,
    /// low, normal, high or urgent.
    priority: Option<String>,
    /// A project's id.
    project: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Message {
    body: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Status {
    status: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
struct NewProject {
    name: String,
    /// planning, in-progress, on-hold, completed or cancelled.
    status: Option<String>,
    summary: Option<String>,
    /// YYYY-MM-DD.
    start_date: Option<String>,
    due_date: Option<String>,
    manager: Option<String>,
    budget: Option<f64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
struct ProjectChange {
    status: Option<String>,
    /// 0 to 100.
    progress: Option<f64>,
    summary: Option<String>,
    due_date: Option<String>,
    manager: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
struct Milestone {
    title: String,
    /// YYYY-MM-DD.
    due_date: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Update {
    title: String,
    body: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
struct NewInvoice {
    /// What the invoice is for.
    title: String,
    amount: f64,
    /// Made up when left out.
    number: Option<String>,
    due_date: Option<String>,
    project: Option<String>,
    pay_url: Option<String>,
    notes: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
struct ReportedPayment {
    /// The bank's or UPI transaction reference.
    reference: String,
    /// The invoice's amount when left out.
    amount: Option<f64>,
    /// YYYY-MM-DD; today when left out.
    paid_on: Option<String>,
    /// upi, bank-transfer, card, cheque or other.
    method: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct PaymentDecision {
    /// confirm or reject.
    decision: String,
    note: Option<String>,
}

/// Who calls, as the pages see people: the DashApp team is staff, owners and admins are managers.
fn viewer(call: &ToolCall) -> Viewer {
    match &call.person {
        Some(p) => Viewer {
            email: p.user.email.clone(),
            name: p.user.name.clone(),
            staff: p.user.admin,
            manager: p.manages(),
        },
        None => Viewer {
            // `mcp@client` is no address, and records keep who asked as one.
            email: "mcp@dashapp.cloud".into(),
            name: "DashApp operator".into(),
            staff: true,
            manager: true,
        },
    }
}

/// The body a page would send: the fields that were given.
fn body(what: &impl Serialize) -> ApiResult<Value> {
    let mut v = serde_json::to_value(what).map_err(|e| field_error("body", e.to_string()))?;
    if let Some(m) = v.as_object_mut() {
        m.retain(|_, x| !x.is_null());
    }
    Ok(v)
}

/// A tool whose work needs the portal (`$c`), the call, who calls (`$v`) and what was asked (`$a`).
macro_rules! tool {
    ($kind:ident, $ext:ident, $name:literal, $about:literal, $args:ty, |$c:ident, $call:ident, $v:ident, $a:ident| $run:expr) => {{
        let ext = $ext.clone();
        McpTool::$kind($name, $about, move |$call: ToolCall, $a: $args| {
            let $c = ext.clone();
            async move {
                let $v = viewer(&$call);
                $run
            }
        })
    }};
}

pub fn tools(ext: &Arc<Client>) -> Vec<McpTool> {
    let mut out = support(ext);
    out.extend(projects(ext));
    out.extend(billing(ext));
    out.push(
        McpTool::read(
            "sales_and_marketing_results",
            "The organization's sales and marketing figures of the last 90 days against common benchmarks, and won deals by month.",
            |call: ToolCall, _: NoArgs| async move {
                let i = screens::load_insights(&call.state.records, &call.org).await?;
                let metrics = |list: &[crate::analytics::Metric]| -> Vec<Value> {
                    list.iter()
                        .map(|m| {
                            json!({ "label": m.label, "value": m.value, "display": m.display,
                                "benchmark": m.benchmark, "rating": m.rating.word() })
                        })
                        .collect()
                };
                Ok(json!({ "windowDays": crate::analytics::WINDOW_DAYS, "sales": metrics(&i.sales),
                    "marketing": metrics(&i.marketing),
                    "wonByMonth": i.won_by_month.iter().map(|(m, v)| json!({ "month": m, "won": v })).collect::<Vec<_>>() }))
            },
        )
        .for_members(),
    );
    out
}

fn support(ext: &Arc<Client>) -> Vec<McpTool> {
    vec![
        McpTool::read(
            "ticket_conversation",
            "The messages of one support ticket, and whether it can still be answered.",
            |call: ToolCall, a: Id| async move {
                let v = viewer(&call);
                work::thread_of(&call.state, &call.org, &v, &a.id).await
            },
        )
        .for_members(),
        tool!(write, ext, "open_ticket", "Opens a support ticket with its first message.", NewTicket, |c, call, v, a| {
            work::do_open_ticket(&call.state, &c, &call.org, &v, &body(&a)?).await
        })
        .for_members(),
        tool!(write, ext, "reply_to_ticket", "Writes a message on a support ticket. The team's reply waits for the client; a client's goes back to the team.", With<Message>, |c, call, v, a| {
            work::do_post_message(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        })
        .for_members(),
        tool!(write, ext, "set_ticket_status", "Moves a ticket to open, awaiting-client (team only), resolved or closed.", With<Status>, |c, call, v, a| {
            work::do_ticket_status(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        })
        .for_members(),
    ]
}

fn projects(ext: &Arc<Client>) -> Vec<McpTool> {
    vec![
        tool!(write, ext, "create_client_project", "Creates a project the client follows. DashApp team only.", NewProject, |c, call, v, a| {
            work::do_create_project(&call.state, &c, &call.org, &v, &body(&a)?).await
        }),
        tool!(write, ext, "update_client_project", "Changes a project's status, progress, summary, due day or manager. DashApp team only.", With<ProjectChange>, |c, call, v, a| {
            work::do_update_project(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        }),
        tool!(write, ext, "add_milestone", "Adds a milestone to a project (`id` is the project's); progress follows the done ones. DashApp team only.", With<Milestone>, |c, call, v, a| {
            work::do_add_milestone(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        }),
        tool!(write, ext, "set_milestone_status", "Moves a milestone to pending, in-progress or done. DashApp team only.", With<Status>, |c, call, v, a| {
            work::do_milestone_status(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        }),
        tool!(write, ext, "post_project_update", "Writes an update on a project (`id` is the project's) that the client reads. DashApp team only.", With<Update>, |c, call, v, a| {
            work::do_post_update(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        })
        .confirmed(),
    ]
}

fn billing(ext: &Arc<Client>) -> Vec<McpTool> {
    vec![
        tool!(write, ext, "create_client_invoice", "Issues an invoice to the client organization. DashApp team only.", NewInvoice, |c, call, v, a| {
            work::do_create_invoice(&call.state, &c, &call.org, &v, &body(&a)?).await
        })
        .confirmed(),
        tool!(write, ext, "cancel_client_invoice", "Cancels an invoice that is not paid. DashApp team only.", Id, |c, call, v, a| {
            work::do_cancel_invoice(&call.state, &c, &call.org, &v, &a.id).await
        })
        .confirmed(),
        tool!(write, ext, "report_payment", "Tells the DashApp team that an invoice (`id`) was paid, with the transaction reference. Owners and admins only.", With<ReportedPayment>, |c, call, v, a| {
            work::do_submit_payment(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        })
        .confirmed()
        .for_members(),
        tool!(write, ext, "decide_reported_payment", "Confirms or rejects a payment the client reported (`id` is the payment's). DashApp team only.", With<PaymentDecision>, |c, call, v, a| {
            work::do_decide_payment(&call.state, &c, &call.org, &v, &a.id, &body(&a.what)?).await
        })
        .confirmed(),
        tool!(write, ext, "invoice_payment_link", "The Razorpay link to pay what is due on an invoice online, when online payment is set up. Owners and admins only.", Id, |c, call, v, a| {
            razorpay::do_pay(&call.state, &c, &call.org, &v, &a.id).await
        })
        .for_members(),
    ]
}
