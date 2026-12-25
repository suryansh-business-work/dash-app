# HR portal

The HR desk: people, pay, leave and payroll. The organization's owners and admins use it, and HR managers: members with this portal whose role from Admin (Roles and permissions) gives Manage in HR. An HR manager runs the whole desk, decides nothing about themselves, and is a plain member in every other portal; who may do what here stays with owners and admins. Members get their own record, payslips and leave on the Employee portal.

## Modules (portal.json)

| Module | What it holds |
| --- | --- |
| employees | One record per person. Holds job, manager (`ref`), exit fields, bank details (only the masked number, `bankAccountMasked`; see "Bank account numbers"), a bank code (`ifsc`: IFSC, sort code, routing number, SWIFT or IBAN), a tax ID (`pan`: PAN, SSN, TIN, VAT) and a social security or pension number (`uan`: UAN, National Insurance), each of any country (4 to 30 letters and digits; the keys stay as they were), personal details (gender from the organization's own `genders` list, home and permanent address, emergency contact), plus `leaveBalances` (JSON kept up to date by the extension). |
| employee-history | Every hire, job change, exit, cancelled exit, rehire, pay change and bank change, with what changed. `details` holds the old and new values, so it is `private`: HR reads it on the web, MCP tools and workflows never show it. |
| compensation | Pay revisions: `lines` (JSON `{label, kind: earning, deduction or employer, amount, targetLinked}`), totals, CTC and the date each revision takes effect. `employeeEmail` names the person, so the Employee portal shows them their own. |
| team-structures, team-seats | Org-chart editor: seats form a tree. Each seat is filled, vacant or optional, may name who is joining (`incomingName`), and has a monthly cost, pay lines (`payLines`, JSON) and a scorecard (`kras`, JSON: key result areas with KPIs and weights). |
| leave, leave-types, holidays, leave-adjustments | Leave requests come in from the Employee portal. A request also keeps what the manager answered (`managerDecision`, note, who and when) and when it was decided. HR also keeps the leave types, holidays and manual balance changes. |
| payroll-runs, payroll-lines | One run per month. Each run has one line per employee, with breakdown, adjustments, holds, issues and published status. |
| bank-requests | Bank-detail changes people ask for on the Employee portal, with a proof file. `accountNumber` holds the masked number; the full one is in the vault. One the employee takes back before HR decides becomes `withdrawn`. |
| targets | Monthly targets with the person's own report and HR's review. `goals` holds up to 20 goals, one a line (`Calls: 200 calls`); the person reports a number for each (`goalResults`). |
| candidates | The hiring pipeline: every careers-page application from the Website portal arrives as an `applied` candidate. A rating (0 to 5), the interview day, a résumé file, and `stageLog` (JSON, who moved them when and why; written here only). `employeeRecord` is set when they are hired. |
| reviews | Performance reviews: the goals of the cycle, the person's own part (`selfAssessment`), the manager's (rating, score 0 to 10, assessment, next steps) and a summary. |
| goals | What someone works towards: measure, weight (the active goals of a person add up to 100 at most), days, progress. |
| trainings | Trainings given to someone: category (the organization's own list), must be done or not, due day, status and certificate. |
| documents | What is kept for a person, in three areas: `document` (with the day it ends), `benefit` (provider, number, what it covers) and `equipment` (given on, returned on). `shared` off keeps it from the person. |
| attendance | One mark a day for each person (the marks are the organization's own list), with the first and last time and the hours a time tracker saw, and who made it (`markedFrom`). |
| settings | Employee codes, notice and probation defaults, departments and locations, weekly offs, leave-year start, backdating, pay timing and pay day, whether runs are drafted on their own (`autoDraft`, off by default), whether a manager's answer decides leave (`managerDecides`, off by default), the time zone "today" is in, the reminders of targets (on or off, how many days before and after the due day), which of Legal's policy categories everyone accepts (`staffPolicies`) and the salary template. |

Modules whose records follow the rules below are `"writes": "extension"`: employees, employee-history,
compensation, leave, leave-adjustments, payroll-runs, payroll-lines, bank-requests and settings. The generic records
API and MCP refuse to write them (403), so payslips, pay, decisions and bank details only change through the routes
below (and the reactions). Team structures and seats, candidates, reviews, goals, trainings, documents, attendance,
targets, leave types and holidays stay plain records; every write of them is still checked (`routes/org.rs`,
`routes/care.rs`): the person must be on record, only HR writes about people, nobody rates their own review, days are in
order, equipment alone is returned.

The portal is at its limit of modules and `employees` at its limit of fields, so the extension keeps these in
collections of its own:

| Collection | What it holds |
| --- | --- |
| `_checklists`, `_checklist_templates` | Checklists of people who join or leave, and what they start from |
| `_setup` | The company setup, one list for each kind: departments (code, head, parent), positions (department, grade, seats), teams (lead), grades (salary band), shifts (start, end), locations (address, time zone), leave terms of a country (offered, quota, carry over) and what an employment type means for payroll |
| `_people_details` | One document per employee: position, team, grade, shift, working time, hours a day, work days, place, photo, bio and links |
| `_exit_cases` | One case per person who leaves, with its stages, interview notes and settlement |
| `_notices` | What HR sent to people |
| `_hr_announcements` | The announcements HR wrote, with who sees each, from when and until when |
| `_pay_rules`, `_pay_choices` | The payroll rules: pay types, what attendance marks count, deductions, income tax and its tables, with who changed what; and what was decided for one person (tax table, own percentage, exempt, deductions left out) |
| `_mails`, `_mail_files` | Every email HR asked for and what became of it; the PDF of a mail for a few days, under a random address |
| `_email_checks` | Which address of a person is confirmed; a code only hashed |
| `_access_asks`, `_past_accounts` | What HR asked Admin about an account, the answer and what became of it; and the people Admin blocked or removed, with what they could open |
| `_staff_requests` | The state of the requests on the Employee portal, for the report |
| `_legal_papers`, `_legal_groups`, `_legal_asks` | The papers of Legal in use, its groups of papers, and who was asked to sign which |
| `_letters` | The letter templates |

Departments and locations that so far were only names in the settings or on an employee become entries the first time
the lists are read. Renaming an entry renames it on the employees too; an entry that is in use is not deleted.

## Reactions (events in)

- `employee.leave-requests.created` creates a `leave` record. `employee.leave-requests.updated` with status `cancelled` cancels it. When the manager's answer changes, it is copied to the HR record; with
  `managerDecides` on it also decides the request, unless HR has, or the balance does not cover it.
- `employee.bank-changes.created` creates a `bank-requests` record. `proofUrl` is `$file.proof`.
- `employee.targets.updated` (when `submittedAt` changes) marks the target `submitted`.
- `employee.goals.updated` (when `progressAt` or `managerAt` changes), `employee.trainings.updated` (`progressAt`) and
  `employee.reviews.updated` (`selfAt` or `managerAt`) bring back what the person and their manager wrote.

The extension also takes contact details from `employee.profiles.updated` (when `contactUpdatedAt` changed) into
`employees`, with an entry in the history that names the person, and Admin's time zone from `admin.app-settings.*`: it is
HR's until HR chooses its own, and a later change in Admin replaces it.

`employee.checklists.updated` ticks a step that the person or their manager did. `employee.attendance.*` and the time
tracker's `tracker.attendance.created` and `.updated` (`employee`, `day`, `at`) mark a day: a mark by HR is never
changed by them, and the tracker only adds times to a mark that somebody made.

It also listens to the leave-request events and refreshes that person's `leaveBalances`, to
`employee.bank-changes.updated` (status `withdrawn`) and closes that request unless HR has decided, and to
`finance.payroll.updated`: when Finance releases the payroll of an approved run, its payslips are published as if HR had
pressed Release; a release or return by Finance is written in the run's history.

`communications.messages.updated` says whether an email went out, `admin.approvals.updated` what Admin answered about an
account and then what became of the change (`accessStatus`, `accessAnswer`), `admin.member-profiles.*` who is blocked or
was removed, `employee.requests.*` what people ask for, `employee.policy-acceptances.created` that somebody accepted a policy there (a request to sign it is then signed), and `legal.documents`, `legal.contracts`, `legal.policies`, `legal.paper-groups` and `legal.signature-requests` which papers there are to
sign and how far each one is.

## Events out

Beside the records' own events:

| Event | Values |
| --- | --- |
| `hr.checklists.created`, `.updated`, `.deleted` | The whole checklist with its steps; the Employee portal keeps a copy |
| `hr.people-details.updated` | `employee` (email), what `_people_details` holds with the names of its entries, the shift's times, the photo (a data URL) and `leaveNotOffered`; for the Employee portal |
| `hr.work-arrangements.updated` | `employee`, `targetMinutes` a day (null when nobody set any), `days` (`mon` to `sun`; empty for the company's week), `workFrom`, `workTime` and `timeZone` of their location; for a portal that plans or counts hours, such as the Time Tracker |
| `hr.exits.updated` | `employee`, `stage`, `resignedOn`, `lastDay`; never the interview notes or the settlement |
| `hr.announcements.created`, `.updated`, `.deleted` | The announcement: `title`, `body`, `category`, `audience` (`employees`, `department` or `people`), `department`, `to` (emails, for `people`), `pinned`, `status`, `publishDate`, `expiresOn` |
| `hr.notices.created` | `kind`, `title`, `text`, `link` and `to` (the emails of who gets it) |
| `hr.mails.created` | An email for Communications to send: `status` queued, `email`, `category`, `subject`, `body`, `attachments`, `kind`. Always `secret`: it can hold a code, a payslip's address or a sign-in link |
| `hr.approval-requests.asked`, `.closed` | `type` access, for Admin: the request with `access` (`action` invite, access, suspend, restore or remove, `email`, `name`, `role`, `portals`) and `dueDate` (the joining or last working day) |
| `hr.legal-assignments.created` | For Legal: `kind`, `paper`, `signerName`, `signerEmail`, `designation`, `message`, `readOnly` |
| `hr.legal-assignments.updated` | For Legal: HR takes the request back (`status` cancelled) |

It also listens to `employee.about-me.updated`: the photo, bio and links a person changed themselves.

## Schedules

Hourly, on one replica at a time (`portal_engine::schedule`), in every organization:

- `exit-sweep` exits people whose last working day has passed.
- `payroll-draft` prepares the run of every due month when `settings.autoDraft` is on and pay is recorded. A month that ever
  had a run, even a deleted one, is left alone. Nothing is approved on its own.
- `pay-structures` names the employee on pay revisions from before `employeeEmail`.

## Extension API (`server/`, all under `/api/o/{org}/hr`)

| Area | Routes |
| --- | --- |
| Overview | `GET overview`: counts (with who joined and left this month), people by department, upcoming joiners, exits and probation ends, the latest run, due months, `unrecorded` (members of the Employee portal without an employee record), birthdays and work anniversaries of the next 30 days, and `work`: open and late reviews, trainings and checklist steps, documents that end soon, and today's attendance |
| Settings | `GET` (with `nextCode`, the next free employee code) and `PUT settings` |
| People | `GET employees` (the directory: `q`, `status`, `department`, `type`, `manager`, `sort`, `dir`, `page`)<br>`POST hire` (with `candidateId` the candidate is marked as hired and linked to the record)<br>`GET employees/{id}/profile`<br>`POST employees/{id}/{job, personal, bank, exit, exit/cancel, rehire, compensation}`<br>`DELETE compensation/{id}` |
| Company setup | `GET setup`: every list; `POST setup/{kind}`, `PUT` and `DELETE setup/{kind}/{id}` |
| Work arrangement, photo and bio | `GET` and `PUT employees/{id}/details`, `GET employees/{id}/photo` |
| Reporting lines | `GET reporting`: everyone under whom they report to, and who reports to nobody |
| Exits | `GET exits`, `POST exits` (`employeeId`, `resignedOn`, `exitType`, `reason`)<br>`PUT exits/{id}`: notes, handover, papers, settlement<br>`POST exits/{id}/stage` (`stage`, `note`; approving takes `exitDate`, `eligibleForRehire`, `handOverTo`) |
| Announcements | `GET` and `POST announcements`, `PUT` and `DELETE announcements/{id}` (`title`, `body`, `category`, `audience` all, department or people, `department`, `employees`, `pinned`, `publishDate`, `expiresOn`, `status` draft or published; a change sends the `version` it was read at, 409 when it changed since) |
| Notices | `GET` and `POST notices` (`kind`, `title`, `text`, `link`, `audience` all, department or people) |
| Attendance | `GET attendance?month`: everyone against every day, with marks, leave, days off and holidays<br>`POST attendance` (`employees`, `day`, `status`, `note`): marks a day for up to 500 people |
| Checklists | `GET` and `POST checklists` (`employeeId`, `templateId`)<br>`GET` and `DELETE checklists/{id}`: with the equipment the person still has<br>`PUT checklists/{id}/steps/{key}` (`done`, `note`)<br>`POST checklist-templates`, `PUT` and `DELETE checklist-templates/{id}` (`name`, `purpose` joining or leaving, `auto`, `steps`) |
| Files for the Employee portal | `GET /api/papers/{grant}`: one file of a document, for a person who got a five-minute grant from the Employee portal; no session |
| Analytics | `GET analytics?days` (30, 90, 180 or 365): the period's figures and the ones before it, twelve months, departments, and the team's make-up; counts and days, no amounts |
| Org chart | `GET org/teams`: every team with its seats counted and their monthly cost<br>`POST org/seats/{id}/remove` (`withTeam`): the seats under it move up or go too<br>`DELETE org/teams/{id}`: a team with its seats and its links<br>`GET` and `POST org/teams/{id}/shares` (`label`, `pay`, `scorecard`, `expiresInDays`): public links to a team's chart, 20 at most<br>`DELETE org/shares/{id}`: stops a link |
| Leave | `GET leave/balances?year`<br>`POST leave/adjustments`<br>`POST leave/{id}/{decision, cancel}` |
| Bank requests | `POST bank-requests/{id}/decision`<br>`POST bank-requests/{id}/proof`: the proof's address; who opened it and when is kept on the request and in the history |
| Bank numbers (owners and admins) | `POST employees/{id}/bank/reveal`<br>`POST bank-requests/{id}/reveal` |
| Payroll runs | `GET payroll/plan?month`: who would be paid, how much, and who not and why<br>`GET` and `POST payroll/runs` (`month`, `employees` for only some)<br>`GET` and `DELETE payroll/runs/{id}`<br>`POST payroll/runs/{id}/{recompute, approve, return, release}` |
| Payroll rules | `GET pay-rules`: all of them with the log of changes<br>`POST pay-rules/{part}`, `PUT` and `DELETE pay-rules/{part}/{id}` (`version`, `value`; parts pay-types, deductions, tax-tables, tax, marks)<br>`POST pay-rules/starter` (`version`): fills empty rules of an organization that pays in INR with India's tax tables (both regimes), provident fund, state insurance and professional tax (off), for HR to correct; the figures are in `rules/starter.rs` and belong to the tax year from April 2026<br>`POST pay-rules/try`: a made-up salary, nothing is saved<br>`GET` and `PUT employees/{id}/pay-rules`: the choices for one person, with this month as it would be now |
| Payslips by email | `GET` and `POST payroll/runs/{id}/payslips/email` (`lines`, `again`): how many are on their way, and who was left out and why; one that fails stops no other |
| Emails | `GET` and `POST mails` (`employees`, `subject`, `message`, `personal`)<br>`POST employees/{id}/emails/{work, personal}/{code, verify}`: five codes an hour, each for fifteen minutes and five tries |
| Accounts | `GET access?department`: portals, the usual ones of a department, and members without an employee record<br>`GET`, `POST` and `DELETE employees/{id}/access`: the account, and what Admin is asked; `DELETE` (`?request=` for one) also takes back what Admin approved for a later day<br>`POST employees/{id}/access/mail`: how to sign in and choose a new password; HR never sees or sets one |
| Papers to sign | `GET` (also Legal's groups of papers) and `POST legal` (`employees`, `papers`, `message`, `readOnly`: documents and contracts only to read, nothing to sign), `GET employees/{id}/legal`<br>`POST legal/{id}/withdraw`: takes back one that HR asked and nobody answered, or a paper that was only to read |
| Letters | `GET letters`; `POST letter-templates`, `PUT` and `DELETE letter-templates/{id}`<br>`POST letters/draft` (`employee`, `template`), `POST letters/preview` (PDF), `POST letters` (`share`, `email`): a PDF on the person's documents |
| Reports | `GET reports`, `GET reports/{id}?from&to&department` (the first 50 rows; `format=csv` for all). Salaries are in none |
| Payroll lines | `POST payroll/lines/{id}/units`: the time worked, instead of the attendance<br>`GET payroll/lines/{id}/payslip` (the payslip as a PDF, marked "Draft, not released" until it is; with the logo of the organization when it is a PNG or a JPEG, the settings `payslipAddress` and `payslipContact`, and the person's tax ID and social security number)<br>`POST payroll/lines/{id}/adjustments`<br>`DELETE payroll/lines/{id}/adjustments/{index}`<br>`POST payroll/lines/{id}/{hold, unhold}` |

Nobody in HR decides about themselves: their own bank change or account, pay, leave, leave balance and salary line (adjustments, hold) answer 403 and wait for another owner or admin. When the organization has no other owner or admin, they may.

Members get 403 on every route. Only the organization's owners and admins (and platform admins) can use the two reveal routes to see full account numbers.

### Public org chart

A link opens `/s/<token>` without signing in and shows one team as it is now: seats, names and, when the person who made
the link chose so, pay and scorecards. The address is shown once; only its hash is kept. A stopped, expired or unknown
link shows nothing. The engine serves it (`GET /api/t/{token}`, page kind `org-chart`) with a limit per address.

### MCP tools (`server/src/mcp.rs`)

Beside the generic record tools, with the same rules as the routes. Writes take a `reason`; * needs `confirm`.

| Area | Tools |
| --- | --- |
| Read | `get_hr_overview`, `get_hr_analytics`, `find_employees`, `get_employee_profile`, `list_team_structures`, `list_leave_balances`, `list_payroll_runs`, `get_payroll_run` |
| People | `hire_employee`, `change_employee_job`, `record_employee_exit`*, `cancel_employee_exit`, `rehire_employee`* |
| Org chart | `list_team_shares`, `share_team_structure`* (never with pay), `stop_team_share`*, `remove_team_seat`*, `remove_team_structure`* (seats are added and changed with the generic record tools, with the same checks) |
| Attendance and checklists | `get_attendance_month`, `mark_attendance`, `list_checklists`, `start_checklist`, `tick_checklist_step`, `delete_checklist`*, `save_checklist_template`, `delete_checklist_template`* |
| Leave | `decide_leave_request`*, `cancel_leave_request`*, `adjust_leave_balance`* |
| Company | `get_company_setup`, `save_company_setup`, `delete_company_setup`*, `get_reporting_lines`, `change_work_arrangement`, `send_staff_notice`*, `list_staff_notices`, `save_staff_announcement`*, `delete_staff_announcement`*, `list_staff_announcements` |
| Exits | `list_exits`, `start_exit`, `move_exit`* |
| Payroll rules | `get_payroll_rules`, `try_payroll_rules`, `save_payroll_rule`*, `delete_payroll_rule`*, `set_person_payroll_rules`, `set_worked_time` |
| Emails and accounts | `list_sent_emails`, `email_employees`*, `email_payslips`*, `send_email_code`, `confirm_email_code`, `get_employee_access`, `request_employee_access`*, `withdraw_access_request`, `send_sign_in_help` |
| Letters, papers and reports | `list_letter_templates`, `save_letter_template`, `delete_letter_template`*, `issue_letter`*, `list_papers_to_sign`, `request_signatures`*, `withdraw_signature_request`*, `list_reports`, `get_report` |
| Payroll | `get_payroll_plan` (no amounts), `prepare_payroll_run`, `recompute_payroll_run`, `approve_payroll_run`*, `return_payroll_run`*, `release_payroll_run`*, `delete_payroll_draft`*, `hold_salary`*, `release_salary_hold`* |

Their answers hold only listed fields: no amounts, account numbers, PAN, UAN or home details (`hasPay` and
`hasBankAccount` say whether they are recorded). Pay revisions, bank details, bank decisions and one-off amounts have no
tool on purpose: HR does those on the web.

### Bank account numbers

- Full account numbers are sealed at rest with AES-256-GCM (`portal_engine::seal`, shared with Integrations) in the `_bank_vault` collection, bound to the organization, module and record (`<org>|employees|<id>`), so a copied value does not open anywhere else.
- The key is `HR_SEAL_KEY`: 32 random bytes, base64 (`openssl rand -base64 32`). The portal does not start without it; `PORTAL_DEV=1` uses a fixed development key. Losing the key loses the stored numbers (HR re-enters them).
- Records keep only the masked tail (`•••• 9012`): `employees.bankAccountMasked`, and a bank change's `accountNumber`. The Employee portal sends that number sealed with `BANK_TRANSIT_KEY` (the same key in both portals, required here too); the extension opens it and puts it in the vault.
- Hiring, `POST employees/{id}/bank` and approving a bank change seal the new number. At start, numbers left in plain text by earlier versions are sealed and removed from the records.
- Every reveal is written to `_bank_reveals` (who, when, which record) and to the employee's history (`bank-revealed`), so it also reaches the Logs portal.
- The web shows the masked number with a Reveal button for owners and admins.

### Rules (in `server/src/rules`)

The calculation rules are pure functions, each with unit tests that use the reference numbers.

- **Money:** amounts are counted in paise and stored in rupees.
- **Compensation:** totals and CTC. A revision applies from its start date, one a day. A line of the salary template is a fixed amount, a percentage of the CTC or of the basic (the first line), or the balance of the CTC (one earning at most).
- **Org chart:**
  - A seat sits in its own team and never under itself; a team has at most 500 seats.
  - A filled seat names the person, except an AI agent's.
  - Pay lines are fixed or variable (an expected amount, with a range), a month, a year or per unit. With any, they give the seat's monthly cost: a yearly amount counts as a twelfth, pay per unit is not budgeted. Optional seats are never budgeted.
  - The weights of a scorecard's key result areas add up to 100, and so do the KPIs' inside each.
  - The generic API refuses to delete a seat with seats under it, or a team with seats; the routes above say what happens to them.
- **People:**
  - A generated employee code steps over codes already given.
  - A manager must still work here, and nobody can report to someone who reports up to them.
  - A job change must change something; its note is kept in the history.
  - Someone with direct reports leaves only when the exit names who takes them (`handOverTo`); they move at once. One of the reports may take over, and then reports to the leaver's manager.
  - A rehire sets the whole job; a department, location or manager left out of the request stays, an empty one is cleared.
- **Leave:**
  - Approving checks the balance again as of the last day asked for. Unpaid leave has no balance.
  - HR may cancel waiting or approved leave, with a reason.
  - Unpaid leave in a month whose payroll is approved or released is neither approved nor cancelled.
  - Leave years can start in any month.
  - Quotas are granted yearly or monthly, and mid-year joiners get a share.
  - Unused leave carries forward up to a cap.
  - Pending days are left out of the closing balance.
  - Weekly offs and holidays are skipped: the person's own work days when HR set any, and only the holidays kept where they work (`rules/place.rs`). Working-day helpers live in `portal_engine::calendar`.
  - The leave terms of a country replace the quota and carry over of a leave type for people who work there, or say that it is not offered.
- **Payroll rules** (a new organization has pay types and no deduction or tax; one that pays in INR can start from the usual ones of India, which are then its own):
  - A pay type has one of four bases: a monthly salary (less for days not employed and unpaid leave), a fixed amount a month, a rate a day, a rate an hour.
  - A deduction is a percentage, an amount or a wage band, with a share of the employee and one of the employer, on the gross pay, the basic or named earnings. It can have a ceiling, a wage limit, countries, employment types and months.
  - Income tax is off, one percentage, or a table for each tax year (slabs, an amount taken off first, a rebate, a surcharge). The tax of the year, less what was withheld, is spread over the months that are left.
  - Sums are exact fractions and are rounded once, half up, in `rules/amount.rs`: to two decimals, a whole amount, or up to one.
  - Releasing a run emails the payslips when `settings.emailPayslips` is on.
- **Payroll:**
  - Pay is prorated by the days someone is employed in the month, at the revision in force each day.
  - Unpaid leave is taken out.
  - Target-linked pay is paid only after the target is reviewed.
  - Adjustments are added to a line.
  - Issues: `no-compensation`, `no-units` (a rate, and no time worked), `no-bank`, `negative-net` and `unsupported-currency` (pay set in another currency than the organization's) block payment. `pending-leave`, `target-not-reviewed` and `no-tax-table` are warnings.
  - The pay date depends on the pay timing and pay day. The drafting window opens a set number of days before the pay day.
  - A run is prepared at most one month ahead, and not before `settings.runFromDay` of its month when that is set.
  - It pays everyone whose employment type is paid in payroll, or the people picked; someone who already has a line for that month is never paid twice.
  - A draft whose pay, leave, targets or bank details changed since it was worked out names the people (`stale`) and is not approved until it is recomputed.
  - A run moves draft → approved → released. Only a draft can be edited or deleted. An approved run can be sent back with a note. Releasing a run publishes the payable lines, and the Employee portal turns them into payslips.
- **Checklists:**
  - A new organization starts with one template for joining and one for leaving; both may be changed or removed.
  - A template with `auto` starts by itself when someone is hired or their exit is recorded. One person has one open checklist of each purpose.
  - The person ticks only their own steps and the manager only the manager's; HR may tick all. A finished checklist is told to whoever runs HR.
  - Each step has who does it (HR, IT, the manager, the employee) and its days from the joining or last working day. When that day moves, the open steps move too.
  - A cancelled exit removes its open checklist.
  - An exit checklist is not finished while the person still has equipment.
- **Candidates:** a change of stage is written in `stageLog` with the note given for it. A candidate is hired once.
- **Exit stages:** resigned, approved, notice, clearance, settlement, exited; or withdrawn, with a reason. Approving records the exit on the employee record. The case closes only after the last working day, when nothing is left to give back. An exit recorded on the profile opens a case too.
- **Exits:** a past last working day exits the person straight away; otherwise they serve notice. A scheduled exit can be cancelled. Only someone who has left can be rehired.

## Web (`web/src`)

The custom sections are:

- desk (overview, with today's attendance, open people work, birthdays and anniversaries)
- analytics (the period against the one before, charts, departments)
- people (directory with filters kept in the address, hire wizard that can start from a candidate, profile, job, exit and rehire dialogs, compensation)
- org-chart (the tree, also drawn from who reports to whom, a seat's details, pay and scorecard, undo and redo, all teams in a table). `?structure=` and `?seat=` open a team and a seat.
- company setup (departments, positions, teams, grades, shifts, locations, employment types) and leave by country
- exits (who leaves, stage by stage, and past exits; `?exit=` opens one)
- notify (a notice to everyone, a department or some people, and what was sent)
- checklists (open and finished onboarding and exit checklists, their steps, templates)
- attendance month (a grid of people and days; `?month=2026-11` opens a month; a click on a day marks it)
- leave and leave balances
- payroll (runs, run page with payslips by email, line drawer)
- payroll rules (pay types, deductions, income tax, a try-out, changes)
- letters (write one from a template, templates), emails (write, and what was sent), reports (preview and CSV)
- on a profile: the account, papers to sign, confirmed addresses, tax and deductions
- bank requests
- settings

Forms use React Hook Form with Yup schemas (`schemas.ts` of each folder, shared checks in `rules.ts`): what is wrong shows under
its field, also what the server refuses. `NoteDialog` is the one dialog for "say why".

Every page has a Vitest file next to it.

## Not ported, and why

- Some reference features are not part of dashapp: pods, clubs, venues, hosts, coins, and accounts that were never recorded.
- HR "release" publishes payslips. Finance's own release or return of the payroll it got from an approved run comes back
  through reactions on `finance.payroll.updated` (released: status and `releasedAt`; returned: back to draft with
  the note; completed: when every salary was paid, and the reference). `finance.salaries.updated` brings back each salary's
  payment (to pay, held, being paid, paid, failed with the reason).
- "Today" is the day in `settings.timeZone`; while that is empty, the day in the time zone of Admin's app settings
  (`records.today(org)`), and the UTC day until there is one.
