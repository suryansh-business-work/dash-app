# Employee portal

Self-service for every member: their record, leave, payslips, bank details, targets and expenses. Most modules have an `owner` email field. Members see and change only their own records, and the engine stamps their email on what they create.

## Modules (portal.json)

| Module | Owner | Filled by |
| --- | --- | --- |
| profiles | email | HR (`hr.employees.created` and `.updated`). The person edits their contact details. |
| leave-requests | employee | The person. HR's decision comes back from `hr.leave.updated`. |
| payslips | owner | HR (`hr.payroll-lines.updated` with `published` = true), with the state, date and bank reference of the payment |
| pay-structures | employee | HR (`hr.compensation.created`, `.updated`, `.deleted`): what was agreed, from each date on |
| bank-changes | owner | The person, with a proof file (PDF or image, up to 5 MB). HR's decision comes back from `hr.bank-requests.updated`. |
| targets | owner | HR (`hr.targets.*`). The person reports progress, with a number for each of the target's `goals`; HR gets them as `goalResults`. |
| expense-claims | employee | The person. Finance's status comes back from `finance.expenses.updated`. |
| holidays, leave-types, work-rules | — | HR (`hr.holidays.*`, `hr.leave-types.*`, `hr.settings.*`). A deleted holiday is marked cancelled. |
| notices | to | This portal, when HR, Finance or a manager decided something. Queued for an email too. |
| requests | owner | Requests to the team. A person sees and changes only their own while nobody handles them; the manager gives an answer; owners and admins see and close all of them |
| goals, trainings | employee | HR (`hr.goals.*`, `hr.trainings.*`). The person reports progress; a goal that is only drafted is hidden |
| reviews | employee | HR (`hr.reviews.*`). The person writes a self-assessment, then the manager the rest. What others wrote is not shown before the review is finished |
| documents | employee | HR (`hr.documents.*`, only those that are shared): documents, benefits and equipment. The file stays in HR |
| attendance | employee | The person marks today; HR's and the time tracker's marks come from `hr.attendance.*` |
| checklists | employee | HR (`hr.checklists.*`): joining and leaving. The person and their manager tick their own steps |
| delegations | fromEmail | The person: approvals handed over to a colleague for some days |
| tickets | employee | Questions for the help desk. Who asked, the handler, and the owners and admins (the desk) see one; the topics are the organization's (`help-topics`) |

Announcements are not a module, because their generic list would show drafts and news for managers to everyone: the
extension keeps a copy of Communications' `announcements` and of HR's (`hr.announcements.*`: for all staff, one department or
chosen people) in `_announcements`. Copies of what HR says about how people
work and what they show (`_people`, from `hr.people-details.updated`) and of exits (`_exits`, from `hr.exits.updated`) are
its own too, because everyone may see only a part of them. `_notice_choices` holds which notices each person wants.
`_ticket_messages` holds what was said on a ticket; its files are on the ticket itself, so a note of the desk has none.
`_policies` and `_papers_to_sign` are copies of Legal's published policies and signature requests, `_accepted` is who
accepted which wording, and `_paper_texts` the wording of the documents and contracts someone here is asked to sign, with their
answer until Legal confirms it. When this portal starts, Legal tells what it had before (`.snapshot`), without a notice to anybody.
`_tracked_days` is the Time Tracker's total of each day; it starts with the first event that arrives. `_tracked_pay` is what an hour earns somebody (`tracker.pay-rates.updated`), shown to that person only.

Every module except `expense-claims` and `requests` is `"writes": "extension"`: the generic records API and MCP
refuse to write them (403). People change them only through the routes below, and HR's records arrive through
reactions, so a member cannot forge a payslip, a leave decision or a bank change.

An expense claim is its owner's only until Finance decides: nobody sets its status here, and a claim that Finance
approved, rejected or paid cannot be edited (409). The portal gives it a number (`EXP-00001`, per organization), keeps
Finance's fields as Finance set them, and fills `receipt` with the address of the uploaded `bill`. A claim is never
deleted, because Finance has a copy: its owner withdraws it, and Finance's copy then says not to pay.

A new bank account number is not kept here. The record holds its last four digits (`•••• 7777`) and `accountSealed`, the
number encrypted with `BANK_TRANSIT_KEY` (32 random bytes, base64), which only this portal and HR hold; `deploy.sh`
creates it. The portal does not start without it; `PORTAL_DEV=1` uses a development key.

## Extension API (`server/`, under `/api/o/{org}`)

| Route | What it does |
| --- | --- |
| `GET me` | My record, manager, balances, work rules, leave types and number of reports |
| `GET me/home` | The home page: balances, latest payslip, this month's targets, coming leave, next holiday, notices and what waits |
| `PUT me/contact` | Update my contact details. The emergency contact is a name, relation and phone; HR gets them as one line. With `version`, a stale form answers 409. |
| `PUT me/about` | My photo (a data URL, at most 100 KB), bio and links; what is left out stays. HR hears `employee.about-me.updated` |
| `GET me/directory` | Everyone who works here: name, work email, job, department, team, manager, place, bio and links; no phone, address or pay |
| `GET me/people/{email}/photo` | A colleague's photo |
| `GET`, `PUT me/notices/settings` | Which kinds of notices come by the bell and by email. Notices about the bank account always come |
| `GET me/notices` | My notices and how many are unread; the bell in the header of every page shows them |
| `GET me/payslips/{id}/pdf` | My payslip as a PDF, never cached, with the organization's logo, HR's address and contact from its settings, and the last characters of my tax ID and social security number. Somebody else's is 404, also for owners; 422 when a name has letters the PDF cannot print (Print works then) |
| `POST me/notices/read`, `POST me/notices/{id}/read` | Mark all or one as read |
| `POST me/leave/preview` | The working days a request would take, what is left after it and why it would be refused |
| `POST me/leave` | Apply for leave |
| `POST me/leave/{id}/cancel` | Cancel my leave |
| `GET employee/screens/{home\|attendance\|attendance/{month}\|leave\|pay}` | The screens of the employee app as server-driven UI; their buttons call the routes here. `pay` opens each payslip's PDF (`me/payslips/{id}/pdf`) |
| `GET employee/screens/requests`, `requests/{team\|expense\|bank\|help}/{id}` | In the app: my requests of every kind with their state; one of them with its answers, its file and "Take it back" while it is open. A help ticket has its conversation: answer, tell the whole desk, close, open again. Somebody else's is 404, for owners too |
| `GET employee/screens/requests/new/{team\|team/{type}\|expense\|bank\|help}` | In the app: the form of each kind, with a photo of the bill or the bank's proof. They send to `m/requests`, `m/expense-claims`, `me/bank-changes` and `me/tickets`, as the pages do; `team/attendance` asks for a corrected day |
| `GET me/pay` | My salary structure: the one of now, a later one and those before. Nobody else's, an owner's included |
| `GET me/records/{module}` | My own records of an owned module |
| `GET me/team` | The people who report to me and their leave |
| `POST me/team/leave/{id}/decision` | A manager's answer (`approved` or `declined` with a `note`) on a report's pending leave. HR has the last word. |
| `GET me/calendar` | Team calendar of a `month`: holidays, leave, my pay days (paid, dated by a payslip, or expected from HR's pay calendar) and the days my targets are due |
| `POST me/goals/{id}/progress` | How far I am (`progress`, `note`), or that I reached it (`done`) |
| `POST me/reviews/{id}/self` | My part of a review; it can be sent again until the manager finishes it |
| `POST me/trainings/{id}/status` | Started or finished, with a link to the certificate |
| `GET me/documents/{id}/file` | Opens the file in HR with a grant of five minutes |
| `GET me/attendance`, `POST me/attendance` | A `month` of my days; mark today (409 when HR already did) |
| `GET me/checklists`, `POST me/checklists/{id}/steps/{key}` | My checklists, what I do for my team, my last day and what to give back; tick a step |
| `GET me/announcements` | The news for me, pinned ones first, with its category and the last day it shows (`until`); news past its last day is gone from the page and tells nobody |
| `POST me/requests/{id}/withdraw` | Take back a request that is not closed |
| `GET`, `POST me/tickets` | My help tickets and those I handle; ask for help (`TKT-00001`, per organization) |
| `GET me/tickets/{id}`, `GET me/tickets/{id}/files/{file}` | A ticket with its conversation; one of its files. The desk's notes are only for who handles it |
| `POST me/tickets/{id}/replies` | Answer, or add a note for the desk (`internal`). The first answer takes an open ticket; a new question opens a resolved one |
| `POST me/tickets/{id}/status`, `handler`, `escalate` | Set the status (who asked may close and open again); give it to a colleague or back; tell the whole desk that it cannot wait |
| `GET me/policies`, `GET me/policies/{id}` | Policies (those that wait for me first) and papers to sign; one policy with its wording |
| `POST me/policies/{id}/accept` | Accept the wording I read (`contentHash`) with my name; 409 when it changed meanwhile |
| `GET me/papers/{id}` | A document or contract I am asked to sign, or got only to read (status `to-read`): wording, facts, who signs, and my answer while it travels |
| `POST me/papers/{id}/sign`, `decline` | Sign the wording I read (`fingerprint`, `signedName`, `designation`, `initials`, `agree`), or say why not (`reason`); 409 when it changed or was answered |
| `GET me/tracked` | My tracked hours of a `month`, by day, what was expected and, when the Time Tracker has a rate for me, what they earned |
| `GET me/team/overview` | A manager's page: people with today's attendance and leave, goals, trainings and reviews of the own reports, and what waits |
| `POST me/team/requests/{id}/decision` | A manager's answer on a request; whoever runs the desk has the last word |
| `POST me/team/expenses/{id}/decision` | A manager's answer on an expense claim that Finance has not decided; Finance reads it and has the last word. A change of the claim asks for a new answer |
| `GET me/team/expenses/{id}/bill` | The uploaded receipt of such a claim, for the manager who answers it |
| `POST me/team/goals/{id}/note`, `POST me/team/reviews/{id}` | A note on a report's goal; finish their review (`rating`, `score`, `assessment`, `actionPlan`) |
| `GET`, `POST me/delegations`, `POST me/delegations/{id}/end` | Hand over approvals to a colleague, and end it |
| `POST me/targets/{id}/submit` | Report on a target, or correct the report until HR reviews it |
| `POST me/bank-changes` | Ask HR to change my bank details, one request at a time |
| `POST me/bank-changes/{id}/withdraw` | Take back a change HR has not decided |
| `POST me/expense-claims/{id}/withdraw` | Take back a claim Finance has not decided |
| `GET`, `POST me/meetings` | My meetings a note taker joined (`?kind=standup` for standups), the note takers I asked for with the Note Taker's answer, the action items given to me, and the people I may send one for (me, my reports). `POST` asks for a note taker (`title`, `meetUrl`, `consent`, optional `scheduledAt`, `language`, `use`, `about`); 409 when one was sent to that meeting and time already |
| `GET me/meetings/{id}` | One meeting with its notes, the action items (`mine`, `canTick`) and, for a standup, yesterday, today and blockers. 404 when it is not mine, about me or about a report |
| `POST me/meetings/{id}/items/{index}` | Tick an action item given to me (or in a meeting I sent), or take the tick back (`done`); 409 when the notes changed meanwhile |

A policy waits for a person when Legal asked them to sign it, or when it must be accepted and its category is one HR chose in
its settings (`staffPolicies`). Who accepted a wording that only small corrections replaced since is not asked again. A consent form, and a policy Legal marked for HR only, is shown only to a person who was asked.

Documents and contracts are read and signed here when Legal sent the wording (`legal.papers-to-sign.snapshot`); the answer goes to
Legal, which closes the request or says why it could not take it (`legal.paper-signatures.refused`: the person gets a notice and
answers again). Without an answer from Legal in 15 minutes the person may try again. Papers without a wording here, such as a
file, are signed with the personal link in Legal's email. The wording is deleted when the request is declined, cancelled or over.

Leave checks:

- The leave type must be active, and offered in the country the person works in.
- Half days are allowed only where the type allows them.
- Backdating is limited.
- The request must not overlap other leave.
- The person must have enough balance.

Weekly offs and holidays are skipped: the person's own work days when HR set any, and only the holidays kept where they
work. One person's requests are saved one at a time, so two quick ones cannot take the same
day.

"Today" is the day in HR's time zone (`work-rules.timeZone`, from `hr.settings`), else the day in the time zone of Admin's app settings (`records.today(org)`),
and the UTC day until there is one.

PAN and UAN arrive from HR and are kept as their last four characters (`profiles.panMasked`, `uanMasked`).

## Standing in for a manager

While a hand-over runs, the colleague answers leave, requests and checklist steps of the manager's reports, beside the
manager. Goals, trainings and reviews stay with the person's own manager. Nobody answers on their own leave or request.

## Other reminders

Every hour, once for each thing and day: trainings and reviews that are due, records on file that end within 30 days,
checklist steps that are due, the end of a probation within 14 days (to the manager), and new announcements.

## Target reminders

Every hour the portal looks for targets without a report and writes one notice a day for each, from
`targetRemindBefore` days before the due day to `targetRemindAfter` days after it. A target without a due date is due at
the end of its month. HR sets the days and the switch in its settings. The same targets are on the home page
(`targetsDue`).

## Notices

A notice is written for the employee when HR decides on leave or a bank change, releases a payslip, sets or reviews a
target, when a salary is paid, and when Finance decides on or pays a claim. The manager and the organization's owners and admins are told about
leave that is asked for or cancelled; owners and admins also about bank changes, a manager's answer, and a payroll run that
was drafted by itself, came back from Finance or is paid in full. Texts never carry an
amount or an account number. An event that arrives twice tells once (`_notice_keys`).

Notices about requests, help tickets, policies and papers, growth (goals, trainings, reviews), records on file, checklists and announcements show in the bell
only: their `channel` is `none`, because Communications does not email those kinds yet.

HR's own notices (`hr.notices.created`) come to the people they name, a workflow's "Tell the team" step with **In the app** on (`workflows.notices.created`, one per colleague) puts a notice on the bell, an approved exit tells the person, and a finished
checklist tells the owners and admins. Each person chooses on the Notices page which kinds come, and how.

Every other notice has `channel: email`, `status: queued`, `to`, `subject` and `body`, and Communications
emails it when it hears `employee.notices.created`.

## Meetings and standups

The Note Taker is the AI portal's. This portal asks it to join a Google Meet (`employee.meeting-requests.created`: `title`, `meetUrl`, `scheduledAt`, `language`, `use`, `consent`, `requestedBy` and a `link` to the person's profile) and keeps its own copy of what the AI portal says back: `ai.meetings.created`, `.updated` and `.deleted` (`_meetings`; only those linked to a profile of this portal are kept, and one that moves away is forgotten), `ai.meeting-notes.created` (summary, decisions, action items, follow-ups, blockers) and `ai.meeting-requests.answered` (`_meeting_requests`: waiting, booked or not booked with the reason). It never reads the AI portal's data; a link opens the whole meeting at `{ai url}/o/{org}/notetaker?meeting={id}`.

A meeting is seen by who sent the note taker, by the employee it is about, and by that employee's manager. Nobody else sees it, owners and admins included. An action item is given to a person by name (as said: email, first name or full name); the person it is given to, or who sent the note taker, ticks it. A tick stays through a new version of the notes. The standup (`use` `standup`) reads yesterday from the notes (done items, else the summary), today from the items still open for the person, and blockers. Ticks stay in this portal.

## Events other portals can use

| Event | What it means |
| --- | --- |
| `employee.leave-requests.updated` with `managerDecision` changed | The manager answered; HR does not show it yet |
| `employee.bank-changes.updated` with `status` `withdrawn` | The person took the change back; HR does not close its copy yet |
| `employee.goals.updated`, `employee.trainings.updated` with a new `progressAt` | The person reported; HR's record follows |
| `employee.reviews.updated` with a new `selfAt` or `managerAt` | The self-assessment or the manager's part; HR's record follows |
| `employee.checklists.updated` with `tick` | A step was ticked; HR decides whether it stands and answers with the checklist |
| `employee.attendance.created`, `.updated` with `markedFrom` `employee` | The person marked today |
| `employee.about-me.updated` | The person changed their photo, bio or links; HR's record follows |
| `employee.policy-acceptances.created` | A policy was accepted: `employee`, `policy`, `revision`, `contentHash`, `signedName`, `acceptedAt`. HR closes its request, and Legal records the acceptance |
| `employee.paper-signatures.created` | A person signed or declined a paper: `request`, `employee`, `action`, `fingerprint`, with `signedName`, `designation`, `initials`, `agree` or a `reason`. Legal answers |
| `employee.expense-claims.updated` with `status` `withdrawn` | The person took the claim back; Finance only sees the note yet |
| `employee.meeting-requests.created` | A person asked for a note taker: `id`, `title`, `values` (`title`, `meetUrl`, `scheduledAt`, `language`, `use`, `consent`, `requestedBy`, `link`). The AI portal answers with `ai.meeting-requests.answered` |

## MCP tools

Every tool acts for the signed-in person (the operator's token is refused) and leaves out salaries, bank accounts and
contact details: `get_my_home`, `list_my_leave`, `preview_my_leave`, `apply_for_leave`, `cancel_my_leave`,
`list_team_leave`, `decide_team_leave`, `get_my_calendar`, `list_my_targets`, `report_my_target`,
`list_my_expense_claims`, `file_expense_claim`, `withdraw_expense_claim`, `list_my_payslips`, `list_my_notices`,
`mark_notices_read`, `withdraw_bank_change`, `list_my_goals`, `report_my_goal`, `report_my_training`,
`send_my_self_assessment`, `list_my_records`, `list_announcements`, `get_my_attendance`, `mark_my_attendance`,
`list_my_checklists`, `tick_my_step`, `list_my_requests`, `send_request`, `withdraw_my_request`, `get_my_team`,
`decide_team_request`, `decide_team_expense`, `finish_team_review`, `note_team_goal`, `list_my_hand_overs`, `hand_over_approvals`,
`end_hand_over`, `list_colleagues`, `get_my_work_arrangement`, `change_my_bio`, `get_my_notice_settings`,
`change_my_notice_settings`, `list_my_help_tickets`, `get_help_ticket`, `open_help_ticket`, `answer_help_ticket`,
`set_help_ticket_status`, `give_help_ticket`, `escalate_help_ticket`, `list_my_policies`, `read_policy`, `accept_policy`,
`read_paper`, `get_my_tracked_hours`, `list_my_meetings`, `list_my_standups`, `get_my_meeting`, `send_note_taker` and `tick_meeting_action`. Papers are signed only by the person in the web app. Cancelling, withdrawing, handing over, escalating, accepting a policy, a manager's answer and sending a note taker need
`confirm: true`.

## Web (`web/src`)

Custom pages:

- home (the overview: to do, announcements, leave, pay, targets, notices), with cards each person can arrange; owners and admins also see the organization's numbers
- notices, and which ones reach me (`?selectedtab=settings`)
- people (the directory; `?person=` opens someone, `?department=` and `?team=` filter)
- announcements
- attendance (mark today, the month as a calendar; `?month=2026-11` opens a month)
- documents and benefits (also equipment)
- joining and leaving (the checklists, and how far my exit is)
- goals, reviews and trainings
- meetings and standups (`?meeting=` opens one; `?selectedtab=standups`): send a note taker, the answer, the notes and the ticks
- my team (what to answer, who is here, goals and trainings, reviews)
- hand over approvals
- requests (mine with the answers; everyone's for owners and admins)
- help desk (my tickets, and those to answer; `?ticket=` opens the conversation)
- my record (with how I work, my photo, bio and links, and what waits for my name)
- policies and papers to sign (`?policy=` opens one to read and accept, `?paper=` one to sign or decline)
- tracked hours, against what was expected; `?month=2026-11` opens a month
- leave (mine and my team's)
- team calendar, with the month as a list; `?month=2026-11` opens a month
- targets
- payslips (each as a PDF or printed)
- salary (the structure HR agreed)
- bank change
- expenses (editable until Finance decides)

Each page has a Vitest file.

## Notes

- `expense-claims` now has a required `employee` email field (the owner), so older records without it need that field filled in.
- Finance has a new reaction, `employee.expense-claims.updated` with `submitted`, so a draft that is submitted later still reaches Finance.
