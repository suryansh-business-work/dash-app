//! The Finance portal (finance.dashapp.cloud). The definition (`../portal.json`) holds the records; this crate adds
//! the routes that do the money work on them: the ledger's compensation and refunds, refunds against payments,
//! payment-release and withdrawal decisions, send money, payroll release, closing rentals, the startup dashboard,
//! the expense dashboard and the profit calculator, and the alerts its alert rules raise. Invoices (`invoices.rs`) go
//! from draft to paid, with the PDF, the customer's link and reminders; every change is kept (`history.rs`).

mod access;
mod accounts;
mod alerts;
mod api;
mod bank;
mod billing;
mod bills;
mod books;
mod claims;
mod dashboard;
mod documents;
mod fx;
mod gateway;
mod gateway_news;
mod gst;
mod history;
mod intake;
mod invoices;
mod ledger;
mod locks;
mod metrics;
mod money;
mod money_api;
mod month;
mod notices;
mod orders;
mod pay_pages;
mod payee_accounts;
mod payees;
mod payments;
mod pdf;
mod proof;
mod reconcile;
mod recurring;
mod releases;
mod rental_desk;
mod rentals;
mod report;
mod routes;
mod rules;
mod salaries;
mod slack;
mod startup;
mod steps;
mod tax;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_billing;
#[cfg(test)]
mod tests_books;
#[cfg(test)]
mod tests_desk;
#[cfg(test)]
mod tests_gateway;
#[cfg(test)]
mod tests_money;
#[cfg(test)]
mod tests_payees;
#[cfg(test)]
mod tests_rental_desk;
#[cfg(test)]
mod tests_rentals;
#[cfg(test)]
mod tests_seller_payouts;
#[cfg(test)]
mod tests_slack;
#[cfg(test)]
mod tests_told;
#[cfg(test)]
mod tests_wallets;
mod time_invoices;
mod told;
mod tools;
mod wallets;

use gateway::Keys;
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, Via, WriteKind};
use portal_engine::links::PublicPage;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::{self, Schedule};
use portal_engine::seal::Sealer;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// The Finance extension; `sealer` (`FINANCE_SEAL_KEY`) seals the account numbers money goes to (`bank.rs`), and
/// `transit` (`PAYOUT_TRANSIT_KEY`) those that travel to Integrations for a payout (`gateway.rs`).
pub struct Finance {
    pub sealer: Sealer,
    pub transit: Option<Sealer>,
    /// Opens the account numbers payees send from the Client portal (`payee_accounts.rs`).
    pub payee: Option<Sealer>,
}

impl Finance {
    pub fn keys(&self) -> Keys {
        Keys {
            sealer: self.sealer.clone(),
            transit: self.transit.clone(),
        }
    }
}

impl Extension for Finance {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let moved = bank::migrate(records, &self.sealer)
                .await
                .map_err(|e| e.message)?;
            if moved > 0 {
                tracing::info!(moved, "sealed stored bank account numbers");
            }
            history::ensure_indexes(records)
                .await
                .map_err(|e| e.message)?;
            orders::ensure_indexes(records)
                .await
                .map_err(|e| e.message)?;
            gateway::ensure_indexes(records)
                .await
                .map_err(|e| e.message)?;
            told::ensure_indexes(records).await.map_err(|e| e.message)?;
            slack::LINE
                .ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            let old = invoices::migrate(records).await.map_err(|e| e.message)?;
            if old > 0 {
                tracing::info!(old, "gave older invoices their lines and balances");
            }
            let own = metrics::migrate(records).await.map_err(|e| e.message)?;
            if own > 0 {
                tracing::info!(own, "moved figures entered by hand to their own list");
            }
            Ok(())
        })
    }

    /// Finance's own record events: each is kept in the change history, and some raise an alert (`alerts::EVENTS`).
    /// Also the money customers pay in other portals (`intake.rs`), what the payment gateway says (`gateway.rs`) and
    /// HR's salary lines (`salaries.rs`), time of the Tracker to invoice (`time_invoices.rs`), and what payees ask for
    /// from their wallets in the Client portal (`wallets.rs`), and the records of other portals an expense is linked to
    /// or the Startup dashboard counts (`told.rs`).
    /// What payees and payers send from the Client portal (`payee_accounts.rs`, `claims.rs`) is bound here once that portal
    /// sends it: see "From payees and payers" in the README.
    fn bindings(&self) -> Vec<String> {
        history::bindings()
            .chain(
                intake::EVENTS
                    .iter()
                    .chain(&gateway::EVENTS)
                    .map(|e| (*e).to_owned()),
            )
            .chain(
                [
                    salaries::EVENTS,
                    time_invoices::EVENT,
                    wallets::REQUESTS,
                    wallets::SNAPSHOT,
                    portal_engine::asks::HEARD,
                ]
                .map(str::to_owned),
            )
            .chain(told::bindings())
            .collect()
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            if matches!(draft.via, Via::Api | Via::Workflow) {
                access::may_write(records, &draft.org, &draft.actor).await?;
            }
            match draft.module.as_str() {
                "invoices" => invoices::before_write(records, draft).await?,
                "payments" => payments::before_write(records, draft).await?,
                "alert-rules" if draft.kind != WriteKind::Delete => {
                    alerts::check_rule(&draft.values)?
                }
                "expense-options" if draft.kind == WriteKind::Delete => {
                    let (kind, key) = (draft.was("kind"), draft.was("key"));
                    let used = ledger::used(records, &draft.org, kind, key).await?;
                    if used > 0 {
                        return Err(routes::refuse(format!(
                            "Used by {used} expense{}. Switch it off instead of deleting it.",
                            if used == 1 { "" } else { "s" }
                        )));
                    }
                }
                _ => {}
            }
            if matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
                let before = draft.current.as_ref().map(|c| &c.values);
                draft.values = rules::stamped(&draft.module, draft.values.clone(), before);
            }
            Ok(())
        })
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let keys = self.keys();
        let asking = Schedule::every(
            "finance.gateway",
            Duration::from_secs(60),
            |records| async move { gateway::sweep(&records).await.map_err(|e| e.message) },
        );
        let paying = Schedule::every(
            "finance.payouts",
            Duration::from_secs(900),
            move |records| {
                let keys = keys.clone();
                async move {
                    let sent = gateway::round(&records, &keys).await;
                    // Trouble with the one does not hold up the other.
                    gateway::reverify(&records).await.map_err(|e| e.message)?;
                    sent.map_err(|e| e.message)
                }
            },
        );
        let invoices = Schedule::every(
            "finance.invoices",
            Duration::from_secs(3600),
            |records| async move {
                for org in schedule::orgs(&records).await? {
                    // One organization's trouble does not hold up the others.
                    if let Err(e) = invoices::sweep(&records, &org).await {
                        tracing::warn!(org, error = %e.message, "invoice round failed");
                    }
                    if let Err(e) = recurring::sweep(&records, &org, &rules::today()).await {
                        tracing::warn!(org, error = %e.message, "recurring invoice round failed");
                    }
                    if let Err(e) = pay_pages::sweep(&records, &org).await {
                        tracing::warn!(org, error = %e.message, "invoice page round failed");
                    }
                    if let Err(e) = alerts::stuck_refunds(&records, &org).await {
                        tracing::warn!(org, error = %e.message, "refund round failed");
                    }
                    if let Err(e) = rentals::sweep(&records, &org).await {
                        tracing::warn!(org, error = %e.message, "rental round failed");
                    }
                    if let Err(e) = orders::stuck(&records, &org).await {
                        tracing::warn!(org, error = %e.message, "order refund round failed");
                    }
                }
                Ok(())
            },
        );
        vec![asking, paying, invoices]
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        api::pages()
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        proof::prompts()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::all(&self.keys())
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            match ev.kind.as_str() {
                wallets::REQUESTS => {
                    return wallets::take(records, &self.sealer, ev)
                        .await
                        .map_err(|e| e.message);
                }
                wallets::SNAPSHOT => {
                    return wallets::retell(records, &self.sealer, ev)
                        .await
                        .map_err(|e| e.message);
                }
                payee_accounts::ADDED => {
                    let key = self.payee.as_ref();
                    return payee_accounts::take(records, &self.sealer, key, ev)
                        .await
                        .map_err(|e| e.message);
                }
                payee_accounts::CYCLE => {
                    return payee_accounts::take_cycle(records, &self.sealer, ev)
                        .await
                        .map_err(|e| e.message);
                }
                claims::EVENT => return claims::take(records, ev).await.map_err(|e| e.message),
                portal_engine::asks::HEARD => return slack::LINE.heard(records, ev).await,
                _ => {}
            }
            if ev.kind == salaries::RUNS {
                return salaries::withdraw(records, ev).await.map_err(|e| e.message);
            }
            if ev.source == "hr" {
                return salaries::take(records, ev).await.map_err(|e| e.message);
            }
            if ev.kind == time_invoices::EVENT {
                return time_invoices::take(records, ev)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.source == "integrations" {
                return gateway::take(records, ev).await.map_err(|e| e.message);
            }
            if ev.source != records.def.id {
                told::take(records, ev).await.map_err(|e| e.message)?;
                return intake::take(records, ev).await.map_err(|e| e.message);
            }
            history::keep(records, ev).await.map_err(|e| e.message)?;
            steps::keep(records, ev).await.map_err(|e| e.message)?;
            salaries::on_run(records, ev).await.map_err(|e| e.message)?;
            pay_pages::on_own(records, ev)
                .await
                .map_err(|e| e.message)?;
            rentals::on_refund(records, ev)
                .await
                .map_err(|e| e.message)?;
            wallets::on_own(records, &self.sealer, ev)
                .await
                .map_err(|e| e.message)?;
            alerts::raise(records, ev)
                .await
                .map(|_| ())
                .map_err(|e| e.message)
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        let keys = self.keys();
        routes::router(self)
            .merge(api::router())
            .merge(money_api::router(keys))
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return portal_engine::run_with(DEFINITION, None);
    }
    let sealer = match Sealer::from_env(bank::KEY_VAR) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    // Without these two, payouts go by hand and payees ask the team to add their account.
    let (transit, payee) = match (
        optional(gateway::KEY_VAR),
        optional(payee_accounts::KEY_VAR),
    ) {
        (Ok(t), Ok(p)) => (t, p),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let finance = Finance {
        sealer,
        transit,
        payee,
    };
    portal_engine::run_with(DEFINITION, Some(Arc::new(finance)))
}

/// A key that may be left out. One that is there must be a right one.
fn optional(var: &str) -> Result<Option<Sealer>, String> {
    match std::env::var(var) {
        Ok(v) if !v.is_empty() => Sealer::from_env(var).map(Some),
        _ => Ok(None),
    }
}
