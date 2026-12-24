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

## API (`server/`, under `/api/o/{org}`)

Owners and admins only unless marked.

- `GET overview?days=` — totals against the previous period, cost per day, by model, feature, person, app, channel and provider, latest calls and failures, upload checks and automation runs.
- `GET features/dashboard?days=`, `GET features/{id}?days=`, `POST features/{id}/switch {enabled}`.
- `GET calls?days=&status=&feature=&model=&person=&channel=&app=&provider=&unpriced=&q=&sort=&dir=&page=&pageSize=` (pages count from 0), `GET calls/{id}` — the call log, and one call with its prompt and answer when they are kept.
- `POST calls` — record a call by hand; it is priced on the rate card (a model with no rate is marked unpriced).
- `POST limits/check {person, channel, app, feature}` — may this call run? A switched-off feature or a used-up allowance refuses it and logs a skipped call. Exempt features and a person's own AI apps are never stopped.
- `GET limits`, `POST limits/set|extra|block|reset` — nobody changes their own allowance except a platform admin.
- `GET limits/me` (any member), `POST limit-requests {amountUsd, reason}` (any member, one waiting at a time), `POST limit-requests/{id}/decide {approve, amountUsd, mode, note}`.
- `GET limits/person?email=&days=` — what one person used: allowance, spend, features, models, apps, requests and latest calls.
- `GET limits/history?days=&person=&channel=&app=`, `GET limits/subscriptions?days=` (people's own AI apps and the tools they used), `GET models?days=`, `POST rates/{id}/provider` (a typed price follows the provider again).
- Prompts, any member unless marked: `GET prompts?tab=&category=&role=&q=&sort=&page=`, `GET prompts/{id}?days=` (costs for admins), `GET prompts/{id}/versions`, `GET prompts/{id}/analytics?days=`, `POST prompts/{id}/preview {vars}`, `POST prompts/{id}/duplicate`, `POST prompts/{id}/events {action, target}`; who may change the prompt: `POST prompts/{id}/restore {version}`, `archive {archived}`, `review {again}`; admins: `GET prompts/dashboard?days=`, `POST prompts/{id}/reset`, `POST prompts/{id}/share {days}`.
- `POST flows/{id}/validate`, `POST flows/{id}/graph {graph, trigger}`, `POST flows/{id}/status {status}` (refused while the flow has problems), `POST flows/{id}/test {text, contactName, …, replies}`.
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

Files: at most 4 pictures (3 MB), Excel or CSV tables or text files (5 MB) with a question. They are uploaded like any file
and copied into the chat's own store, which only its person reads; the model gets them as data between marks, checked by
the guard, without what looks like a password or a key.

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
a risk. Pictures of other portals are not sent here yet: a check needs its picture in this portal. So the notice (`web/src/UploadNotice.tsx`) stands where
owners and admins add a picture here; other portals hear of a change with `ai.monitoring-settings.updated`.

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
ask `limits/check` first. A stopped call is logged as skipped, at no cost. A call that did not ask is still logged and
counted afterwards.

No AI provider is called by this portal, and no provider key lives here: prompt reviews, the assistant and the AI steps of
flows go through the Integrations portal (`records.ai()`).

## MCP tools (`server/src/mcp.rs`)

On top of the record tools every module has. Writes need a reason; those marked * also need a confirmation.

| About | Tools |
| --- | --- |
| Reports (admins) | `get_ai_overview`, `list_ai_features`, `switch_ai_feature`*, `list_ai_calls`, `get_ai_call`, `get_ai_spend`, `use_provider_model_price`, `get_own_ai_app_usage` |
| Limits | `get_ai_limits`, `get_ai_person_usage`, `set_ai_limit`, `give_extra_ai_usage`, `block_ai_usage`*, `reset_ai_limit`*, `decide_ai_request`* (admins); `get_my_ai_usage`, `request_more_ai_usage` (any member) |
| Prompts | `list_ai_prompts`, `get_ai_prompt`, `get_ai_prompt_versions`, `get_ai_prompt_analytics`, `preview_ai_prompt`, `review_ai_prompt`, `restore_ai_prompt`*, `archive_ai_prompt`* (any member, within their rights); `reset_ai_prompt`* (admins) |
| Upload checks (admins) | `check_upload_again`, `settle_upload_check`* |
| Flows (admins) | `list_ai_flow_options`, `check_ai_flow`, `set_ai_flow_status`*, `test_ai_flow`, `run_ai_flow`*, `cancel_ai_flow_run`* |
| Assistant (any member, about their own) | `ask_ai_assistant`, `list_my_assistant_chats`, `get_my_assistant_chat`, `delete_my_assistant_chat`*, `rate_assistant_answer`, `list_my_assistant_memory`, `remember_for_assistant`, `forget_assistant_memory`, `hand_assistant_chat_over`, `list_my_ai_alerts`, `search_ai_articles`, `find_dashapp_page` |
| Note Taker (any member, their own meetings; owners and admins all) | `list_meetings`, `get_meeting`, `get_meeting_notes`, `get_meeting_transcript`, `get_meeting_activity`, `export_meeting_notes`, `schedule_meeting`, `join_meeting_now`, `stop_meeting`, `cancel_meeting`, `retry_meeting`, `regenerate_meeting_notes`, `update_meeting_notes`, `add_meeting_transcript`, `review_meeting_notes`, `remove_meeting_transcript`*, `delete_meeting`* |
| Note Taker (admins) | `get_notetaker_settings`, `update_notetaker_settings` |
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
`notetaker-settings.viewerEmails` read all and change none. A meeting somebody may not read answers `404`. Every query is
filtered by organization.

Routes under `/api/o/{org}/notetaker` (any member unless marked; pages count from 0):

- `GET meetings?bucket=upcoming|live|completed|failed&q=&page=&pageSize=` (with the count of every tab), `POST meetings {title, meetUrl, consent, scheduledAt?, language?, use?, linked?}` books a Meet (`consent` must be true: the person says everyone was told); `POST meetings {title, transcript: {text, name?}, use?, language?, linked?}` writes notes from words. `linked {portal, module, id, label}` says what the meeting is about (a lead, an interview, a candidate); other portals set it, this one only keeps it.
- `GET meetings/{id}`, `DELETE meetings/{id}` (a meeting that is not over cannot be deleted), `POST meetings/{id}/join|stop|cancel|retry|regenerate|review`; each answers `409` when the status does not allow it. The `actions` of a meeting say what is allowed now.
- `GET|PUT meetings/{id}/notes` (a person's own version of every part; editing asks for a new review), `GET|POST|DELETE meetings/{id}/transcript?q=&page=` (100 lines a page; POST takes at most 200,000 characters), `GET meetings/{id}/activity`, `GET meetings/{id}/export?format=markdown|text&transcript=0|1` → `{fileName, mime, content}`.
- `GET options` (kinds, languages, whether it is on and the worker is set up), `GET settings`, `PUT settings` (owners and admins).

Notes are written by `records.ai()` (Integrations holds the provider and its key; no key lives here) with the prompts
`notetaker.notes.rules` and one request per kind of meeting (`notetaker.notes.general|sales|standup|interview|support`), which an
organization may tune like any prompt. What is sent and answered is never kept in the call log: `notetaker.` calls are private
like the assistant's. Notes are summary, decisions, action items (text, owner, due, done), blockers, requirements, objections,
commitments, completed work, outputs and follow-ups.

Events: the meetings and settings send the usual `ai.meetings.created|updated|deleted` and `ai.notetaker-settings.*`. When a person reviews the notes
of a meeting that is linked, `ai.meeting-notes.created` says `{id, title, values: {meetingAt, reviewedBy, link: {portal, module, id, label}, summary, decisions, actionItems, followUps, blockers}}`:
CRM, Onboarding, Employees and Tech listen to it and show the notes on their own record (the listening and the screens are theirs).

Schedules: `ai.notetaker` (every 20 s: queue what is due, start up to 5 queued meetings, follow the live ones, write the notes
when every part is in; a queued meeting that could not start for 30 minutes fails) and `ai.notetaker-retention` (hourly: drops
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
| Meetings: the four tabs, booking, one meeting (notes, action items, transcript, activity, export, add or remove the words) | `Notetaker.tsx`, `NotetakerDetail.tsx`, `meetingForms.tsx`, `meetingTabs.tsx`, `notetakerParts.tsx` |
| Note taker settings | `NotetakerSettings.tsx` |
| Settings: stop buttons, switches, models, guard, context and prompt preview | `AssistantSetup.tsx`, `assistantSettingsForm.tsx`, `assistantContext.tsx` |

Pieces they share are in `common.tsx`. Areas of features and categories of prompts are option lists the organization
changes itself. Each page has a `*.test.tsx` beside it.

## Checks

From `core/platform`: `cargo clippy -p portal-ai --all-targets -- -D warnings`, `npx vitest run --root portals/ai/web`,
`npm run build -w portals/ai/web`. The API tests (`server/src/tests.rs`) need MongoDB (`TEST_MONGODB_URI`).
