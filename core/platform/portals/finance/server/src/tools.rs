//! Finance for an AI assistant (MCP): the same steps a person takes in the portal, with the same checks. Only owners
//! and admins may call them, every change needs a reason, and what moves money or leaves the organization also needs
//! the user's yes (`confirm`). Full account numbers are never given or taken here.

use crate::access::{self, Access};
use crate::bills::{self, BillPaid};
use crate::books;
use crate::fx::{self, Rate};
use crate::gateway::{self, Keys, Question, Rules, ToSend};
use crate::history::{self, HistoryQuery};
use crate::invoices::{self, InvoiceInput, PaidInput};
use crate::ledger::{self, LedgerQuery};
use crate::metrics::{self, OwnMetric};
use crate::orders::{self, Days, OrderRefund};
use crate::payee_accounts;
use crate::payees::{self, AccountCheck, Cycle};
use crate::payments::{self, LogQuery, PlanQuery, RefundRequest, RefundStep};
use crate::reconcile::{self, Explain};
use crate::recurring::{self, Plan, RunNow};
use crate::releases::{self, ApproveAll, NewRelease};
use crate::rental_desk::{self, Thing};
use crate::rentals::{self, Again, Close, NewRental, PaidWith};
use crate::report::{self, MailReport};
use crate::routes::{self, ClaimReview, Decision, Paid, Release, Scenario, Settle, one, view};
use crate::rules::{LedgerInput, ReleaseReview, TransferInput, WithdrawalDecision, today};
use crate::salaries::{self, RunPaid, SalaryStep};
use crate::steps::{self, Outcome, Retry, Verified};
use crate::told::{self, RecordQuery};
use crate::{alerts, gateway_news, month, proof, slack};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::seal::Sealer;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// One record.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Id {
    /// The record's id.
    id: String,
}

/// One record and what to do with it.
#[derive(Deserialize, JsonSchema)]
struct With<T> {
    /// The record's id.
    id: String,
    #[serde(flatten)]
    what: T,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EditInvoice {
    id: String,
    /// The version you read; a newer one is never overwritten.
    version: i64,
    invoice: InvoiceInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct IssueInvoice {
    id: String,
    /// `YYYY-MM-DD`; empty for the draft's day, or today.
    #[serde(default)]
    issue_date: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SendInvoice {
    id: String,
    /// Another address than the customer's own.
    #[serde(default)]
    to: String,
    /// Your own words at the top of the email.
    #[serde(default)]
    message: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CancelInvoice {
    id: String,
    /// Why; it is kept on the invoice.
    because: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MatchInvoice {
    /// The invoice's id.
    id: String,
    /// The payment's id.
    payment: String,
    /// 0 for as much as fits.
    #[serde(default)]
    amount: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Search {
    /// A payment id, order id, invoice number, bank reference or email address, exactly as written.
    q: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SendMoney {
    /// The same id again sends nothing new.
    request_id: String,
    /// A verified account, from `payout_accounts`.
    account_id: String,
    recipient: String,
    #[serde(default)]
    recipient_email: String,
    /// Like "2500.50".
    amount: String,
    /// salary, refund, reimbursement, adjustment or other.
    category: String,
    /// What the money is for.
    purpose: String,
    /// imps or neft; empty for the account's own way.
    #[serde(default)]
    method: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct DecideWithdrawal {
    id: String,
    /// approve, partial or reject.
    decision: String,
    /// Like "2500.50", for a partial approval.
    #[serde(default)]
    approved_amount: String,
    /// Why, for less than was asked or a rejection; the payee reads it.
    #[serde(default)]
    because: String,
    /// Pay although nobody verified the account.
    #[serde(default)]
    acknowledge_unverified_account: bool,
}

/// The day it is for the user, `YYYY-MM-DD`; empty for today.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Day {
    #[serde(default)]
    today: String,
}

impl Day {
    fn or_today(&self) -> String {
        if crate::rules::is_day(&self.today) {
            self.today.clone()
        } else {
            today()
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeleteExpense {
    id: String,
    /// The version you read; a newer one is never deleted.
    version: i64,
}

pub fn all(keys: &Keys) -> Vec<McpTool> {
    let mut out = reads();
    out.extend(desk_reads());
    out.extend(desk_writes());
    out.extend(book_tools());
    out.extend(spend_tools());
    out.extend(invoice_tools());
    out.extend(money_tools(&keys.sealer));
    out.extend(gateway_tools(keys));
    out
}

fn reads() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "invoice_detail",
            "One invoice: lines, tax, what was paid and is still due, its payments, emails and links.",
            |c: ToolCall, a: Id| async move { invoices::detail(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::read(
            "payments_for_invoice",
            "Payments with money left that could pay an invoice, the same customer's first.",
            |c: ToolCall, a: Id| async move {
                invoices::candidates(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::read(
            "payment_detail",
            "One payment and its story: invoices it pays, refunds, cases and emails.",
            |c: ToolCall, a: Id| async move { payments::detail(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::read(
            "payment_totals",
            "What came in, went back, waits and failed, for the payments you choose by day, status or method.",
            |c: ToolCall, q: LogQuery| async move {
                payments::summary(&c.state.records, &c.org, &q).await
            },
        ),
        McpTool::read(
            "find_payment",
            "Finds money by a payment id, order id, invoice number, bank reference or email, and tells its story.",
            |c: ToolCall, a: Search| async move {
                payments::trace(&c.state.records, &c.org, &a.q).await
            },
        ),
        McpTool::read(
            "finance_history",
            "Who changed what on Finance records, with the values before and after, newest first.",
            |c: ToolCall, q: HistoryQuery| async move {
                history::list(&c.state.records, &c.org, &q).await
            },
        ),
        McpTool::read(
            "invoice_settings",
            "The organization's document settings: numbering, tax rates (their ids go on invoice lines), terms, reminders.",
            |c: ToolCall, _: Nothing| async move {
                crate::api::settings_answer(&c.state.records, &c.org).await
            },
        ),
        McpTool::read(
            "list_slack_channels",
            "The channels of the Slack workspace, to point an alert rule at one: `id` goes in the rule's destination. Needs Slack connected in Integrations.",
            |c: ToolCall, _: Nothing| async move {
                slack::channels(&c.state.records, &c.org, &c.actor.email).await
            },
        ),
        McpTool::read(
            "payroll_run_detail",
            "One payroll run with each salary: the amount, whether it is held, paid or failed, and the bank reference.",
            |c: ToolCall, a: Id| async move {
                salaries::page(&c.state.records, &c.org, &a.id, true).await
            },
        ),
        McpTool::read(
            "payments_due",
            "Approved releases and withdrawals nobody paid yet, by the day they are to be paid.",
            |c: ToolCall, d: Day| async move {
                routes::due_of(&c.state.records, &c.org, &d.or_today()).await
            },
        ),
        McpTool::read(
            "expense_claim_totals",
            "How many employee claims wait, are to be paid, were paid this month and were turned down, with amounts.",
            |c: ToolCall, d: Day| async move {
                routes::claims_summary(&c.state.records, &c.org, &d.or_today()).await
            },
        ),
        McpTool::read(
            "ledger_expenses",
            "One page of the expense ledger by words, category, method, status, who paid, days or a missing bill, with totals.",
            |c: ToolCall, q: LedgerQuery| async move {
                ledger::page(&c.state.records, &c.org, &q).await
            },
        ),
        McpTool::read(
            "expense_dashboard",
            "Where the chosen expenses went: by category, project, person and status, and this month against the last.",
            |c: ToolCall, q: LedgerQuery| async move {
                routes::ledger_figures(&c.state.records, &c.org, &q).await
            },
        ),
        McpTool::read(
            "payout_accounts",
            "The verified accounts money can be sent to. Account numbers show their last four digits only.",
            |c: ToolCall, _: Nothing| async move { routes::accounts_of(&c.state.records, &c.org).await },
        ),
    ]
}

/// A tool that reads: `$run` with what was asked, and the day or id it needs.
macro_rules! look {
    ($name:literal, $about:literal, $run:path) => {
        McpTool::read($name, $about, |c: ToolCall, _: Nothing| async move {
            $run(&c.state.records, &c.org).await
        })
    };
    ($name:literal, $about:literal, $run:path, id) => {
        McpTool::read($name, $about, |c: ToolCall, a: Id| async move {
            $run(&c.state.records, &c.org, &a.id).await
        })
    };
    ($name:literal, $about:literal, $run:path, day) => {
        McpTool::read($name, $about, |c: ToolCall, d: Day| async move {
            $run(&c.state.records, &c.org, &d.or_today()).await
        })
    };
}

fn desk_reads() -> Vec<McpTool> {
    vec![
        look!(
            "order_refunds",
            "What the shop owes customers: cancelled orders and returns not refunded yet, the longest waiting first, with what is stuck.",
            orders::queue,
            day
        ),
        McpTool::read(
            "cancellations",
            "What cancellations cost between two days: money back, kept and waiting, by month and reason.",
            |c: ToolCall, d: Days| async move {
                orders::cancellations(&c.state.records, &c.org, &d).await
            },
        ),
        McpTool::read(
            "cancellation_plan",
            "What cancelling a payment (or a part of it) gives back by the organization's rule. Changes nothing.",
            |c: ToolCall, a: With<PlanQuery>| async move {
                payments::cancellation_plan(&c.state.records, &c.org, &a.id, &a.what).await
            },
        ),
        look!(
            "refund_detail",
            "One refund: how it was worked out, its payment, the other refunds of that payment, its order, and since when it is stuck.",
            payments::refund_detail,
            id
        ),
        McpTool::read(
            "reconcile_payments",
            "Where Finance's books differ from what the shop, the client portal and the payment gateway reported, payments that wait too long, and money that came in twice. The last 12 months when you give no days.",
            |c: ToolCall, d: Days| async move { reconcile::list(&c.state.records, &c.org, &d).await },
        ),
        McpTool::read(
            "ready_for_gateway",
            "What could be sent through the payment gateway now, with the ids for send_to_gateway, and why some cannot be.",
            |c: ToolCall, _: Nothing| async move {
                gateway::waiting(&c.state.records, &c.org, &c.actor.email).await
            },
        ),
        look!(
            "settlements",
            "What the payment gateway sent to the bank: payments in it, fees, tax, refunds and the total.",
            gateway_news::settlements
        ),
        look!(
            "failed_payment_evidence",
            "What the books say about the money of a failed-payment case, and what that suggests.",
            steps::evidence,
            id
        ),
        McpTool::read(
            "read_payment_proof",
            "Has the AI read the picture or PDF a customer sent with a failed-payment case, and says whether its amount, date and reference fit the case. Advice only: nothing is changed.",
            |c: ToolCall, a: Id| async move {
                proof::read(&c.state.records, &c.org, &c.actor.email, &a.id).await
            },
        ),
        McpTool::read(
            "ledger_records",
            "Customers and deals of the CRM and projects of the Client portal an expense can be linked to, each with what was spent on it so far.",
            |c: ToolCall, q: RecordQuery| async move {
                told::offered(&c.state.records, &c.org, &q).await
            },
        ),
        look!(
            "rental_desk",
            "The rental desk: each thing for rent with how many there are, are out, booked ahead and free, what is out on the day, and what is late.",
            rental_desk::desk,
            day
        ),
        look!(
            "rental_detail",
            "One rental: the item, its payment, the deposit's refunds, emails and everything that happened, and the day it closes by itself.",
            rentals::detail,
            id
        ),
        look!(
            "release_request",
            "One request to pay several payees: terms, totals, and each release with its parts (`id` is the request's or a release's).",
            releases::page,
            id
        ),
        look!(
            "payees",
            "Everyone money goes out to: what they asked for, what is to be paid, what they got, their payout cycle and their account.",
            payees::list,
            day
        ),
        look!(
            "bank_account_checks",
            "Bank accounts nobody checked yet and the checks made. Account numbers show their last four characters only.",
            payees::checks
        ),
        look!(
            "month_comparison",
            "This month so far against the same days of the last month: money in, refunds, spend, what is left, payouts.",
            month::compare,
            day
        ),
        look!(
            "finance_metrics",
            "What the dashboard's figures mean and how they are worked out, and the organization's own figures by month.",
            metrics::list
        ),
        McpTool::read(
            "finance_access",
            "The people with Finance and who of them may only read.",
            |c: ToolCall, _: Nothing| async move {
                access::list(&c.state.records, &c.org, &c.actor.email).await
            },
        ),
    ]
}

/// A tool for one of the portal's decisions: its route's core, with the record's id and the decision as arguments.
macro_rules! decision {
    ($name:literal, $input:ty, $run:path, $about:literal) => {
        McpTool::write($name, $about, |c: ToolCall, a: With<$input>| async move {
            $run(&c.state.records, &c.org, &c.actor.email, &a.id, &a.what).await
        })
        .confirmed()
    };
}

/// A change of something that is no single record: its route's core with the same arguments.
macro_rules! change {
    ($name:literal, $input:ty, $run:path, $about:literal) => {
        McpTool::write($name, $about, |c: ToolCall, i: $input| async move {
            $run(&c.state.records, &c.org, &c.actor.email, &i).await
        })
    };
}

/// The company's books: money owed both ways, budgets, bills and invoices that come again.
fn book_tools() -> Vec<McpTool> {
    vec![
        look!(
            "receivables",
            "What customers still owe on issued invoices, by how late it is, by customer and by invoice.",
            books::receivables,
            day
        ),
        look!(
            "bills_to_pay",
            "Suppliers' bills: ledger expenses with a day to pay by, the earliest first, and those paid lately.",
            bills::list,
            day
        ),
        look!(
            "recurring_invoices",
            "Invoices that come again: what they say, how often, the next day and why one could not be made.",
            recurring::list
        ),
        look!(
            "payee_accounts",
            "Bank accounts payees sent themselves, the ones to check first. Numbers are masked.",
            payee_accounts::list
        ),
        look!("exchange_rates", "What other currencies are worth in the organization's own, from which day.", fx::list),
        change!("save_exchange_rate", Rate, fx::save, "Writes down what one unit of a currency is worth in the organization's own from a day on; without a rate it deletes the one of that day.").confirmed(),
        McpTool::read(
            "company_money",
            "What the company billed, received and spent between two days, by month and by cost, and what is left.",
            |c: ToolCall, d: Days| async move { books::company(&c.state.records, &c.org, &d).await },
        ),
        McpTool::read(
            "budget_report",
            "Budget against spend of each cost centre in a month.",
            |c: ToolCall, m: books::Month| async move {
                books::budget_report(&c.state.records, &c.org, &m).await
            },
        ),
        decision!(
            "mark_bill_paid",
            BillPaid,
            bills::paid,
            "Writes down that a supplier's bill was paid at the bank (paidOn), or takes that back (undo). It pays nothing."
        ),
        change!(
            "create_recurring_invoice",
            Plan,
            recurring::create,
            "Makes a draft invoice again every week, month, quarter or year. {month} in a line becomes the month. Drafts are issued by a person."
        ),
        decision!(
            "change_recurring_invoice",
            Plan,
            recurring::edit,
            "Changes an invoice that comes again. Give every field: one left out goes back to empty. Drafts already made stay."
        ),
        decision!(
            "set_recurring_invoice",
            recurring::State,
            recurring::set_state,
            "Pauses an invoice that comes again, goes on with it or ends it (status: paused, active or ended)."
        ),
        decision!(
            "run_recurring_invoice",
            RunNow,
            recurring::run_now,
            "Makes the next draft of an invoice that comes again now (next: the day recurring_invoices names)."
        ),
    ]
}

fn desk_writes() -> Vec<McpTool> {
    vec![
        decision!("refund_order", OrderRefund, orders::start, "Asks for the refund of one line of order_refunds (`id` is the line's key)."),
        decision!("settle_payment", Outcome, steps::settle, "Ends the wait of a pending payment after you looked at the bank or gateway (outcome: received or failed)."),
        decision!("verify_failed_payment", Verified, steps::verify, "Writes down on an open failed-payment case whether its money arrived (verification: captured, not-captured or reversed-by-bank)."),
        change!("explain_difference", Explain, reconcile::explain, "Writes down why a difference of reconcile_payments is right, so it is not asked again."),
        change!("request_releases", NewRelease, releases::create, "Asks to pay several payees in one request, each with an amount and its parts."),
        decision!("approve_releases", ApproveAll, releases::approve_all, "Approves in full every release of a request that waits. Your own are left out."),
        change!("set_payout_cycle", Cycle, payees::set_cycle, "Says when one payee is paid: at once, weekly on a day, at month end, or by the cycle of their kind.").confirmed(),
        decision!("check_bank_account", AccountCheck, payees::check_account, "Writes down the check of a withdrawal's bank account: the name the bank holds and whether it is the payee's."),
        change!("save_finance_metric", OwnMetric, metrics::save, "Adds a figure of the organization's own to the dashboard, or changes it and its value for a month."),
        decision!("email_profit_report", MailReport, report::mail, "Emails what a saved profit scenario comes to, to someone of the organization."),
        McpTool::write(
            "test_alert",
            "Sends a test of one alert rule to where it goes.",
            |c: ToolCall, a: Id| async move {
                alerts::test(&c.state.records, &c.org, &c.actor.email, &a.id).await
            },
        )
        .confirmed(),
        change!("set_finance_access", Access, access::set, "Lets a member only read Finance, or change things again.").confirmed(),
    ]
}

fn spend_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "add_expense",
            "Adds a company expense to the ledger. Category and payment method are keys from Expense settings.",
            |c: ToolCall, i: LedgerInput| async move {
                routes::do_ledger_create(&c.state.records, &c.org, &c.actor.email, &i).await
            },
        ),
        McpTool::write(
            "delete_expense",
            "Deletes an expense from the ledger.",
            |c: ToolCall, a: DeleteExpense| async move {
                let by = &c.actor.email;
                ledger::delete(&c.state.records, &c.org, by, true, &a.id, a.version).await
            },
        )
        .confirmed(),
        McpTool::write(
            "save_profit_scenario",
            "Works out the profit of up to 20 offerings and keeps it as a scenario with a name.",
            |c: ToolCall, s: Scenario| async move {
                routes::do_profit_save(&c.state.records, &c.org, &c.actor.email, None, &s).await
            },
        ),
    ]
}

fn invoice_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "draft_invoice",
            "Makes a draft invoice from lines. The server works out tax and totals; a draft has no number yet.",
            |c: ToolCall, i: InvoiceInput| async move {
                invoices::create(&c.state.records, &c.org, &c.actor.email, &i).await
            },
        ),
        McpTool::write(
            "edit_invoice",
            "Replaces what a draft invoice says. An issued invoice cannot change.",
            |c: ToolCall, a: EditInvoice| async move {
                let by = &c.actor.email;
                invoices::edit(&c.state.records, &c.org, by, &a.id, a.version, &a.invoice).await
            },
        ),
        McpTool::write(
            "copy_invoice",
            "Makes a new draft with the customer and lines of an invoice.",
            |c: ToolCall, a: Id| async move {
                invoices::duplicate(&c.state.records, &c.org, &c.actor.email, &a.id).await
            },
        ),
        McpTool::write(
            "issue_invoice",
            "Gives a draft its number. After this it cannot change, only be cancelled.",
            |c: ToolCall, a: IssueInvoice| async move {
                let by = &c.actor.email;
                invoices::issue(&c.state.records, &c.org, by, &a.id, &a.issue_date).await
            },
        )
        .confirmed(),
        McpTool::write(
            "send_invoice",
            "Emails an issued invoice to the customer, with a link to see and download it.",
            |c: ToolCall, a: SendInvoice| async move {
                let by = &c.actor.email;
                invoices::send(&c.state.records, &c.org, by, &a.id, &a.to, &a.message).await
            },
        )
        .confirmed(),
        McpTool::write(
            "remind_invoice",
            "Emails the customer a reminder of an unpaid invoice.",
            |c: ToolCall, a: Id| async move {
                invoices::remind(&c.state.records, &c.org, &c.actor.email, &a.id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "cancel_invoice",
            "Cancels an issued invoice nobody paid. It keeps its number.",
            |c: ToolCall, a: CancelInvoice| async move {
                let by = &c.actor.email;
                invoices::cancel(&c.state.records, &c.org, by, &a.id, &a.because).await
            },
        )
        .confirmed(),
        McpTool::write(
            "record_invoice_payment",
            "Records money a customer paid on an invoice.",
            |c: ToolCall, a: With<PaidInput>| async move {
                let by = &c.actor.email;
                let (invoice, payment) =
                    invoices::record_payment(&c.state.records, &c.org, by, &a.id, &a.what).await?;
                Ok(json!({ "invoice": invoice, "payment": payment }))
            },
        )
        .confirmed(),
        McpTool::write(
            "match_payment",
            "Matches a payment already received to an invoice.",
            |c: ToolCall, a: MatchInvoice| async move {
                let by = &c.actor.email;
                let r = &c.state.records;
                invoices::match_payment(r, &c.org, by, &a.id, &a.payment, a.amount).await
            },
        ),
        McpTool::write(
            "unmatch_payment",
            "Takes a payment off an invoice; the money stays on the payment.",
            |c: ToolCall, a: MatchInvoice| async move {
                let by = &c.actor.email;
                invoices::unmatch(&c.state.records, &c.org, by, &a.id, &a.payment).await
            },
        ),
    ]
}

async fn refund(
    records: &portal_engine::records::Records,
    org: &str,
    by: &str,
    id: &str,
    r: &RefundRequest,
) -> ApiResult<Value> {
    let (payment, refund) = payments::refund(records, org, by, id, r).await?;
    Ok(json!({ "payment": payment, "refund": refund }))
}

async fn refund_step(
    records: &portal_engine::records::Records,
    org: &str,
    by: &str,
    id: &str,
    s: &RefundStep,
) -> ApiResult<Value> {
    Ok(view(&payments::refund_step(records, org, by, id, s).await?))
}

/// A tool that needs the keys accounts travel under: `$run` gets them with the call and what was asked.
macro_rules! keyed {
    ($tool:ident, $keys:ident, $name:literal, $about:literal, $input:ty, $run:expr) => {{
        let keys = $keys.clone();
        McpTool::$tool($name, $about, move |c: ToolCall, i: $input| {
            let keys = keys.clone();
            async move { $run(c, keys, i).await }
        })
    }};
}

fn gateway_tools(keys: &Keys) -> Vec<McpTool> {
    vec![
        keyed!(
            read,
            keys,
            "gateway_settings",
            "What goes through the payment gateway (refunds, payouts: off, ask or auto), the limits, what was sent today and lately, and what stands in the way.",
            Nothing,
            |c: ToolCall, keys: Keys, _| async move {
                gateway::page(&c.state.records, &c.org, keys.transit.is_some(), true).await
            }
        ),
        keyed!(
            write,
            keys,
            "set_gateway_settings",
            "Switches refunds and payouts through the payment gateway to off, ask or auto and sets the limits of one payout and of a day. Give every setting: one left out goes back to its first value.",
            Rules,
            |c: ToolCall, keys: Keys, r: Rules| async move {
                gateway::set(&c.state.records, &keys, &c.org, &c.actor.email, &r).await
            }
        )
        .confirmed(),
        keyed!(
            write,
            keys,
            "send_to_gateway",
            "Sends the money of refunds, payouts (releases), withdrawals, transfers or salaries through the payment gateway. Amount and payee come from each record. This moves real money.",
            ToSend,
            |c: ToolCall, keys: Keys, s: ToSend| async move {
                gateway::send_all(&c.state.records, &keys, &c.org, &c.actor.email, &s).await
            }
        )
        .confirmed(),
        keyed!(
            write,
            keys,
            "check_account_with_bank",
            "Asks the bank, through the gateway, whose account a withdrawal goes to (`id` is the withdrawal's). The gateway takes a small fee; the answer comes to bank_account_checks.",
            Id,
            |c: ToolCall, keys: Keys, a: Id| async move {
                let by = &c.actor.email;
                gateway::check_account(&c.state.records, &keys, &c.org, by, &a.id).await
            }
        )
        .confirmed(),
        keyed!(
            write,
            keys,
            "retry_payment_steps",
            "Tries the failed or waiting steps of a payment again (`id` is the payment's): sends its receipt, asks the gateway what it is now, sends its failed refunds through the gateway. Give the `retry` words of payment_detail's steps, or none for all. A refund moves real money.",
            With<Retry>,
            |c: ToolCall, keys: Keys, a: With<Retry>| async move {
                steps::retry(&c.state.records, &keys, &c.org, &c.actor.email, &a.id, &a.what).await
            }
        )
        .confirmed(),
        change!("ask_gateway", Question, gateway::ask, "Asks the payment gateway what a payment (or the payment of a failed-payment case) is now. The answer moves it on and shows in payment_detail."),
    ]
}

fn money_tools(sealer: &Sealer) -> Vec<McpTool> {
    let (sealer, vault) = (sealer.clone(), sealer.clone());
    vec![
        McpTool::write(
            "check_payee_account",
            "Writes down the check of an account a payee sent: the name the bank holds and whether it is theirs. Only a verified one can be paid to.",
            move |c: ToolCall, a: With<AccountCheck>| {
                let vault = vault.clone();
                async move {
                    let by = &c.actor.email;
                    payee_accounts::check(&c.state.records, &vault, &c.org, by, &a.id, &a.what).await
                }
            },
        )
        .confirmed(),
        decision!("refund_payment", RefundRequest, refund, "Asks for a refund on a payment (`id` is the payment's)."),
        decision!("update_refund", RefundStep, refund_step, "Says what happened to a refund: processing, refunded, failed or dropped."),
        McpTool::write(
            "send_receipt",
            "Emails the customer a receipt of a payment.",
            |c: ToolCall, a: Id| async move {
                let p = one(&c.state.records, &c.org, "payments", &a.id).await?;
                let by = &c.actor.email;
                let sent = payments::send_receipt(&c.state.records, &c.org, by, &p).await?;
                Ok(json!({ "sent": sent }))
            },
        )
        .confirmed(),
        decision!("review_failed_payment", Decision, routes::do_failed_review, "Approves or rejects a customer's failed-payment case (decision: approved or rejected)."),
        decision!("review_expense_claim", ClaimReview, routes::do_expense_review, "Approves or rejects an employee's expense claim (decision: approved or rejected). approvedAmount clears less than was claimed; the note then says why."),
        decision!("pay_expense_claim", Paid, routes::do_expense_paid, "Marks an approved expense claim paid (paidOn, reference)."),
        decision!("review_payout", ReleaseReview, routes::do_release_review, "Approves or rejects a payment release (status: approved or rejected; approvalType: full or partial)."),
        decision!("settle_payout", Settle, routes::do_release_paid, "Marks an approved payment release paid (with its bank reference) or failed (outcome: failed), or a failed one to pay again (outcome: retry). With outcome wallet an approved or failed one goes to the payee's wallet, from where they withdraw it."),
        McpTool::write(
            "decide_withdrawal",
            "Approves, partly approves or rejects a withdrawal request.",
            |c: ToolCall, a: DecideWithdrawal| async move {
                let d = WithdrawalDecision {
                    decision: a.decision,
                    approved_amount: a.approved_amount,
                    reason: a.because,
                    acknowledge_unverified_account: a.acknowledge_unverified_account,
                };
                let by = &c.actor.email;
                routes::do_withdrawal_decide(&c.state.records, &c.org, by, &a.id, &d).await
            },
        )
        .confirmed(),
        decision!("settle_withdrawal", Settle, routes::do_withdrawal_settle, "Records what the bank did with an approved withdrawal (outcome: processing, paid or failed; processing on a failed one sends it again)."),
        McpTool::write(
            "send_money",
            "Queues a transfer to a verified account.",
            move |c: ToolCall, m: SendMoney| {
                let sealer = sealer.clone();
                async move {
                    let input = TransferInput {
                        request_id: m.request_id,
                        account_id: m.account_id,
                        recipient: m.recipient,
                        recipient_email: m.recipient_email,
                        amount: m.amount,
                        category: m.category,
                        reason: m.purpose,
                        method: m.method,
                        ..TransferInput::default()
                    };
                    if input.account_id.trim().is_empty() {
                        return Err(routes::one_error(
                            "accountId",
                            "Choose a verified account. A new account is typed in by a person in the portal.",
                        ));
                    }
                    let by = &c.actor.email;
                    routes::do_transfer_create(&c.state.records, &sealer, &c.org, by, &input).await
                }
            },
        )
        .confirmed(),
        decision!("settle_transfer", Settle, routes::do_transfer_settle, "Records what the bank did with a transfer (outcome: processing, paid, failed or reversed; processing on a failed one sends it again)."),
        decision!("release_payroll", Release, routes::do_payroll_release, "Releases a payroll run HR approved (payOn: the pay day)."),
        decision!("update_salaries", SalaryStep, salaries::step, "Says what happened to salaries of a released payroll run (`id` is the run's, `ids` the salaries')."),
        decision!("mark_payroll_paid", RunPaid, salaries::run_paid, "Marks a whole released run paid, when HR sent no single salaries."),
        decision!("return_payroll", Release, routes::do_payroll_return, "Sends a payroll run back to HR with what to fix (note)."),
        change!("book_rental", NewRental, rentals::add, "Writes down an item rented out: who has it, the days, the rent and the deposit. A thing of the rental desk is refused when not enough pieces are free."),
        change!("save_rental_item", Thing, rental_desk::save_thing, "Adds a thing for rent to the rental desk, or changes it: its name, how many there are, the rent a day and the deposit. Give every field: one left out goes back to empty."),
        decision!("close_rental", Close, rentals::close, "Closes a rental (outcome: returned, damaged or released), works out the deposit, starts giving it back and tells the renter and the owner."),
        decision!("refund_rental_again", Again, rentals::refund_again, "Asks again for the deposit back of a closed rental whose refund was dropped."),
        decision!("refund_failed_payment", Settle, routes::do_failed_refund, "Pays back the money of an approved failed-payment case (reference: the bank's, note: what was done)."),
        McpTool::write(
            "send_rental_terms",
            "Emails a rental's terms to the person who rents (`id` is the rental's).",
            |c: ToolCall, a: Id| async move {
                rentals::send_terms(&c.state.records, &c.org, &c.actor.email, &a.id).await
            },
        )
        .confirmed(),
        decision!("set_rental_payment", PaidWith, rentals::set_payment, "Says which payment a rental was paid with, so its deposit can go back the same way."),
    ]
}
