//! The HR desk's API (under /api, behind the engine's write guard). Every route is for the organization's HR
//! people: owners, admins and HR managers (members whose role from Admin gives Manage here); other members get 403 (their own record lives on the Employee portal).

pub mod analytics;
pub mod care;
pub mod desk;
pub mod directory;
pub mod leave;
pub mod org;
pub mod pay_month;
pub mod payroll;
pub mod people;
pub mod shares;

use crate::{
    Hr, access, announcements, attendance, checklists, details, exits, legal_asks, letters, mails,
    notify, papers, pay_rules, reports, setup, verify,
};
use axum::Router;
use axum::http::HeaderMap;
use axum::routing::{delete, get, post, put};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::Actor;
use std::sync::Arc;

pub fn router(ext: Arc<Hr>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/hr/overview", get(desk::overview))
        .route(
            "/o/{org}/hr/settings",
            get(desk::get_settings).put(desk::put_settings),
        )
        .route("/o/{org}/hr/analytics", get(analytics::analytics))
        .route(
            "/o/{org}/hr/attendance",
            get(attendance::month).post(attendance::mark_people),
        )
        .route(
            "/o/{org}/hr/checklists",
            get(checklists::list).post(checklists::start),
        )
        .route(
            "/o/{org}/hr/checklists/{id}",
            get(checklists::read).delete(checklists::remove),
        )
        .route(
            "/o/{org}/hr/checklists/{id}/steps/{key}",
            put(checklists::put_step),
        )
        .route(
            "/o/{org}/hr/checklist-templates",
            post(checklists::add_template),
        )
        .route(
            "/o/{org}/hr/checklist-templates/{id}",
            put(checklists::put_template).delete(checklists::remove_template),
        )
        // Without a session: the grant of the Employee portal says who may open which file.
        .route("/papers/{grant}", get(papers::open))
        // Without a session as well: the long key in the address belongs to one email.
        .route("/mail-files/{key}", get(mails::open_file))
        .route("/o/{org}/hr/mails", get(mails::list).post(mails::send))
        .route("/o/{org}/hr/reports", get(reports::list))
        .route("/o/{org}/hr/reports/{id}", get(reports::read))
        .route(
            "/o/{org}/hr/letters",
            get(letters::list).post(letters::send),
        )
        .route("/o/{org}/hr/letters/draft", post(letters::draft_one))
        .route("/o/{org}/hr/letters/preview", post(letters::preview))
        .route("/o/{org}/hr/letter-templates", post(letters::add_template))
        .route(
            "/o/{org}/hr/letter-templates/{id}",
            put(letters::put_template).delete(letters::remove_template),
        )
        .route(
            "/o/{org}/hr/legal",
            get(legal_asks::list).post(legal_asks::send),
        )
        .route(
            "/o/{org}/hr/legal/{id}/withdraw",
            post(legal_asks::withdraw),
        )
        .route(
            "/o/{org}/hr/employees/{id}/legal",
            get(legal_asks::of_person),
        )
        .route("/o/{org}/hr/access", get(access::offered))
        .route(
            "/o/{org}/hr/employees/{id}/access",
            get(access::read)
                .post(access::send)
                .delete(access::withdraw),
        )
        .route(
            "/o/{org}/hr/employees/{id}/access/mail",
            post(access::sign_in_mail),
        )
        .route(
            "/o/{org}/hr/employees/{id}/emails/{which}/code",
            post(verify::send),
        )
        .route(
            "/o/{org}/hr/employees/{id}/emails/{which}/verify",
            post(verify::confirm),
        )
        .route("/o/{org}/hr/setup", get(setup::list))
        .route("/o/{org}/hr/setup/{kind}", post(setup::add))
        .route(
            "/o/{org}/hr/setup/{kind}/{id}",
            put(setup::change).delete(setup::remove),
        )
        .route("/o/{org}/hr/pay-rules", get(pay_rules::list))
        .route("/o/{org}/hr/pay-rules/try", post(pay_rules::try_rules))
        .route("/o/{org}/hr/pay-rules/starter", post(pay_rules::fill))
        .route("/o/{org}/hr/pay-rules/{part}", post(pay_rules::add))
        .route(
            "/o/{org}/hr/pay-rules/{part}/{id}",
            put(pay_rules::save).delete(pay_rules::remove),
        )
        .route(
            "/o/{org}/hr/employees/{id}/pay-rules",
            get(pay_rules::of_person).put(pay_rules::put_person),
        )
        .route("/o/{org}/hr/exits", get(exits::list).post(exits::start))
        .route("/o/{org}/hr/exits/{id}", put(exits::change))
        .route("/o/{org}/hr/exits/{id}/stage", post(exits::step))
        .route(
            "/o/{org}/hr/announcements",
            get(announcements::list).post(announcements::add),
        )
        .route(
            "/o/{org}/hr/announcements/{id}",
            put(announcements::change).delete(announcements::remove),
        )
        .route("/o/{org}/hr/notices", get(notify::list).post(notify::send))
        .route("/o/{org}/hr/reporting", get(directory::reporting))
        .route("/o/{org}/hr/org/teams", get(org::teams))
        .route("/o/{org}/hr/org/teams/{id}", delete(org::remove_team))
        .route(
            "/o/{org}/hr/org/teams/{id}/shares",
            get(shares::list).post(shares::create),
        )
        .route("/o/{org}/hr/org/shares/{id}", delete(shares::revoke))
        .route("/o/{org}/hr/org/seats/{id}/remove", post(org::remove_seat))
        .route("/o/{org}/hr/hire", post(people::hire))
        .route("/o/{org}/hr/employees", get(directory::list))
        .route("/o/{org}/hr/employees/{id}/profile", get(people::profile))
        .route(
            "/o/{org}/hr/employees/{id}/details",
            get(details::read).put(details::save),
        )
        .route("/o/{org}/hr/employees/{id}/photo", get(details::photo))
        .route("/o/{org}/hr/employees/{id}/job", post(people::job))
        .route(
            "/o/{org}/hr/employees/{id}/personal",
            post(people::personal),
        )
        .route("/o/{org}/hr/employees/{id}/bank", post(people::bank))
        .route(
            "/o/{org}/hr/employees/{id}/bank/reveal",
            post(crate::bank::reveal_employee),
        )
        .route(
            "/o/{org}/hr/bank-requests/{id}/reveal",
            post(crate::bank::reveal_request),
        )
        .route(
            "/o/{org}/hr/bank-requests/{id}/proof",
            post(crate::bank::show_proof),
        )
        .route("/o/{org}/hr/employees/{id}/exit", post(people::exit))
        .route(
            "/o/{org}/hr/employees/{id}/exit/cancel",
            post(people::cancel_exit),
        )
        .route("/o/{org}/hr/employees/{id}/rehire", post(people::rehire))
        .route(
            "/o/{org}/hr/employees/{id}/compensation",
            post(people::add_compensation),
        )
        .route(
            "/o/{org}/hr/compensation/{id}",
            delete(people::remove_compensation),
        )
        .route("/o/{org}/hr/leave/balances", get(leave::balances))
        .route("/o/{org}/hr/leave/adjustments", post(leave::adjust))
        .route("/o/{org}/hr/leave/{id}/decision", post(leave::decide))
        .route("/o/{org}/hr/leave/{id}/cancel", post(leave::cancel))
        .route(
            "/o/{org}/hr/bank-requests/{id}/decision",
            post(leave::bank_decision),
        )
        .route("/o/{org}/hr/payroll/plan", get(payroll::plan))
        .route(
            "/o/{org}/hr/payroll/runs",
            get(payroll::runs).post(payroll::create_run),
        )
        .route(
            "/o/{org}/hr/payroll/runs/{id}",
            get(payroll::run).delete(payroll::delete_run),
        )
        .route(
            "/o/{org}/hr/payroll/runs/{id}/recompute",
            post(payroll::recompute),
        )
        .route(
            "/o/{org}/hr/payroll/runs/{id}/approve",
            post(payroll::approve),
        )
        .route(
            "/o/{org}/hr/payroll/runs/{id}/return",
            post(payroll::send_back),
        )
        .route(
            "/o/{org}/hr/payroll/runs/{id}/release",
            post(payroll::release),
        )
        .route(
            "/o/{org}/hr/payroll/runs/{id}/payslips/email",
            get(mails::payslips_sent).post(mails::payslips),
        )
        .route(
            "/o/{org}/hr/payroll/lines/{id}/adjustments",
            post(payroll::add_adjustment),
        )
        .route(
            "/o/{org}/hr/payroll/lines/{id}/adjustments/{index}",
            delete(payroll::remove_adjustment),
        )
        .route("/o/{org}/hr/payroll/lines/{id}/units", post(payroll::units))
        .route(
            "/o/{org}/hr/payroll/lines/{id}/payslip",
            get(payroll::payslip_pdf),
        )
        .route("/o/{org}/hr/payroll/lines/{id}/hold", post(payroll::hold))
        .route(
            "/o/{org}/hr/payroll/lines/{id}/unhold",
            post(payroll::unhold),
        )
        // The sealer for bank account numbers, for the handlers that seal or reveal them.
        .layer(axum::Extension(ext.sealer.clone()))
        .layer(axum::Extension(ext))
}

/// Refuses what `actor` would decide about themselves (`employee` is the work email it is about), unless no other
/// owner or admin could do it. `what` finishes "You cannot …".
pub async fn not_own(
    state: &AppState,
    org: &str,
    actor: &Actor,
    employee: &str,
    what: &str,
) -> ApiResult<()> {
    portal_engine::tenancy::not_your_own(&state.records.db, org, &actor.email, employee, what).await
}

/// The signed-in HR person (an owner, an admin or an HR manager by a role), as the actor of what they change.
pub async fn desk_user(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Actor> {
    let (user, access) = state.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(
            "Only HR (the organization's owners, admins and HR managers) can use the HR desk.",
        ));
    }
    Ok(Actor::person(&user.email))
}
