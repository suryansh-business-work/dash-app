# Legal portal

Documents and their versions, contracts and their obligations, templates, signatures by email, policies with acceptance logs, consent forms, requests to legal, grievances and the grievance officer, appeals, reported content, blocked accounts, compliance tasks, and risks, audits, findings, objectives and management reviews. The organization's own apps reach policies, reports and blocks with a key.

Where this page says owners and admins, a Legal manager counts too: a member with this portal whose role from Admin gives Manage in Legal.

## Modules (portal.json)

| Module | What it holds |
| --- | --- |
| documents | Legal documents: number (`DOC-000001`), type from a grouped list or any other, category, wording, active switch, signatories and signature images. Locked once signed. |
| document-versions | Each earlier wording of a document, with who replaced it. At most 50 per document. |
| contracts | Contracts: number (`CTR-000001`), counterparty, type, status, value, term, wording, signatures. Created as a draft when a CRM deal is won (reaction). |
| templates | Wording with `{{variables}}` a document or contract starts from. `{{today}}` and `{{organization}}` fill themselves. |
| paper-groups | Groups of papers handed out together, such as what everybody signs on joining: a unique name, a description and up to 30 documents, contracts and policies. |
| signature-requests | One person asked to sign a document or contract, or to accept a policy: their own link, what they did, when, how, from which address and browser, and the fingerprint of the wording they were shown. |
| legal-requests | What the business asks the legal team for (`REQ-000001`): kind, priority, who handles it, the answer, and the contract or document it became. |
| legal-settings | One record: the ways people may sign, days to answer, reminders, alert addresses, receipts, and which public pages are open. |
| policies | Policies and consent forms (category `consent`): slug, status, who can see them (`audience`: `public`, `staff` or `hr`), whether people must accept them, wording and its fingerprint (sha-256), its class (`classification`: `public`, `internal` or `confidential`, never confidential for everyone), who approved the wording by publishing it and when, its owner (`ownerEmail`), and the last change notice. `stillAccepted` lists the fingerprints that small corrections replaced: who accepted one of them has accepted the wording now. |
| policy-versions | Each earlier wording of a policy, kept with its own author and fingerprint. |
| acceptances | Who accepted which policy in which wording: one record per person, policy and fingerprint. |
| notices | Every email the portal sends (change notices, links to sign, reminders, receipts, alerts), queued for the Communications portal (its reaction on `legal.notices.created` makes an email; the reaction here on `communications.messages.updated` copies sent or failed, `sentAt` and `error` back). The text is private to AI apps and events because it can hold a person's link to sign, and is cleared once the email is sent. |
| grievances | Grievance tickets (`GRV-000001`): who raised them, how, the status and resolution. |
| grievance-officer | The one grievance officer the organization publishes. |
| appeals | Appeals (`APL-000001`) against an action taken on an account; accepted or denied once. |
| reports | Reported content (`RPT-000001`): what it said then, whose it is, who reported it and why, the verdict and the history (private). The reasons and the kinds of content are option lists the organization changes. |
| content-checks | Listing texts the automatic check warned about (what was found, who asked, whether the AI looked too). Written by the check only; a clear text is not kept. |
| blocked-accounts | Which account of the organization's app blocked which other, since when, and when it stopped. Written by the app with a key. |
| obligations | What a contract makes somebody do, by when and how often, with who is reminded and how many days before. |
| compliance | Compliance tasks by regulation and due date, with the same reminders. |
| risks | The risk register (`RSK-000001`): standard, owner, likelihood and impact (1 to 5) before and after the controls, the score and band the portal works out (low under 5, medium under 10, high under 15, critical), treatment, controls and the next review. |
| audits | The audit programme (`AUD-000001`): internal, external and supplier audits with scope, criteria, who audits whom, planned and done days, conclusion and evidence. Done needs a conclusion. |
| findings | Findings (`FND-000001`): major, minor, observation or opportunity, with the clause, the audit or risk they belong to, root cause, corrective action, owner, due day and evidence. It closes only with the note of somebody other than its owner who checked the fix (the portal stamps who and when); opening it again takes that check away. |
| objectives | What to reach for each standard: starting value, target, value now, how often it is measured and the plan. The percent reached works downwards too. |
| management-reviews | The minutes of a management review: day, who attended, what was looked at, decisions and the next one. |
| review-actions | What a management review asked somebody to do, by when, and when it was done. |

Pages: Documents, Contracts, Templates, Signature requests, Requests to legal, Policies, Consents, Acceptance log, Grievances, Grievance officer, Appeals, By type, Reported content, Content checks, Risk overview and Legal settings (with the keys of the apps) are custom pages (`web/src/`). Document history, policy history, emails sent, blocked accounts, obligations, compliance and the lists under Risks and audits use the generic module pages (`server/src/compliance.rs` checks and completes what is written there). `?open=<id>` in the address of Documents, Contracts, Templates, Policies, Requests and Reported content opens that record.

Who can see a published policy: one for everyone (`public`, also a policy without a choice) is on the public pages, in the apps
with a key and on the Client portal; one for all staff only on the Employee portal; one for HR only nowhere but here, except on the
Employee portal of a person who is asked to accept it. The Tracker offers no policy of HR as the text people agree to.

## Extension API (`server/`, under `/api/o/{org}/legal`)

| Route | What it does |
| --- | --- |
| `POST documents` | Create a document with the next number |
| `PUT documents/{id}` | Edit an unsigned document; a change of wording keeps the old one as a version |
| `DELETE delete/{documents, contracts, policies or templates}/{id}?version=` | Delete a record (soft). Any member an unsigned document or contract, only owners and admins a signed one, a published policy or a template. Acceptances of a deleted policy stay. |
| `GET {documents, contracts or policies}/{id}/pdf` | The PDF: number, facts, wording and, once signed, a page with every signature |
| `GET {documents, contracts or policies}/{id}/word` | The same as a Word file to go on working on, with any script; who signed stands in it, the pictures of the signatures do not |
| `PUT {documents or contracts}/{id}/attachment` | Attach, replace or take off the file people sign; not once somebody was asked |
| `POST documents/{id}/active` | Switch a document on or off |
| `POST documents/{id}/clone` | Copy a document ("Copy of …"), unsigned, without its history |
| `GET documents/{id}/versions` | Earlier wordings, newest first |
| `POST contracts`, `PUT contracts/{id}` | Create a contract with the next number; edit an unsigned one |
| `POST contracts/{id}/archive` | Archive a contract (signed ones too) |
| `POST sign/{documents or contracts}/{id}` | Sign as the signed-in person. Full name, designation, initials (at most 12) and an uploaded signature image are required; the date is the server's. Once nobody listed is left unsigned the record locks, and a draft contract becomes active. |
| `POST {documents, contracts or policies}/{id}/ask` | Ask people by email to sign, or (owners and admins) to accept a policy: `people`, `everyone`, `message`, `expiresInDays`, `readOnly`. With `readOnly` they get a document or contract only to read: status `to-read`, no signature, no reminder, no lock, a link for a year, until it is taken back with `cancel`. Otherwise the wording locks until they signed or signing is stopped. |
| `GET {…}/{id}/signing` | Who signs, every request with its evidence, and the ways allowed |
| `POST {…}/{id}/signing/stop` | Owners and admins: end every open request and drop the signatures of an unfinished signing |
| `POST {…}/{id}/share` | Email the signed PDF and a link to it, which works for a year, to up to 10 people |
| `GET paper-groups`, `POST paper-groups`, `PUT`, `DELETE paper-groups/{id}` | Read the groups and the papers that can be in one; owners, admins and people with a Manage role make, change and delete them |
| `POST paper-groups/{id}/hand` | The same people: ask one `person` (`name`, `email`, `designation`) for every paper of the group, with a `message`. Answers with the titles asked for and, for each one left out, why. |
| `POST signature-requests/{id}/remind`, `…/cancel` | Remind one person, or take them off |
| `POST templates`, `PUT templates/{id}` | Write or edit a template |
| `POST templates/{id}/use` | Make a document or contract from it; every variable needs a value (`values.<name>`) |
| `POST requests`, `PUT requests/{id}` | Ask legal for something; hand it to somebody, answer and close it (the person who asked is emailed) |
| `GET`, `PUT settings` | Read the settings; owners and admins change them |
| `POST policies`, `PUT policies/{id}` | Create a policy (slug from the title when none is given, unique); edit one, keeping the old wording as a version. A consent form needs a title of at most 160 characters and at least 20 characters of text. `notify: true` (owners and admins) queues a notice for everyone who accepted it. `smallFix: true` (owners and admins, a published policy) says that the new wording is only a small correction: nobody is asked to accept it again and its approval stays. |
| `GET policies/{id}/versions` | Every wording, newest first, numbered from 1 |
| `GET policies/{id}/reach` | How many people a change notice would reach |
| `POST policies/{id}/notify` | Owners and admins: queue a change notice, once per wording |
| `POST acceptances` | Record that someone accepted the current wording of published policies; the same wording again refreshes the record |
| `GET acceptances/{id}/detail` | The accepted wording, the policy's history, the person's other acceptances, what they still have to accept, and who else accepted the same wording |
| `GET risk-overview` | Any member: findings, risk reviews and review actions past their day, open risks by likelihood and impact before and after controls, audits by standard in the last year, and the last management review |
| `GET types` | How many documents and policies there are of each type, how many are signed or published, and the first hundred of each |
| `GET`, `PUT grievance-officer` | Read the officer; owners and admins publish it |
| `POST grievances` | Log a grievance (phone optional only when it came by email) |
| `POST grievances/{id}/status` | Owners and admins: change the status; closing stamps when and by whom |
| `POST appeals` | Log an appeal (a points deduction must be negative) |
| `POST content-check` `{ text, subject }` | Any member: the same check as the apps ask, for a text pasted on the Content checks page. |
| `POST appeals/{id}/decide` | Owners and admins: accept or deny, once; a denial needs a note |
| `POST reports` | Report content that reached the team. The same person and the same open content give the report that is there already. |
| `GET reports/{id}/detail` | The report, its history, the other reports about the same content, and how much of its owner's content is taken down |
| `POST reports/{id}/review` | Take an open report into review or put it back (`looking`), or add a `note` |
| `POST reports/{id}/verdict` | Owners and admins: `take-down` or `keep`. It answers every report about the same content, emails the reporters and the owner when asked to, and may be changed later. |
| `POST reports/{id}/mail` | Owners and admins: write to the reporter or the owner; the history keeps it |
| `GET`, `POST api-keys`, `DELETE api-keys/{id}` | Owners and admins: the keys of the organization's apps (at most 20). A key is shown once, when it is made. |

Every module but `obligations`, `compliance` and those of Risks and audits is `"writes": "extension"`: the generic records API and MCP refuse to create, change,
delete or restore its records (403), so the signing lock, numbering, versions, acceptances once per wording and
appeals decided once cannot be bypassed. Only the routes above (and the reactions) write them; the generic module
pages for document history, policy history and notices are read-only.

A verdict does not touch the content itself: the portal or app that keeps it takes it down or puts it back when it hears `legal.reports.updated` with `status` `taken-down` or `dismissed`, or asks for the verdicts with a key.

Numbers are never reused: the next one counts from the highest ever handed out, deleted records included.

## Pages without sign-in

`web/src/PublicApp.tsx` opens these instead of the portal:

- `/s/<token>`: the emailed link. A person reads the wording, the file and the PDF, then signs (drawn, typed or uploaded), accepts, or says no and why. The link of a signed copy shows the copy. Answers go to `POST /api/signing/{token}`; `GET /api/signing/{token}/pdf` and `/file` give the papers. The server refuses an answer to a wording that has changed since the page was opened.
- `/p/<org>`: the organization's published policies (`/policies/<slug>`, old slugs go on working), its grievance officer, and the forms `/grievance`, `/appeal`, `/request` and `/report` (of content). Everything is closed until Legal settings opens it. Its API can be called from the organization's own website or app:

| Route | What it does |
| --- | --- |
| `GET /api/public/legal/{org}` | Policies for everyone (never consent forms), officer, open forms, kinds of request, and the reasons and kinds of content of the report form |
| `GET /api/public/legal/{org}/policies/{slug}`, `…/pdf` | One policy, and its PDF |
| `POST /api/public/legal/{org}/forms/{grievance, appeal, request or report}` | Send a form; answers `{ reference }`. 5 a minute per address; a filled-in `website` field is a robot and is dropped. |

## For the organization's own apps

`/api/legal/v1` answers the server of an app that sends a key made in Legal settings (`Authorization: Bearer lgk_…` or `x-api-key`). A key opens only what it was made for; the keys of a suspended organization do not work. At most 300 calls a minute from one address and 6,000 for one organization.

| Route | What it does |
| --- | --- |
| `POST policies/pending` `{ email }` | The published policies that person still has to accept, in order, with their wording and `contentHash`; `acceptedBefore` when only the wording is new. Show them before the app goes on. |
| `POST policies/accept` `{ email, name, policies: [{ id, contentHash }], method, surface }` | Write down that they accepted those wordings, and what is still left. 409 when a wording changed while they read it: ask for the pending ones again. |
| `GET reports/reasons` | The reasons and the kinds of content to offer |
| `POST reports` | Report content: `contentKind`, `contentId` or `contentUrl`, `contentText`, `contentImage`, `owner…`, `reporter…`, `reason`, `details`; answers `{ reference }` |
| `GET reports/verdicts?after=` | What was decided since `after` (the `next` of the last answer), at most once a verdict and content |
| `POST content/check` `{ text, subject }` | Check the text of a listing before it is published (a key that opens `reports`). Answers `{ ok, decision, flags: [{ kind, found, message }], ai: { state } }`: `kind` is `phone`, `email`, `link`, `payment` (a way to pay outside the platform), `word` or `ai`. It is a warning, not a ban: the app shows it to the person who writes the listing. A text with findings is kept in Content checks. |
| `POST blocks` `{ action, blockerId, blockedId, … }` | Write down that one account blocked or unblocked another |

## Emails and reminders

Emails leave through `notices`. A schedule goes over each organization every hour and says everything once: it reminds people who have not signed (at most five times), ends requests whose time is up, warns before a contract ends and before an obligation or a compliance task is due, and expires a contract past its end that does not renew by itself. A risk review, a finding's corrective action or a management review action past its day is told to its owner and to the alert addresses, once for each due day. The next review of a published policy is told to both two weeks before the day and once it passed. Where a record names nobody the alert addresses are told. A repeating obligation or compliance task that is done gets its next one. New grievances, appeals, requests and reports of content alert them at once (a report only the first time its content is reported), and the person gets a receipt and an email for every change of status.

A support ticket in the category `grievance` opens a grievance here by itself, also when an agent moves it there later: one per ticket, with the ticket number as its reference. A ticket without an email stays with Support.

Papers HR wants its people to sign (`hr.legal-assignments.created`: `kind` document, contract or policy, `paper` (its id here), `signerName`, `signerEmail`, `designation`, `message`, `readOnly` for a paper that is only to read) become signature requests like any other, once each (`server/src/from_hr.rs`). HR follows `legal.signature-requests.created` and `.updated`, whose `source` is `hr.legal-assignments:<id>`. What cannot be asked (no such paper in the organization, no longer in use, signed, not published, already asked) is answered with `legal.signature-requests.refused`: HR's own id, status `cancelled` and the reason in `declineReason`; no record is made. `hr.legal-assignments.updated` with the status `cancelled` or `withdrawn`, or `.deleted`, takes a request back unless it was answered.

## What people do in the Employee portal

Only events whose source is `employee` (or `tracker`, for its own event below) count, each in its own organization (`server/src/from_employee.rs`).

**Policies.** `employee.policy-acceptances.created` `{ employee, policy, contentHash, signedName, acceptedAt }` becomes an acceptance (method `account`, `consent` for a consent form; surface `portal`), once per person and wording, with the same receipt as here. It counts for the wording that was read, also when the policy changed a moment before; a wording the policy never had is ignored. The request the person was sent for the wording in force is closed as signed.

The Tracker can use a published policy as what people agree to before their time is recorded. `tracker.policy-acceptances.created`, with the same values, is kept in the same way, with `Time Tracker` as the browser on the proof. Somebody who accepted that wording in both places has one acceptance.

**Documents and contracts.** When one of the organization's members is asked to sign one, Employee gets its wording: `legal.papers-to-sign.snapshot`, whose id is the signature request's, with `{ signerEmail, signerName, designation, paper: { kind, title, number, facts, content, fingerprint, signatures } }`. The wording cannot change while somebody is asked; who has a paper only to read (status `to-read`) gets each new wording. How the request goes on is told by `legal.signature-requests.updated`. A paper whose wording is in a file is not sent, and none is while typed signatures are off: those are signed with the link in the email.

Employee answers with `employee.paper-signatures.created`:

| Value | |
| --- | --- |
| `request`, `employee` | The id of the request, and the email of the signed-in person: it must be who was asked |
| `action` | `sign`, or `decline` with a `reason` (at most 1000 characters) |
| `fingerprint` | The one of the paper that was shown |
| `signedName`, `designation`, `initials` | The typed name is the signature; all three are needed |
| `agree` | `true`: the box "I have read this and agree to sign it electronically" |

Signed or declined, it is the same as by the link, with `Employee portal` as the browser on the proof. What cannot be taken is answered with `legal.paper-signatures.refused`: `{ request, employee, status: "refused", reason }`, with `employee.paper-signatures:<id>` as its `source`.

## Portals that start later

A portal that starts (`platform.snapshot.requested`) hears again what it keeps of Legal (`server/src/snapshots.rs`): HR `legal.{documents,contracts,policies,signature-requests,paper-groups}.snapshot`, Employee `legal.{policies,signature-requests,acceptances,papers-to-sign}.snapshot` (the acceptances of members only), Tracker `legal.policies.snapshot`. The data is that of the `.updated` event. The id of the event names the record and its version, so what was heard before is skipped.

When the Tech portal finishes deleting somebody's account (`tech.deletion-requests.updated`, status `completed`), their acceptances say since when the account is gone; they are kept as evidence.

## MCP tools

Reading the modules works through the generic tools. Besides them: `create_document`, `edit_document`, `copy_document`, `create_contract`, `edit_contract`, `archive_contract`, `delete_legal_record`, `template_variables`, `save_template`, `use_template`, `create_policy`, `edit_policy`, `tell_policy_change`, `signing_status`, `ask_signatures`, `remind_signer`, `cancel_signature_request`, `stop_signing`, `send_signed_copy`, `record_acceptance`, `log_grievance`, `set_grievance_status`, `log_appeal`, `decide_appeal`, `log_legal_request`, `update_legal_request`, `check_listing_text`, `content_report`, `report_content`, `review_content_report`, `decide_content_report`, `write_about_content_report`, `count_legal_types`, `legal_api_keys`, `revoke_legal_api_key`, `legal_settings` and `save_legal_settings`. Whatever emails somebody, deletes, or decides asks for a confirmation first. Nobody can sign through MCP, and keys are made only on the settings page, so that no chat ever holds one.

## Known gaps

- The PDF (the engine's writer, `portal_engine::pdf`) writes Latin letters only; for other scripts use Print.
- A signed copy goes out as an attached PDF and a link. The PDF is left out when it is over 5 MB or has letters the PDF writer lacks; an attached file of the paper is only linked. Requests to sign are always links.
- A wording holds at most 100,000 characters, tags included; put a longer one in an attached file.
- Accepting an appeal tells the other portals by the event of the appeal (`legal.appeals.updated`: `status`, `appealNo`, `account`, `accountType`, `action`, `points`, `subject`, `decidedBy`); the Admin portal lifts a points deduction its own health list quotes by its number. Other actions (a suspension, a removal) are held by no portal that listens yet.
- The check of listing text finds what is written: it does not read pictures, and a number hidden in a riddle is for the AI second look, which the organization switches on in Legal settings. Apps must ask before they publish; portals do not ask on their own yet.

## Tests

- `server/src/content_check.rs` (the rules: phones, addresses, links, ways to pay, words) and `tests/check.rs` (apps with a key, the team, the organization's own words and sites, the AI second look, MCP, and the event of a decided appeal).
- `server/src/rules.rs`: unit tests for every rule (numbers, fingerprints, slugs, signatures, policy history, acceptances, grievances, appeals).
- `server/src/tests.rs`, `tests/flows.rs` (signing, templates, requests, reminders, MCP), `tests/from_hr.rs` and `tests/from_employee.rs` (what those portals ask and tell), `tests/compliance.rs` (risks, audits, findings, objectives, reviews), `tests/policies.rs` (class, approval, small corrections, reviews), `tests/content.rs` (reports, keys, the API for apps, blocks, types) and `tests/public.rs` (pages without sign-in): the routes end to end against MongoDB (`TEST_MONGODB_URI`).
- `web/src/*.test.tsx`: every custom page (`npx vitest run --root portals/legal/web` from `core/platform`).
