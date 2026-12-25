//! The HR portal (hr.dashapp.cloud). The engine runs its records, sign-in, events and reactions (`../portal.json`);
//! this crate adds the HR desk: hiring, job and pay changes, exits and rehires with history, leave balances and
//! decisions, bank-detail changes and monthly payroll runs.

mod access;
mod announcements;
mod attendance;
mod bank;
#[cfg(test)]
mod care_tests;
#[cfg(test)]
mod checklist_tests;
mod checklists;
#[cfg(test)]
mod company_tests;
#[cfg(test)]
mod day_tests;
#[cfg(test)]
mod desk_tests;
mod details;
#[cfg(test)]
mod exit_tests;
mod exits;
mod legal_asks;
mod letters;
mod mails;
mod mcp;
mod notify;
#[cfg(test)]
mod org_tests;
mod papers;
mod pay_rules;
#[cfg(test)]
mod pay_tests;
#[cfg(test)]
mod reach_tests;
mod reports;
mod routes;
mod rules;
mod setup;
#[cfg(test)]
mod share_tests;
mod staff_requests;
mod store;
#[cfg(test)]
mod tests;
mod verify;

use futures::FutureExt;
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::links::PublicPage;
use portal_engine::mcp::McpTool;
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::Schedule;
use portal_engine::seal::{BANK_TRANSIT_VAR, Sealer};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// The Employee portal's leave requests: their days change balances, which HR keeps on the employee record.
const LEAVE_EVENTS: [&str; 2] = [
    "employee.leave-requests.created",
    "employee.leave-requests.updated",
];

/// Someone changed their own contact details on the Employee portal.
const CONTACT_CHANGED: &str = "employee.profiles.updated";

/// What Finance did with the payroll of an approved run.
const FINANCE_PAYROLL: &str = "finance.payroll.updated";

/// Admin's app settings, which hold the time zone of the organization (the engine binds them for every portal).
const ADMIN_SETTINGS: &str = "admin.app-settings.";

/// Who the background work acts as.
const SYSTEM: &str = "hr@events";
const SCHEDULE: &str = "hr@schedule";

const HOUR: Duration = Duration::from_secs(3600);

/// The HR extension; `sealer` seals bank account numbers (`bank.rs`), `transit` opens the ones that the Employee
/// portal sealed for HR (`BANK_TRANSIT_KEY`, in these two portals only).
pub struct Hr {
    pub sealer: Sealer,
    pub transit: Sealer,
}

impl Extension for Hr {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        async move {
            for made in [
                checklists::ensure_indexes(records).await,
                setup::ensure_indexes(records).await,
                details::ensure_indexes(records).await,
                exits::ensure_indexes(records).await,
                pay_rules::ensure_indexes(records).await,
                mails::ensure_indexes(records).await,
                verify::ensure_indexes(records).await,
                access::ensure_indexes(records).await,
                announcements::ensure_indexes(records).await,
                legal_asks::ensure_indexes(records).await,
                staff_requests::ensure_indexes(records).await,
            ] {
                made.map_err(|e| e.to_string())?;
            }
            // Plain account numbers from before sealing: sealed before the API serves.
            let moved = bank::migrate(records, &self.sealer)
                .await
                .map_err(|e| e.message)?;
            if moved > 0 {
                tracing::info!(moved, "sealed stored bank account numbers");
            }
            Ok(())
        }
        .boxed()
    }

    fn bindings(&self) -> Vec<String> {
        LEAVE_EVENTS
            .iter()
            .chain([
                &bank::CHANGE_UPDATED,
                &CONTACT_CHANGED,
                &checklists::TICKED,
                &details::ABOUT_CHANGED,
                &mails::MESSAGE_UPDATED,
                &access::ANSWERED,
            ])
            .chain(&attendance::EVENTS)
            .map(|e| (*e).to_owned())
            .chain(legal_asks::bindings())
            .chain([access::PROFILES, staff_requests::EVENTS].map(|p| format!("{p}*")))
            .collect()
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        async move {
            routes::org::before_write(records, draft).await?;
            routes::care::before_write(records, draft).await
        }
        .boxed()
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        async move {
            if ev.kind == bank::CHANGE_EVENT {
                return bank::on_change(records, &self.sealer, &self.transit, ev)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == mails::MESSAGE_UPDATED {
                return mails::on_message(records, ev).await.map_err(|e| e.message);
            }
            if ev.kind == access::ANSWERED {
                return access::on_answer(records, ev).await.map_err(|e| e.message);
            }
            if ev.kind.starts_with(access::PROFILES) {
                return access::on_profile(records, ev).await.map_err(|e| e.message);
            }
            if ev.kind.starts_with(staff_requests::EVENTS) {
                return staff_requests::on_event(records, ev)
                    .await
                    .map_err(|e| e.message);
            }
            if legal_asks::is_ours(&ev.kind) {
                return legal_asks::on_event(records, ev)
                    .await
                    .map_err(|e| e.message);
            }
            let actor = Actor {
                email: SYSTEM.into(),
                hops: ev.hops + 1,
            };
            if ev.kind.starts_with(ADMIN_SETTINGS) {
                return store::admin_settings(records, ev, &actor)
                    .await
                    .map_err(|e| e.message);
            }
            if attendance::EVENTS.contains(&ev.kind.as_str()) {
                return attendance::on_event(records, ev, &actor)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == checklists::TICKED {
                return checklists::on_ticked(records, ev, &actor)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == details::ABOUT_CHANGED {
                return details::about_changed(records, ev, &actor)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == CONTACT_CHANGED {
                return routes::people::contact_changed(records, ev)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == bank::CHANGE_UPDATED {
                return bank::on_withdrawn(records, ev, &actor)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == FINANCE_PAYROLL {
                return routes::payroll::finance_decided(records, ev, &actor)
                    .await
                    .map_err(|e| e.message);
            }
            if !LEAVE_EVENTS.contains(&ev.kind.as_str()) {
                return Ok(());
            }
            routes::leave::manager_answered(records, ev, &actor)
                .await
                .map_err(|e| e.message)?;
            let email = ev
                .data
                .pointer("/values/employee")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            match store::employee_by_email(records, &ev.org_id, email).await {
                Ok(Some(emp)) => store::refresh_balances(records, &ev.org_id, &emp.id, &actor)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.message),
                Ok(None) => Ok(()),
                Err(e) => Err(e.message),
            }
        }
        .boxed()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            // People whose last working day has passed leave (status exited, with a history entry).
            Schedule::every("exit-sweep", HOUR, |records| async move {
                sweep_all(&records).await
            }),
            Schedule::every("payroll-draft", HOUR, |records| async move {
                draft_all(&records).await
            }),
            Schedule::every("pay-structures", HOUR, |records| async move {
                name_all(&records).await
            }),
        ]
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        vec![routes::shares::page()]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools(&self.sealer)
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self)
    }
}

/// Closes due notices in every organization that has someone on notice.
async fn sweep_all(records: &Records) -> Result<(), String> {
    let orgs = records
        .coll("employees")
        .distinct(
            "orgId",
            doc! { "values.status": "on-notice", "deletedAt": Bson::Null },
        )
        .await
        .map_err(|e| e.to_string())?;
    let actor = Actor::person(SYSTEM);
    for org in orgs.iter().filter_map(Bson::as_str) {
        store::sweep_exits(records, org, &actor)
            .await
            .map_err(|e| e.message)?;
    }
    Ok(())
}

/// Pay revisions without their employee's email, in every organization that still has one.
async fn name_all(records: &Records) -> Result<(), String> {
    let orgs = records
        .coll("compensation")
        .distinct(
            "orgId",
            doc! { "values.employeeEmail": Bson::Null, "deletedAt": Bson::Null },
        )
        .await
        .map_err(|e| e.to_string())?;
    for org in orgs.iter().filter_map(Bson::as_str) {
        if let Err(e) = store::name_structures(records, org, &Actor::person(SCHEDULE)).await {
            tracing::warn!(org, error = %e.message, "pay structures not named");
        }
    }
    Ok(())
}

/// Prepares due payroll runs where the organization asked for it. One organization's problem does not stop the rest.
async fn draft_all(records: &Records) -> Result<(), String> {
    let actor = Actor::person(SCHEDULE);
    for org in portal_engine::schedule::orgs(records).await? {
        if let Err(e) = routes::payroll::draft_due(records, &org, &actor).await {
            tracing::warn!(org, error = %e.message, "payroll not drafted");
        }
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return portal_engine::run_with(DEFINITION, None);
    }
    let keys = Sealer::from_env(bank::KEY_VAR)
        .and_then(|sealer| Ok((sealer, Sealer::from_env(BANK_TRANSIT_VAR)?)));
    let (sealer, transit) = match keys {
        Ok(k) => k,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    portal_engine::run_with(DEFINITION, Some(Arc::new(Hr { sealer, transit })))
}
