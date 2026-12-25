//! MCP tools for what reaches the people (see `mcp.rs`): emails, letters, papers to sign, their accounts, and the
//! reports. A letter can name someone's pay, so a tool writes one without showing its text; a code is never shown.

use super::NoArgs;
use crate::access::{self, AskInput, ask, mail_sign_in, take_back};
use crate::legal_asks::{self, AssignInput, assign};
use crate::letters::{self, TemplateInput, draft, drop_template, issue, missing, save_template};
use crate::mails::{MessageInput, PayslipsInput, email_payslips, sent, write};
use crate::reports;
use crate::store::{conflict, employee, s};
use crate::verify::{check_code, send_code};
use mongodb::bson::doc;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PersonArgs {
    employee_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SentArgs {
    /// Only what is about this person.
    #[serde(default)]
    employee_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct MessageArgs {
    employee_ids: Vec<String>,
    subject: String,
    /// Plain text; an empty line starts a paragraph. {{name}} and {{organization}} are filled in.
    message: String,
    /// true: to the personal address instead of the work one.
    #[serde(default)]
    personal: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PayslipArgs {
    /// A released payroll run.
    run_id: String,
    /// true: also to those who were sent theirs before.
    #[serde(default)]
    again: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct EmailArgs {
    employee_id: String,
    /// work or personal.
    which: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CodeArgs {
    employee_id: String,
    /// work or personal.
    which: String,
    /// The six digits that the person read back.
    code: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AccessArgs {
    employee_id: String,
    /// invite, access, suspend, restore or remove.
    action: String,
    /// member or admin, for invite and access.
    #[serde(default)]
    role: String,
    /// Ids of portals, for invite and access (get_employee_access lists them).
    #[serde(default)]
    portals: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AssignArgs {
    employee_ids: Vec<String>,
    /// Ids from list_papers_to_sign.
    paper_ids: Vec<String>,
    #[serde(default)]
    message: String,
    /// Documents and contracts only: they get them to read, nobody signs.
    #[serde(default)]
    read_only: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RequestArgs {
    /// The id of what they were asked, from list_papers_to_sign with employee_id.
    request_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TemplateArgs {
    /// The template to change; omit it to add one.
    #[serde(default)]
    template_id: Option<String>,
    name: String,
    /// One of the kinds of documents.
    kind: String,
    title: String,
    /// `# ` starts a heading and `- ` a list item; variables look like {{name}}.
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DropArgs {
    template_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct LetterArgs {
    employee_id: String,
    template_id: String,
    /// The employee sees it on the Employee portal.
    #[serde(default)]
    share: bool,
    /// It goes out by email as well.
    #[serde(default)]
    email: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ReportArgs {
    /// From list_reports.
    report: String,
    /// The first and the last day (YYYY-MM-DD); omit them for no limit.
    #[serde(default)]
    from: String,
    #[serde(default)]
    to: String,
    #[serde(default)]
    department: String,
}

pub fn tools() -> Vec<McpTool> {
    let mut all = mails_and_accounts();
    all.extend(papers());
    all
}

fn mails_and_accounts() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_sent_emails",
            "The emails HR sent to its people (payslips, letters, messages, sign-in help, codes) and what became of each.",
            |call: ToolCall, a: SentArgs| async move {
                let id = a.employee_id.as_deref();
                let mut out = sent(&call.state.records, &call.org, id).await?;
                for m in out["items"].as_array_mut().into_iter().flatten() {
                    m["text"] = Value::Null;
                }
                Ok(out)
            },
        ),
        McpTool::write(
            "email_employees",
            "Sends an email that HR writes to one person or several.",
            |call: ToolCall, a: MessageArgs| async move {
                let input = MessageInput {
                    employees: a.employee_ids,
                    subject: a.subject,
                    message: a.message,
                    personal: a.personal,
                };
                let out = write(&call.state.records, &call.org, &call.actor, &input).await?;
                Ok(json!(out))
            },
        )
        .confirmed(),
        McpTool::write(
            "email_payslips",
            "Emails the payslips of a released payroll run, each to its person as a PDF. Answers how many went out and who was left out.",
            |call: ToolCall, a: PayslipArgs| async move {
                let input = PayslipsInput {
                    lines: None,
                    again: a.again,
                };
                let st = &call.state.records;
                let out = email_payslips(st, &call.org, &call.actor, &a.run_id, &input).await?;
                Ok(json!(out))
            },
        )
        .confirmed(),
        McpTool::write(
            "send_email_code",
            "Sends a six-digit code to someone's work or personal address, to confirm that it is theirs.",
            |call: ToolCall, a: EmailArgs| async move {
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                send_code(st, &call.org, &call.actor, &emp, &a.which).await?;
                Ok(json!({ "sent": true }))
            },
        ),
        McpTool::write(
            "confirm_email_code",
            "Confirms someone's address with the code that they read back.",
            |call: ToolCall, a: CodeArgs| async move {
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                let at = (&emp, a.which.as_str());
                check_code(st, &call.org, &call.actor, at, &a.code).await?;
                Ok(json!({ "verified": true }))
            },
        ),
        McpTool::read(
            "get_employee_access",
            "The account someone has, the portals it opens, and what Admin was asked to change.",
            |call: ToolCall, a: PersonArgs| async move {
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                access::state(st, &call.org, &emp).await
            },
        ),
        McpTool::write(
            "request_employee_access",
            "Asks Admin to create, change, block, allow or remove someone's account. The reason goes into the request.",
            |call: ToolCall, a: AccessArgs| async move {
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                let email = s(&emp.values, "email");
                let what = "change your own access";
                crate::routes::not_own(&call.state, &call.org, &call.actor, email, what).await?;
                let input = AskInput {
                    action: a.action,
                    role: a.role,
                    portals: a.portals,
                    note: call.reason.clone().unwrap_or_default(),
                };
                ask(st, &call.org, &call.actor, (&emp, None), &input).await?;
                Ok(json!({ "asked": true }))
            },
        )
        .confirmed(),
        McpTool::write(
            "withdraw_access_request",
            "Takes back what was asked about someone's account, unless it is done: also what Admin approved for a later day.",
            |call: ToolCall, a: PersonArgs| async move {
                let of = (a.employee_id.as_str(), doc! {});
                if !take_back(&call.state.records, &call.org, &call.actor, of).await? {
                    return Err(conflict("There is no open request"));
                }
                Ok(json!({ "withdrawn": true }))
            },
        ),
        McpTool::write(
            "send_sign_in_help",
            "Emails someone how to sign in, with the page where they choose a new password. Nobody else sees a password.",
            |call: ToolCall, a: PersonArgs| async move {
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                mail_sign_in(st, &call.org, &call.actor, &emp).await
            },
        ),
    ]
}

fn papers() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_papers_to_sign",
            "The documents, contracts and policies of the Legal portal that employees can be asked to sign, and with employee_id what that person was asked.",
            |call: ToolCall, a: SentArgs| async move {
                let st = &call.state.records;
                let of = match &a.employee_id {
                    Some(id) => Some(employee(st, &call.org, id).await?),
                    None => None,
                };
                let email = of.as_ref().map(|e| s(&e.values, "email"));
                legal_asks::read_all(st, &call.org, email).await
            },
        ),
        McpTool::write(
            "request_signatures",
            "Asks Legal to have employees sign papers, or with read_only only to give them to read. Someone who was asked and has not answered is not asked again.",
            |call: ToolCall, a: AssignArgs| async move {
                let input = AssignInput {
                    employees: a.employee_ids,
                    papers: a.paper_ids,
                    message: a.message,
                    read_only: a.read_only,
                };
                assign(&call.state.records, &call.org, &call.actor, &input).await
            },
        )
        .confirmed(),
        McpTool::write(
            "withdraw_signature_request",
            "Takes back a request to sign that HR made and the person has not answered, or a paper they got only to read. Their link stops working.",
            |call: ToolCall, a: RequestArgs| async move {
                let st = &call.state.records;
                legal_asks::take_back(st, &call.org, &call.actor, &a.request_id).await?;
                Ok(json!({ "withdrawn": true }))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_letter_templates",
            "The organization's letter templates and the variables they can use.",
            |call: ToolCall, _a: NoArgs| async move {
                letters::read_all(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "save_letter_template",
            "Adds or changes a letter template.",
            |call: ToolCall, a: TemplateArgs| async move {
                let input = TemplateInput {
                    version: None,
                    name: a.name,
                    kind: a.kind,
                    title: a.title,
                    text: a.text,
                };
                let id = a.template_id.as_deref();
                let t = save_template(&call.state.records, &call.org, id, &input).await?;
                Ok(json!(t))
            },
        ),
        McpTool::write(
            "delete_letter_template",
            "Removes a letter template. Letters made from it stay.",
            |call: ToolCall, a: DropArgs| async move {
                drop_template(&call.state.records, &call.org, &a.template_id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "issue_letter",
            "Writes a letter from a template as a PDF on someone's documents, and by email when asked. Refused while the record lacks a detail that the letter needs.",
            |call: ToolCall, a: LetterArgs| async move {
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                let mut letter = draft(st, &call.org, &a.template_id, &emp).await?;
                let open = missing(&letter);
                if !open.is_empty() {
                    return Err(conflict(format!(
                        "The record has nothing for: {}",
                        open.join(", ")
                    )));
                }
                letter.share = a.share;
                letter.email = a.email;
                issue(st, &call.org, &call.actor, &letter).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_reports",
            "The reports of the HR desk.",
            |_call: ToolCall, _a: NoArgs| async move { Ok(reports::all()) },
        ),
        McpTool::read(
            "get_report",
            "One report: its columns, the first 50 rows and how many there are. Pay is on none of them.",
            |call: ToolCall, a: ReportArgs| async move {
                let q = reports::Asked {
                    from: a.from,
                    to: a.to,
                    department: a.department,
                    format: String::new(),
                };
                let out = reports::run(&call.state, &call.org, &call.actor, &a.report, &q).await?;
                Ok(out.preview())
            },
        ),
    ]
}
