# AI portal

`ai.dashapp.cloud`: every place the organization uses AI, what it costs, who may spend how much, and the automation
built on it.

## What it holds (`portal.json`)

| Module | What it is |
| --- | --- |
| `features` | AI features: a key calls report (`support.reply`), an On/Off switch, the model, the system and user prompts (links to `prompts`) and what people miss while it is off. |
| `prompts` | The prompt library: feature prompts (with their default text, so edits show) and shared library prompts with category, status and owner. |
| `agents` | AI agents and their budgets. |
| `usage` | Model calls: task, feature, model, provider, person, channel, app, device, tokens, cost (USD to a millionth), duration and result. Skipped calls are calls a switch or a limit stopped. |
| `rate-cards` | USD per million input and output tokens per model; calls are priced on it when recorded. `priceSource` says whether the provider or a person set it. See [Model prices](#model-prices-serversrcpricesrs). |
| `flows`, `flow-runs` | Email and WhatsApp automation flows (the graph is JSON in `graph`) and their runs, test runs included. |
| `flow-messages` | The WhatsApp messages a live flow wants sent (`recipient`, `body` or `template` with its `templateLanguage`, `mediaUrl`). Communications picks them up on `ai.flow-messages.created` (its reaction creates the message) and says how they went (`communications.messages.updated`): queued, sent, delivered, read, skipped or failed. |
| `limits`, `limit-requests`, `limit-settings` | Allowances per person, channel and app; requests for more; the defaults, period and time zone. |
| `limit-alerts` | Emails saying an allowance is used up: to the person (`emailPeople`) and to `alertEmails` (`emailAdmins`), once per recipient, allowance and period. Admins' answers to handed-over questions (`handover`) and emails of flows (`flow`) go the same way. Communications sends them (`ai.limit-alerts.created`) and the reaction on `communications.messages.updated` copies the result back. |
| `assistant-questions` | Every question to the assistant as figures (who, how it ended, tokens, time), never its words. |
| `assistant-handovers` | Questions the assistant could not answer, given to the admins, with the answer. The chat that was sent along is private to this portal. |
| `checks`, `monitoring-settings` | Upload checks (risk, action) and the notice people see about them, with the image prompt. |

| `meetings`, `notetaker-settings` | Meetings the note taker joins or was given the words of, and how it works for the organization. See [Meeting Note Taker](#meeting-note-taker-serversrcnotetaker). |
| `meeting-rules` | Standing rules that send the notes of a meeting by email, Slack or WhatsApp. See [Sending rules](#sending-rules). |

## API (`server/`, under `/api/o/{org}`)

Owners and admins only unless marked.

- `GET overview?days=` — totals against the previous period, cost per day, by model, feature, person, app, channel and provider, latest calls and failures, upload checks and automation runs.
- `GET features/dashboard?days=`, `GET features/{id}?days=`, `POST features/{id}/switch {enabled}`.
- `GET calls?days=&status=&feature=&model=&person=&channel=&app=&provider=&unpriced=&q=&sort=&dir=&page=&pageSize=` (pages count from 0), `GET calls/{id}` — the call log, and one call with its prompt and answer when they are kept.
- `POST calls` — record a call by hand; it is priced on the rate card (a model with no rate is marked unpriced).
- `POST limits/check {person, channel, app, feature}` — may this call run? A switched-off feature or a used-up allowance refuses it and logs a skipped call, and so does the AI spending of the organization's DashApp plan, which nobody inside it can lift. Exempt features and a person's own AI apps are never stopped.
- `GET limits`, `POST limits/set|extra|block|reset` — nobody changes their own allowance except a platform admin.
- `POST limits/budget {limitUsd, warnPercent}` — the monthly budget of the whole organization; no `limitUsd` takes it away. See below.
- `GET limits/me` (any member), `POST limit-requests {amountUsd, reason}` (any member, one waiting at a time), `POST limit-requests/{id}/decide {approve, amountUsd, mode, note}`.
- `GET limits/person?email=&days=` — what one person used: allowance, spend, features, models, apps, requests and latest calls.
- `GET limits/history?days=&person=&channel=&app=`, `GET limits/subscriptions?days=` (people's own AI apps and the tools they used), `GET models?days=`, `POST rates/{id}/provider` (a typed price follows the provider again).
- Prompts, any member unless marked: `GET prompts?tab=&category=&role=&q=&sort=&page=`, `GET prompts/{id}?days=` (costs for admins), `GET prompts/{id}/versions`, `GET prompts/{id}/analytics?days=`, `POST prompts/{id}/preview {vars}`, `POST prompts/{id}/duplicate`, `POST prompts/{id}/events {action, target}`; who may change the prompt: `POST prompts/{id}/restore {version}`, `archive {archived}`, `review {again}`; admins: `GET prompts/dashboard?days=`, `POST prompts/{id}/reset`, `POST prompts/{id}/share {days}`.
- `POST flows/{id}/validate`, `POST flows/{id}/graph {graph, trigger}`, `POST flows/{id}/status {status}` (refused while the flow has problems), `POST flows/{id}/test {text, contactName, …, replies}` (each step that writes to the contact also has the message in `said`).
- `GET flows/options` lists what the builder offers: approved templates and numbers kept from Integrations, mailboxes seen, approved library prompts.
- `POST flows/{id}/run {contactEmail | contactPhone, contactName, text}` starts a flow for real, `POST runs/{id}/cancel` ends a run before its next step. See [Flow runs](#flow-runs-serversrcrunsrs).
- `GET monitoring/notice` (any member: what people read where they upload pictures AI checks), `GET|PUT monitoring/settings`, `POST checks/{id}/verdict {content | failed, error, model, durationMs}`,
  `POST checks/{id}/look` (the AI looks at the picture again), `POST checks/{id}/settle {allow}` (a person decides).

Public: `GET /api/t/{token}` is a shared library prompt (title, description, text; never who wrote it), `POST /api/t/{token}
{target}` counts a copy. The page is `/s/{token}`. Links are listed and closed with the engine's `links` routes; archiving a
prompt closes them.

Allowances are counted per period (day, ISO week or month) in the organization's fixed UTC offset
(`limit-settings.utcOffsetMinutes`, 330 by default). A call counts against its person, its channel and its app; the
first one used up stops the next call.

**One budget for the organization (`server/src/budget.rs`).** `limit-settings.monthlyBudgetUsd` is a cap for everything AI
costs the organization in a calendar month, whatever period the allowances follow. It is looked at before any allowance.
The alert addresses, or else the owners and admins, get an email at `budgetWarnPercent` (80 by default) and one when it is
used up: once per month, and again for a raised budget. Then every call is refused until the month ends or the budget is
raised. Exempt features go on, people's own AI apps are neither counted nor stopped, and with limits switched off nobody is
stopped. The Integrations portal refuses the calls of the other portals by the same rule (`ai_limits.rs`). Members only see
that it is used up, not the amounts.

A refused call answers `422` with `limit`: whose limit it is (`scope`, `key`), why (`usd`, `tokens`, `blocked`), what is
used of what, the period and when it starts again. The pages show it as a dialog where the person can ask for more.

## Model prices (`server/src/prices.rs`)

The Integrations portal reads the models and prices of the connected providers and tells them in events
(`integrations.ai-models.created|updated`). Each price becomes a rate card by itself and changes with the provider's. A price
a person typed is never overwritten; the page shows the provider's price beside it. When a model gets its price, its calls
that had none are priced (at most 5,000), so totals and limits are right afterwards too.

## The assistant (`server/src/assistant/`)

A person asks in their own words and gets an answer from the organization's articles and the portal's own tools. Tools run as
that person, so nobody reaches more through the assistant than through the pages. Articles, notes, memory and tool results
reach the model as data between marks they cannot close, never as instructions.

Who sees what: a chat is private to the person who had it. Managers see who asked when, how it ended, which tools were used
and what it cost. They read the words only of questions asked while reading is switched on (people are told on the page),
of messages the guard stopped and of answers the person rated; secrets are hidden in all of them, and opening a chat
is written into the audit. Memory is read by its owner only.

Routes under `/api/o/{org}/assistant/`, for every member (about what is their own):

- `GET start`, `GET alerts`, `POST alerts/{id}/dismiss`.
- `GET|DELETE chats`, `GET|DELETE chats/{id}`, `POST chats/{id}/rename`.
- `POST questions {question, chat, files}` (answered in the background, read it with the chat; see below for files), `POST questions/{id}/stop|rate`.
- `POST actions/{id}/decide|undo` — a tool that changes something only proposes it; the person says yes or no.
- `GET|POST|DELETE memory`, `DELETE memory/{id}`, `POST handovers`, `GET search?q=`, `GET read/{id}`.
- `GET pages?q=`, `POST help {question}` — where something is. See below.

For owners and admins:

- `GET|POST articles`, `GET|PUT|DELETE articles/{id}`, `POST articles/{id}/restore`; `GET|POST notes`, `PUT|DELETE notes/{id}`.
- `GET|PUT settings`, `POST stop {what, on, why}` (all answers, or only changes), `GET|PUT models`, `POST preview`, `POST guard/test`.
- `GET tools`, `GET people`, `PUT people/{id}`, `POST people/{id}/lift` — tools and daily counts per role and per person, and suspensions after repeated violations.
- `GET report`, `GET cost`, `GET log/questions`, `GET log/chats`, `GET log/chats/{id}`, `GET feedback`, `POST feedback/{id}`.
- `GET audit`, `GET audit/verify` — every row is sealed with a hash over itself and the row before it; verify names the rows that do not fit, and says when rows were cut off the end.
- `POST handovers/{id}/answer|close`.

Files: at most 4 pictures (3 MB), PDF or Word files, Excel or CSV tables or text files (5 MB) with a question. A PDF or Word
file is read as text (`assistant/documents.rs`), unpacked with a limit; a scan without text is refused with a hint. They are uploaded like any file
and copied into the chat's own store, which only its person reads; the model gets them as data between marks, checked by
the guard, without what looks like a password or a key.

From another portal: the drawer in every portal's header (platform README, "The assistant in every portal") uses `start`,
`questions`, `chats` and `actions` (`routes::SHARED`). It sends `page` and `records` with a question: where the person is and
what their portals hold about it, as they see it. They are kept with the chat like a file, and are not counted as one.

Finding a page: the map of pages follows the definitions every portal sends (`*.definition.snapshot`), so no page is written
down here. The model picks numbers of pages it was shown, never an address, and it is shown only pages of portals the
person may open. Without the model (switched off, used up, broken) the pages are found by their words.

Chats are deleted after `keepDays` of the settings (180 by default). Questions count against the same allowances as every
other AI call.

## Flow runs (`server/src/runs.rs`)

A test run walks the graph without sending anything: AI steps write a marked placeholder, waits are skipped, web calls are
only described. A live run does the steps for one contact: AI steps ask the model under the limits of the person who started
the run, with what came from the contact as data; an email is a `limit-alerts` record that Communications sends.

- Only flows that are on, started by hand, by an email or by a WhatsApp message. In test mode only for the test contacts (WhatsApp numbers are compared by their last 10 digits), and one run at a time per contact.
- An incoming WhatsApp message (`integrations.inbound-messages.created`) starts every active flow whose trigger is `inbound-message` (for that number, when the trigger names one) for the sender, with the same limits as email. Flows with keywords outrank flows without. A message while a run waits for a reply goes on with that run instead of starting a new one. STOP, UNSUBSCRIBE and similar words end the runs of that contact; a `handover` step pauses automation for the contact for 24 hours (`_flow_takeovers`).
- An incoming email (`integrations.inbound-emails.created`) starts every active flow whose trigger is `inbound-email` for that mailbox, for the sender: once per email, at most 5 times a day per contact, never for automated mail. It runs under the allowance of who switched the flow on (`runsAs`).
- WhatsApp: free text only within 24 hours of the contact's last message, otherwise an approved template (kept from `integrations.templates.*`, stored in `_ai_wa_templates`; numbers in `_ai_wa_numbers`, from `integrations.numbers.*`). Template values are one per line. The message is a `flow-messages` record; it is sent only when Communications has its reaction on it.
- The web call step (`server/src/webcall.rs`) calls an https address for real: no port, no login in the address, a domain name that resolves only to public addresses, no redirects, 20 seconds, 256 KB. The answer is kept as `{{ name }}`, its status as `{{ name.status }}` and each plain JSON value as `{{ name.key }}`. A run calls 10 times at most.
- An AI step may start from an approved library prompt (`promptId`). The trigger accepts `keywords` and, for WhatsApp, a `connection`.
- An email template cannot run for real yet (Communications renders templates only through its own API): the server answers with the steps to change (`issues`).
- The place of a run is kept in `_flow_state` after every step. The schedule `ai.flow-runs` goes on every minute with runs whose wait is over and with those a restart left behind; the step a restart interrupted is done again, so its email can go out twice.
- The `book_meeting` step (WhatsApp only, `server/src/runs_book.rs`) books with the Bookings portal by events, never by a call into it: it asks for the free times of the service it names (`ai.booking-asks.created`, kind `slots`, with `days` 1 to 30 and `count` 1 to 9), sends them as a numbered list after its own message, waits for the contact to answer with a number (`timeoutHours`, default 24), and asks Bookings to book that time (kind `book`, with the contact's name, number and the email of its `email` setting, default `{{ contact.email }}`). Bookings answers each ask with `bookings.booking-answers.created`; the run waits for it at most two minutes (status `waiting-booking`). Exits: `booked` (`{{ booking.when }}`, `{{ booking.id }}`), `none` (nothing free) and `failed` (`{{ booking.error }}`: what Bookings refused, a reply that is not one of the numbers, no reply in time, Bookings not answering). A test run takes `booked`.
- Pausing or deleting a flow cancels its waiting runs at their next step. A run takes 100 steps and sends 10 messages at most.

## Upload checks (`server/src/scan.rs`)

The schedule `ai.upload-checks` looks every minute at the pictures of `checks` that wait (PNG, JPEG or WebP, 3 MB), with the
prompt and the model of the monitoring settings, under the allowance of who uploaded them. Low risk goes through, the rest
waits for a person. A check that may not run is skipped with the reason, one without a clear verdict fails; neither guesses
a risk. The notice (`web/src/UploadNotice.tsx`) stands where owners and admins add a picture here; other portals hear of a change with `ai.monitoring-settings.updated`.

**Pictures of the other portals (`server/src/watch.rs`).** With `autoCheck` of the monitoring settings on (off until an owner
or admin turns it on: every picture is an AI call), each new picture in any portal (`<portal>.files.created`) makes a check
whose `source` is `<portal>.files:<id>`. The bytes are read once at that portal (`GET /api/internal/o/{org}/files/{id}`,
`portal_engine::file_checks`) with the token made from `FILES_KEY`, and are not kept. A picture of a `private` field, or on
a module where people see only their own records, is never handed out. While the check says flagged or blocked the portal
holds the picture back from everybody but owners and admins; letting it through lifts that. A portal that does not answer
is asked again for ten minutes, then the check fails.

## Where the calls come from (`server/src/intake.rs`)

Nobody has to report calls by hand. The portal listens to:

| Event | What it does |
| --- | --- |
| `integrations.deliveries.created` | Every AI call the Integrations portal made for a portal becomes a `usage` record: priced, counted against the allowances, and its feature is added to `features` when it is new. |
| `*.ai-requests.created`, `integrations.ai-answers.created` | The prompt and the answer, kept only while `limit-settings.keepTexts` is on. |
| `platform.snapshot.requested` from Integrations | That portal started: the switches, allowances and limit settings of every organization are said again (`ai.rules.snapshot`), so that it knows rules made before it existed. |
| `integrations.ai-models.created`, `integrations.ai-models.updated` | Model prices of the providers. |
| `integrations.inbound-emails.created` | Starts email flows. |
| `integrations.inbound-messages.created` | Starts WhatsApp flows, goes on with a run that waits for a reply, and ends runs on STOP words. |
| `integrations.templates.*`, `integrations.numbers.*` | The approved WhatsApp templates and the numbers of each organization, for the builder lists and the template check. |
| `*.definition.snapshot` | What each portal is made of, for finding a page. |
| `*.mcp-calls.created` | Tool calls of the AI apps people bring themselves: counted, never limited, no cost here. |

Calls are deleted after `limit-settings.keepCallsDays` (180 by default, 35 to 730), prompt events after 400 days: the
daily schedule `ai.tidy-calls`.

The switch of a feature and the allowances stop every call that goes through the Integrations portal, and calls of apps that
ask `limits/check` first. The monthly AI spending of the organization's DashApp plan (`plan.aiMonthlyUsd` of
`superadmin.org.upserted`) stops them too, exempt features included. A stopped call is logged as skipped, at no cost. A call that did not ask is still logged and
counted afterwards.

No AI provider is called by this portal, and no provider key lives here: prompt reviews, the assistant and the AI steps of
flows go through the Integrations portal (`records.ai()`).

## MCP tools (`server/src/mcp.rs`)

On top of the record tools every module has. Writes need a reason; those marked * also need a confirmation.

| About | Tools |
| --- | --- |
| Reports (admins) | `get_ai_overview`, `list_ai_features`, `switch_ai_feature`*, `list_ai_calls`, `get_ai_call`, `get_ai_spend`, `use_provider_model_price`, `get_own_ai_app_usage` |
| Limits | `get_ai_limits`, `get_ai_person_usage`, `set_ai_limit`, `set_ai_budget`*, `give_extra_ai_usage`, `block_ai_usage`*, `reset_ai_limit`*, `decide_ai_request`* (admins); `get_my_ai_usage`, `request_more_ai_usage` (any member) |
| Prompts | `list_ai_prompts`, `get_ai_prompt`, `get_ai_prompt_versions`, `get_ai_prompt_analytics`, `preview_ai_prompt`, `review_ai_prompt`, `restore_ai_prompt`*, `archive_ai_prompt`* (any member, within their rights); `reset_ai_prompt`* (admins) |
| Upload checks (admins) | `check_upload_again`, `settle_upload_check`* |
| Flows (admins) | `list_ai_flow_options`, `check_ai_flow`, `set_ai_flow_status`*, `test_ai_flow`, `run_ai_flow`*, `cancel_ai_flow_run`* |
| Assistant (any member, about their own) | `ask_ai_assistant`, `list_my_assistant_chats`, `get_my_assistant_chat`, `delete_my_assistant_chat`*, `rate_assistant_answer`, `list_my_assistant_memory`, `remember_for_assistant`, `forget_assistant_memory`, `hand_assistant_chat_over`, `list_my_ai_alerts`, `search_ai_articles`, `find_dashapp_page` |
| Note Taker (any member, their own meetings; owners and admins all) | `list_meetings`, `get_meeting`, `get_meeting_notes`, `get_meeting_transcript`, `get_meeting_activity`, `get_meeting_sharing`, `get_meeting_speakers`, `export_meeting_notes`, `schedule_meeting`, `share_meeting`, `rename_meeting_speaker`, `join_meeting_now`, `stop_meeting`, `cancel_meeting`, `retry_meeting`, `regenerate_meeting_notes`, `update_meeting_notes`, `add_meeting_transcript`, `review_meeting_notes`, `get_meeting_deliveries`, `change_meeting_delivery`, `remove_meeting_transcript`*, `delete_meeting`* |

| Note Taker (admins) | `get_notetaker_settings`, `update_notetaker_settings`, `get_notetaker_calendars`, `read_notetaker_calendars` |

| Assistant (admins) | `list_ai_articles`, `get_ai_article`, `save_ai_article`, `restore_ai_article`, `delete_ai_article`*, `list_assistant_notes`, `save_assistant_note`*, `delete_assistant_note`*, `preview_assistant_prompt`, `get_assistant_settings`, `save_assistant_settings`*, `save_assistant_models`*, `stop_assistant`*, `test_assistant_guard`, `list_assistant_tools`, `list_assistant_people`, `set_assistant_access`*, `lift_assistant_suspension`*, `get_assistant_report`, `get_assistant_cost`, `list_assistant_questions`, `list_assistant_audit`, `verify_assistant_audit`, `list_assistant_feedback`, `review_assistant_feedback`, `answer_assistant_handover`* |

## Meeting Note Taker (`server/src/notetaker/`)



A person books a Google Meet (now or for later) and a capture worker joins as a guest, listens and sends back what was said;

the portal writes the notes from it. Or a person gives the words of a meeting that is over (pasted, `.txt`, `.srt`, `.vtt`)

and gets the notes at once. Meetings are the module `meetings`; the organization's switches and limits are `notetaker-settings`.

Both are written only by this portal (`writes: "extension"`). The words, the notes, the recorded parts and the trail of each

meeting live in this portal's own collections (`_notetaker_lines|notes|parts|activity`), never in the record.



Status: `scheduled` → `queued` → `joining` → `waiting-admission` → `recording` → `processing` → `completed`; `failed` and `cancelled`

end it too (`retry` starts it again, `add-transcript` gives the words by hand). The tabs of the console are Upcoming

(scheduled, queued), Live (joining, waiting, recording, processing), Completed and Failed (failed, cancelled).



Who sees what: a person sees and changes their own meetings; owners and admins see and change all; the people named in
`notetaker-settings.viewerEmails` read all and change none; the colleagues the owner of a meeting (or an admin) shares it with
read that one meeting and change nothing (see Sharing). A meeting somebody may not read answers `404`. Every query is
filtered by organization. There is no "managers see their team" rule: the portal has no reporting lines, and it never reads
another portal's data. Owners and admins see everything; for a team, name the manager in `viewerEmails` or share the meeting.



Routes under `/api/o/{org}/notetaker` (any member unless marked; pages count from 0):



- `GET meetings?bucket=upcoming|live|completed|failed&scope=mine|shared&q=&page=&pageSize=` (with the count of every tab; `scope=mine` is the meetings the person owns, `scope=shared` the ones others shared with them; each row says `sharedWithMe`), `POST meetings {title, meetUrl, consent, scheduledAt?, language?, use?, linked?, guests?}` books a Meet (`consent` must be true: the person says everyone was told); `POST meetings {title, transcript: {text, name?}, use?, language?, linked?}` writes notes from words. `linked {portal, module, id, label}` says what the meeting is about (a lead, an interview, a candidate); other portals set it, this one only keeps it. `guests` are the email addresses of the people invited (at most 50, taken from the event when a calendar brought the meeting): the CRM files the meeting with those it knows.

- `GET meetings/{id}`, `DELETE meetings/{id}` (a meeting that is not over cannot be deleted), `POST meetings/{id}/join|stop|cancel|retry|regenerate|review`; each answers `409` when the status does not allow it. The `actions` of a meeting say what is allowed now.

- `GET|PUT meetings/{id}/notes` (a person's own version of every part; editing asks for a new review), `GET|POST|DELETE meetings/{id}/transcript?q=&page=` (100 lines a page; POST takes at most 200,000 characters), `GET meetings/{id}/activity`, `GET meetings/{id}/export?format=markdown|text&transcript=0|1` → `{fileName, mime, content}`.

- `GET|PUT meetings/{id}/sharing {emails}` and `GET|PUT meetings/{id}/speakers {from, to}`: see Sharing and Speakers below.
- `GET|POST meetings/{id}/deliveries {delivery, action: retry|cancel}`: see Sending rules below.
- `GET calendars` (owners and admins; how the last reading went: `{ at, error, accounts: [{ id, name, owner, meetings, problem }], setup }`), `POST calendars` reads them now: see Calendars below.
- `GET options` (kinds, languages, whether it is on and the worker is set up), `GET settings`, `PUT settings` (owners and admins; `allowSharing` is one of its switches).



Notes are written by `records.ai()` (Integrations holds the provider and its key; no key lives here) with the prompts

`notetaker.notes.rules` and one request per kind of meeting (`notetaker.notes.general|sales|standup|interview|support`), which an

organization may tune like any prompt. What is sent and answered is never kept in the call log: `notetaker.` calls are private

like the assistant's. Notes are summary, decisions, action items (text, owner, due, done), blockers, requirements, objections,

commitments, completed work, outputs and follow-ups.



Events: the meetings and settings send the usual `ai.meetings.created|updated|deleted` and `ai.notetaker-settings.*`; the exact words other portals can rely on are under "For other portals" below.

### Calendars

With `notetaker-settings.calendarJoin` on (off until an owner or admin turns it on; doing so says that everyone in those meetings is told about the recording) the note taker joins the meetings of the calendars connected in Integrations (`calendar.rs`; the provider is Google Calendar, read only). Every person connects their own calendar. Schedule `ai.notetaker-calendar` asks `calendar.accounts` and `calendar.events` every five minutes for the next 24 hours: an event with a Google Meet link is booked for the member whose account the calendar is (else the member who connected it), a moved event moves its meeting, and one that is gone or declined cancels it as long as the note taker has not joined. Whole days and other video links are left out, the same link in two calendars is joined once, and a meeting somebody cancelled here stays cancelled. A calendar that cannot be read keeps what was booked from it. Turning the switch off or disconnecting the calendar cancels what was booked from it. `_notetaker_calendar` holds which event became which meeting.

### Sending rules
Owners and admins make standing rules (records of `meeting-rules`, section "Sending rules"; `deliveries.rs`) that send the notes of every meeting: which parts (all, summary, action items, decisions, follow-ups), by email, Slack or WhatsApp, to whom (addresses, and by email also the person who booked the meeting and the people it is shared with; at most 50), for which kinds of meeting, when the notes are written or once a person reviewed them, and at once, after some minutes or at a time of the day (in the time zone of the limit settings). A delivery is one rule and one address for one meeting, so notes that are written again are not sent twice. Notes that change before a delivery is due go out as they are then; a rule for reviewed notes waits until they are reviewed again.

The rows (`_notetaker_deliveries`) hold no word of the meeting. Email and WhatsApp go out as a `communications.messages` record with a hidden text (`ai.meeting-deliveries.created`), which Communications erases once it is sent; Slack is posted by Integrations at once (`slack.post`). What became of each is on the tab **Sent** of the meeting, for whoever may change the meeting: `GET meetings/{id}/deliveries` answers `{items: [{id, rule, channel, to, status, due, sentAt, attempts, error, link, canCancel, canRetry}]}` with the status `waiting`, `sending`, `sent`, `delivered`, `read`, `failed`, `skipped` (the notes had nothing of what the rule sends) or `cancelled`; `POST` with `cancel` stops one that waits, and with `retry` sends one again that failed, was skipped or was cancelled. Nothing is ever sent again by itself. Deleting the meeting forgets its deliveries. MCP: `get_meeting_deliveries`, `change_meeting_delivery`; the rules have the tools every kind of record has.

### Sharing

The owner of a meeting and the admins name colleagues who may read it (`PUT meetings/{id}/sharing {emails}` replaces the list; an empty list stops sharing). Each address must belong to a member who may use the Note Taker (a member of the organization with the AI portal, not read-only, not limited to other pages); at most 20 people; the owner is never on the list. A person who is named reads the meeting, its notes, words, speakers and trail, and exports it, but changes nothing and cannot share it on. `GET meetings/{id}/sharing` answers `{enabled, canShare, max, sharedWithMe, sharedWith}`; the list of people is shown only to those who may change it. The organization can switch sharing off (`notetaker-settings.allowSharing`): shared meetings are then read by their owner and the admins only, nothing new can be shared, and a list can still be emptied. The people are kept in `_notetaker_shares` (the meeting record has no room for a list) and go with the meeting when it is deleted. Sharing and unsharing are in the trail of the meeting.

MCP: `get_meeting_sharing`, `share_meeting` (and `list_meetings` takes `scope`).

### Speakers

`GET meetings/{id}/speakers` answers `{items: [{name, lines, words, seconds, share}], unnamed: {lines, words, seconds}, lines, renamed}`: who spoke (the most first), how many lines and words, and for how long (a line with no end time counts up to the next line, at most 30 s; `share` is the percent of the time named speakers spoke). Lines with no name are counted apart and never guessed. `PUT meetings/{id}/speakers {from, to}` gives the name `from` another one on every line of the meeting (the transcript shows it at once); a name that is already there joins the two speakers. Only whoever may change the meeting can rename, and only when the meeting is over (`409` before); `to` is 1 to 60 characters. Notes that were written before a rename keep the old name until they are written again. MCP: `get_meeting_speakers`, `rename_meeting_speaker`.

### Prompts in the library

The Note Taker's prompts are shipped with the portal and tuned per organization. They are also in the prompt library (kind "feature", the tab "AI features") so that people find them with the others and see what they cost: the library lists them whenever it is opened (`GET prompts`, the dashboard) and keeps each in step with the engine's prompt of the organization. The AI feature of each request (`ai.notetaker.notes.<kind>`, made on its first call or when the library is opened) links to its prompt and to the rules, which is how the library shows calls, tokens and cost per prompt (admins). A change made in the library (text or model, also the reset button and restoring a version) becomes the organization's prompt at once, so the next meeting is written with it; the engine's own rules apply (the request must keep `{{transcript}}`; a refusal names the library field `prompt`). Changing it on the engine's prompt page works too and the library follows. Only admins change a feature prompt.

### On the phone (`screens.rs`)

The CRM's phone app holds the Note Taker as screens this server sends (`sdui/README.md`): `GET notetaker/screens/*route` with `home` (the four tabs, search, whose meetings), `new` (book one), `meeting/{id}`, `meeting/{id}/edit` (summary, action items and the other lists), `meeting/{id}/transcript` and `meeting/{id}/words` (paste a transcript). Under `notetaker/phone/` are what their lists and forms call (`GET|POST meetings`, `PUT meetings/{id}/notes`, `GET meetings/{id}/transcript`) and the Markdown files for the phone's share sheet (`GET meetings/{id}/notes.md`, `GET meetings/{id}/notes-and-transcript.md`). All of it goes through the functions of the routes above, so who sees and changes what is the same as on the web.

### For other portals

All of it is events; this portal never calls another portal and never reads its data.

**Ask for a note taker**: any portal sends `<portal>.meeting-requests.created` (the event must carry its own portal id, e.g. `crm.meeting-requests.created`, and be sent by that portal) with

```json
{ "id": "<the asking portal's id of the request>", "title": "Call with Ravi",
  "values": { "title": "Call with Ravi", "meetUrl": "https://meet.google.com/abc-defg-hij", "scheduledAt": "2026-12-30T09:30:00Z",
    "language": "mixed", "use": "sales", "consent": true, "requestedBy": "asha@acme.com",
    "link": { "portal": "crm", "module": "leads", "id": "lead-1", "label": "Ravi Kumar" } },
  "changed": [], "source": "" }
```

`scheduledAt`, `language` and `use` are optional (no time: the note taker joins now; `use` is one of the kinds the organization offers). `requestedBy` is the person asking; without it the person who acted (the event's actor, an email) is the one. `link.portal` must be the asking portal and `link.id` is required: it is kept as the `linked` record of the meeting. Only Google Meet links are accepted (not Zoom or Teams). The same request id sent again books nothing new and gets the same answer.

The request is refused, politely and with the reason in the answer, when the person is not a member of the organization, may not open the AI portal, can only read there or is limited to other pages; when the organization switched the Note Taker off; when `consent` is not `true` (the asking portal must have told the person that everyone in the meeting is told it is recorded); when the Meet link is missing or not Google Meet; when the time is not a time or is over a year away; when the kind is not offered; when the same link is booked for about the same time; or when the queue is full.

**The answer**: `ai.meeting-requests.answered` (sent by `ai`, one step further along the chain of the request) with

```json
{ "id": "<request id>", "title": "Call with Ravi", "source": "crm.meeting-requests:<request id>", "changed": [],
  "values": { "requestId": "<request id>", "ok": true, "meetingId": "<id of the meeting>", "error": null,
    "link": { "portal": "crm", "module": "leads", "id": "lead-1", "label": "Ravi Kumar" } } }
```

When refused: `ok: false`, `meetingId: null` and `error` is a sentence a person can read. `source` names the asking portal's own record, so a reaction there can update it. Answers are kept 400 days (to answer a request that is sent again).

**What happens to the meeting**: `ai.meetings.created|updated|deleted` carry, in `values`, `title`, `status` (`scheduled`, `queued`, `joining`, `waiting-admission`, `recording`, `processing`, `completed`, `failed`, `cancelled`), `scheduledAt`, `meetUrl` (the Google Meet link), `language`, `use`, `owner` and the record it is about as `linkedPortal`, `linkedModule`, `linkedId` and `linkedLabel`. A portal matches a meeting to its own record with `linkedPortal` and `linkedId`.

**The notes**: when a person reviews the notes of a meeting, `ai.meeting-notes.created` (`source: "ai.meetings:<meeting id>"`) carries in `values`: `meetingId`, `title`, `use`, `meetingAt` (the meeting's time), `reviewedBy`, `link {portal, module, id, label}` (empty strings when the meeting is not about a record), `summary`, `decisions[]`, `actionItems[] {text, owner, due, done}`, `followUps[]`, `blockers[]`, and also `requirements[]`, `objections[]`, `commitments[]`, `completedWork[]` and `outputs[]`. CRM, Onboarding, Employees and Tech can listen to it and show the notes on their own record (the listening and the screens are theirs).



What dashapp sets for every organization (`platform.rs`): Tech's platform team says it with `tech.notetaker.snapshot`: a switch, a
switch and a name per portal that asks, limits no organization goes beyond, and a pause while the server is full. `settings::load` holds
an organization's settings to it; the organization's own page still shows what it chose. A meeting that may not start keeps waiting and
fails after 30 minutes with `NOT_ALLOWED_NOW`; one that runs is left alone. Back goes `ai.notetaker-health.snapshot`: the capture
service, meetings by state, the last 24 hours and what the notes cost, never a title or a word.

Schedules: `ai.notetaker` (every 20 s: queue what is due, start up to 5 queued meetings, follow the live ones, write the notes

when every part is in; a queued meeting that could not start for 30 minutes fails), `ai.notetaker-health` (every 15 s: tells Tech how it does), `ai.notetaker-calendar` (every 5 minutes: books what the connected calendars have), `ai.notetaker-deliveries` (every 30 s: sends what the sending rules planned) and `ai.notetaker-retention` (hourly: drops

recorded audio after `audioRetentionHours`, removes transcripts after `transcriptRetentionDays` (0 keeps them), cleans what is

left of deleted meetings). The notes are always kept.



### The capture worker



The worker is a separate service (not in this repo's portals). The platform points at it with `MEETING_WORKER_URL` and a shared

`MEETING_WORKER_SECRET` (24 characters or more); the address the worker posts to is built from `PUBLIC_ORIGIN`. Without both, meetings

wait in the queue and the pages say the recording service is not connected; words given by hand still work.



Every request, in both directions, carries `x-dashapp-timestamp` (seconds) and `x-dashapp-signature: sha256=<hex>`, the HMAC-SHA256 of

`<timestamp>.<METHOD>.<path>.<body>` with the secret. The receiver refuses a signature that is wrong or a timestamp more than 300 s old.



Portal to worker: `POST /sessions {id, org, meetingUrl, displayName, language, maxMinutes, segmentSeconds, aloneMinutes, consentMessage, audioRetentionHours, callback}`,

`GET /sessions/{id}`, `POST /sessions/{id}/leave`, `DELETE /sessions/{id}`, `DELETE /sessions/{id}/segments/{index}`. A session id is `<meetingId>-<attempt>`; a refusal is

`{code, message}` (`AT_CAPACITY` and `DISK_FULL` make the meeting wait, other codes fail it with the message). A session is answered as `{state, reasonCode, reason, admittedAt, endedAt, recordedSeconds, segmentsTotal}` with state

LAUNCHING, JOINING, WAITING_ADMISSION, IN_MEETING, LEFT or FAILED.



Worker to portal (public route `POST /api/notetaker/worker/{org}/events`, signed, rate limited; a body over 256 KB is refused by the platform):

`{event: "status", session, state, reasonCode?, reason?, admittedAt?, endedAt?, recordedSeconds?, segmentsTotal?}` and

`{event: "segment", session, index, startMs, seconds, audioKept, status?: "failed", error?, lines: [{startMs, endMs, speaker, text}]}`. News of an older attempt or

of a meeting that is gone is answered `200 {ok: true, ignored: true}`; a part sent again replaces the first. If a callback is lost the portal asks `GET /sessions/{id}` once

a meeting has been quiet for a minute.



Not part of this portal: the worker itself (browser, audio, speech to text, self-hosted Whisper), joining meetings of a calendar

automatically (needs the Google connection in Integrations), and the screens in CRM, Onboarding, Employees and Tech.



## Pages (`web/src/`)

| Page | File |
| --- | --- |
| Dashboard, arranged by each person | `Dashboard.tsx` |
| AI features: ranking, list, one feature with its calls, the switch | `FeaturesDashboard.tsx` |
| Prompt library dashboard | `LibraryDashboard.tsx` |
| Prompts: the library, one prompt (text and try-out, quality, history, use, public links) | `Prompts.tsx`, `PromptDetail.tsx`, `promptTabs.tsx`, `promptForm.tsx` |
| A shared prompt, without signing in | `PublicPrompt.tsx` |
| The call log and one call | `calls.tsx` |
| Usage and limits, one person | `Limits.tsx`, `Person.tsx` |
| History and own AI apps, requests, limit settings, spend and prices, monitoring | `History.tsx`, `Requests.tsx`, `LimitSettings.tsx`, `Models.tsx`, `MonitoringSettings.tsx` |
| Flows: list, builder on the shared `FlowEditor`, test, run now, test contacts, latest runs | `Flows.tsx`, `flowRuns.tsx`, `flowKinds.tsx` |
| Ask the assistant: chats, files, alerts, memory, changes to agree to | `Assistant.tsx`, `assistantChat.tsx`, `attach.tsx` |
| Upload checks: the pictures, one check, looking again, deciding | `Checks.tsx` |
| Find a page (`?q=` fills in the question) | `Help.tsx` |
| A limit that stopped a call | `LimitDialog.tsx` |
| Handed over questions | `AssistantHandovers.tsx` |
| Articles the assistant answers from | `AssistantKnowledge.tsx` |
| Reports and cost; log of questions, chats, violations and the sealed audit; feedback | `AssistantReport.tsx`, `AssistantLog.tsx`, `AssistantFeedback.tsx` |
| Access per role, person and tool | `AssistantAccess.tsx` |

| Meetings: the four tabs (all, mine, shared with me), booking, sharing, one meeting (notes, action items, transcript, speakers and renaming them, where the notes were sent, activity, export, add or remove the words) | `Notetaker.tsx`, `NotetakerDetail.tsx`, `meetingForms.tsx`, `meetingTabs.tsx`, `MeetingDeliveries.tsx`, `notetakerParts.tsx` |

| Note taker settings, the connected calendars | `NotetakerSettings.tsx`, `Calendars.tsx` |
| Settings: stop buttons, switches, models, guard, context and prompt preview | `AssistantSetup.tsx`, `assistantSettingsForm.tsx`, `assistantContext.tsx` |

Pieces they share are in `common.tsx`. Areas of features and categories of prompts are option lists the organization
changes itself. Each page has a `*.test.tsx` beside it.

## Checks

From `core/platform`: `cargo clippy -p portal-ai --all-targets -- -D warnings`, `npx vitest run --root portals/ai/web`,
`npm run build -w portals/ai/web`. The API tests (`server/src/tests.rs`) need MongoDB (`TEST_MONGODB_URI`).
