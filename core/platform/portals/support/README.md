# Support portal

`support.dashapp.cloud`: customer tickets with their conversation and first-reply times, callback requests, live
chat, urgent alerts, a playbook for the team, FAQs and the questions people ask, learnings (help videos) with insights, reported problems, mail
automation and alerts. Two kinds of page open without sign-in: `/s/<token>` (a personal link from an email: rate a
closed ticket, read and answer one ticket, or all the tickets of an address) and `/help/<organization>` (the public help
page, once it is turned on in Settings; with live chat, My tickets and urgent help when Settings adds them).

- `portal.json`: 19 modules, KPIs, charts, sections and reactions.
- `server/`: the engine plus an `Extension`. `src/routes.rs` has the routes, `src/rules.rs` the logic and its unit
  tests, `table.rs` the server side tables, `transcripts.rs` and `docx.rs` the transcripts, `customers.rs` the
  customer history, `rating.rs`, `my_tickets.rs` and `help.rs` the public pages, `visitor_chat.rs` the customer's side of
  live chat, `sos.rs` urgent alerts, `payments.rs` the payment a ticket is about, `mail_rules.rs` word rules and incoming
  addresses, `mail_in.rs` what an arriving email does, `dashboard.rs` the dashboard, `rich.rs` the formatted text of replies, `uploads.rs` the files of
  people who do not sign in, `subtitles.rs` the subtitles of learnings, `versions.rs` a learning in other languages, `inbox.rs` the inboxes connected in Integrations, `alerts.rs` alert rules, `approvals.rs` what needs a yes from Admin, `playbook.rs` answers from the playbook, `ask.rs` the AI prompts, `mcp.rs` the MCP tools. End-to-end tests are in
  `src/tests.rs`, `src/more_tests.rs`, `src/new_tests.rs`, `src/file_tests.rs`, `src/dashboard_tests.rs`, `src/inbox_tests.rs`, `src/answer_tests.rs`, `src/subtitles_tests.rs` and `src/versions_tests.rs`.
- `web/`: the generated app plus pages of its own (`src/custom.tsx`), each with a vitest test next to it;
  `public/chat.js` is the chat button for other websites.

## Modules

| Module | What it holds |
| --- | --- |
| `tickets` | One per customer conversation: number (`ST-XXXXXX`), status, priority, category, channel, assignee, first-reply due time, rating, the payment it is about, when the customer last read it. |
| `ticket-replies` | The conversation: customer messages, agent replies, internal notes and system lines. |
| `articles` | Knowledge base articles. |
| `callbacks` | Callback requests (`CB-XXXXXX`) and the call outcome (length, what was agreed). |
| `playbook` | What customers ask and what the team says, by category. Only for the team: no public page, customer answer or chat AI uses it. |
| `faqs`, `faq-submissions` | Published FAQs with a category, a topic and who they are for (the organization's own lists), and questions people asked (new, converted, ignored). |
| `learnings`, `learning-topics`, `learning-activity` | Help videos by topic, their counters, and every view, play, like, comment, save, share, download and rating. |
| `learning-subtitles` | The subtitles of a learning, one track per language: who or what wrote them, and whether a person checked them. Written through their own routes only. |
| `problems` | Report a Problem submissions (`RPT-000001`), device details and screenshots. |
| `mailboxes` | Support mailboxes and their rule: reply template, ticket or problem, reply time, word rules, and whether it reads the connected inbox. |
| `outbox` | Every message Support wants sent: automatic replies, agent replies, updates, alerts. |
| `alert-rules` | Which event alerts which Slack channel, email, WhatsApp or SMS destination. |
| `chats`, `chat-messages` | Live chat sessions (`CH-XXXXXX`) and their messages. |
| `sos-alerts` | Urgent alerts (`SOS-XXXXXX`): how to reach the person, where they are, who took it and how it ended. |
| `settings` | One record: first-reply hours by priority, reopen window and its time zone, the Report a Problem form, learning rules, what the help page also offers (live chat, My tickets, urgent help), the first line of a chat, and switches that start off: WhatsApp updates to customers, the AI check of callback reasons, AI answering chats first, the public help page. |

## API of its own (`/api/o/:org/support/...`)

| Route | Does |
| --- | --- |
| `GET dashboard?from&to&compare` | What waits right now, and a period of at most 366 days (any two dates, or a press for the last 7, 30, 90 or 365 days, this month or last month) next to the same number of days just before it (`compare=before`, the default) or the same dates a year earlier (`compare=year`; anything else answers 400). Twelve numbers of the period are compared (tickets opened and resolved, callbacks made, chats started, problems reported, questions asked, urgent alerts raised, first reply on time, time to first reply, time to resolve, satisfied customers, average rating). Charts: tickets opened and resolved by day, average first-reply and resolve minutes of the tickets opened each day, chats, callbacks and urgent alerts by day; breakdowns of the tickets opened by status, priority, category and channel and by rating stars, and of the problems reported by category; who resolved the most. Each number that is a list is counted with the filters its tile opens the list with. |
| `POST table/:module` | One page of a queue's table (tickets, callbacks, problems, urgent alerts, learnings, questions, mailboxes, alert rules …): search, column filters, sort and, for tickets, urgent and overdue first. |
| `POST table/:module/bulk` | `ignore` many questions, or switch `on`, `off` or `delete` many alert rules. Takes the same selection as `tickets/bulk` and answers how many changed and why others could not. |
| `GET/PUT settings` | Read (everyone) or change (owners and admins) the settings, checked. |
| `POST tickets` | Opens a ticket: number, first-reply due time from the priority, first message, `ticket-created` alert. |
| `GET tickets/:id` | Ticket, conversation, first-reply state (`met`, `late`, `overdue`, `due-soon`, `on-track`) and reopen window. |
| `POST tickets/:id/replies` | `agent` reply (waits on the customer, stamps the first reply, queues an email), `note`, or `customer` message (reopens within the window). |
| `POST tickets/:id/status`, `/triage`, `/reopen`, `/feedback` | Status with a system line and customer update; priority (recomputes the due time), category, assignee; reopen with a reason; rating once, after resolution (2 or less alerts). |
| `POST tickets/bulk` | One status, priority or assignee for many tickets: chosen ones, everything a table query matches, or a row range of it. Answers how many changed and why others could not. |
| `POST tickets/:id/rating-link` | A link the customer can rate a resolved or closed ticket with, once, within 30 days. |
| `PUT tickets/:id/payment` | The payment, refund or order a ticket is about (`reference`; empty takes it off). Finance's and the shop's events then keep its status; a finished refund tells the customer and resolves the ticket. |
| `POST tickets/:id/approval`, `DELETE tickets/:id/approval` | `{ what, why, kind: refund\|expense\|change\|other }` asks owners and admins for a yes, in Admin under Approvals; the second takes it back, as closing the ticket does. The answer shows on the ticket and in its conversation. |
| `POST playbook/ask` | `{ question }`: AI answers only from the playbook: `{ known, answer, sources: [{ id, question }] }`. Nothing fits: `known` is false and it says "I don't know". |
| `GET tickets/:id/transcript?format=txt\|docx`, `POST tickets/:id/transcript/email` | The transcript without internal notes, as a text or Word file, or emailed to `to`. The same two exist for `chats/:id`. |
| `GET customers?q` | People who wrote before, by name, email or phone, for the customer picker of a new ticket. |
| `GET customer?email&phone` | Everything one customer asked: tickets, callbacks, chats, reported problems and questions, newest first, with their open tickets and average rating. |
| `POST callbacks`, `callbacks/:id/outcome` | New request; `contacted` or `close` with minutes and conclusion. |
| `POST callbacks/check` | AI says whether a callback reason is clear, and what to ask when it is not. |
| `POST chats`, `GET chats/:id`, `POST chats/:id/{messages,claim,close,reopen,read,ticket}` | The live chat inbox: the first agent message picks the chat up, a visitor reopens a closed chat within the window, a chat becomes a ticket. |
| `POST chats/:id/typing`, `PUT chats/:id/visitor` | Shows the visitor that an agent is typing; writes down who the visitor is (name, email, phone), which joins the chat to that customer's history. |
| `POST sos`, `sos/:id/{acknowledge,resolve,ticket}` | Logs an urgent alert from a call, takes it (the person is told), writes how it ended, makes a ticket from it. |
| `GET alert-rules/results`, `POST alert-rules/:id/test` | How the last message of each alert rule went, and a test message. |
| `GET alert-rules/channels` | The channels of the Slack workspace, to choose where a Slack rule goes (owners and admins). Support holds no key: it asks Integrations with `support.connection-requests.created` (kind `slack.channels`) and hears `integrations.connection-answers.created`, as Tech and Finance do. The rule keeps the channel's id as its destination and its name in `destinationName`. |
| `POST faq-submissions`, `/:id/convert`, `/:id/ignore` | Ask, publish as an FAQ, set aside. |
| `POST problems` | Report a problem with the Settings categories and minimum length. |
| `POST learnings`, `PUT learnings/:id`, `POST learnings/:id/activity`, `GET insights?from&to&learning` | Learnings checked against the Settings rules; activity counted; insights over at most 366 days. |
| `POST learnings/video`, `POST learnings/video/:key/:n`, `POST learnings/video/:key/done`, `GET learnings/:id/video` | Sends a video from a device in 200 KB pieces (a request holds 256 KB). `done` reads the file itself (MP4/MOV `moov`, WebM EBML) for its length, size and whether it is vertical, and checks them against the Settings rules (formats, size, length, orientation). The learning takes the kept video with `videoFile`; `GET` streams it with byte ranges. Unused uploads expire after a day. |
| `audioVersions` of `POST/PUT learnings`, `GET learnings/:id/video/:language` | The same recording in up to 5 other languages: each a language of the list other than the video's own (once), an https link to a video or a sound file (mp3, m4a, aac, ogg, wav), or a video sent like the main one (`file`), at most 2 seconds longer or shorter than the video. Kept as a JSON list with its kind (video or sound); a sent video streams with byte ranges and goes when its language does. |
| `POST learnings/:id/status`, `DELETE learnings/:id` | Publishes a learning or takes it back to draft, with the same checks; deletes it. |
| `GET learnings/:id/subtitles`, `PUT/DELETE .../:language` | The tracks of a learning; saves one from a WebVTT or SubRip file (200 KB) or from typed lines, or deletes it. `GET .../:language/file` is the track as WebVTT for the player. |
| `POST learnings/:id/subtitles/:language/translate`, `.../listen` | AI translates a track line by line; a speech service of Integrations writes the first one. Both stay unchecked until a person saves them, and neither writes over a checked track. |
| `PUT mailboxes/:id/rule`, `POST mail/preview`, `POST mail/inbound`, `GET mail/threads?mailbox` | Mailbox rule (owners and admins), reply preview (worded by AI when the rule says so; the template when AI does not answer), the latest emails with what became of each, and an email that arrived (new thread: ticket or problem plus auto-reply; known thread: added to its ticket). |
| `PUT mailboxes/:id/words` | A mailbox's word rules (owners and admins): when an email says one of the words, its ticket gets the rule's category, priority and colleague. The first rule that fits wins; at most 20. |
| `GET mail/addresses` (also answers `inboxes`: the connected inboxes mails were told of, whether a mailbox takes them, and whether the email account behind each still works), `POST/DELETE mailboxes/:id/address` | The mailboxes with an incoming address; makes one (shown once; a new one replaces the old) or stops it (owners and admins). |

### Without sign-in

| Route | Does |
| --- | --- |
| `GET/POST /api/t/:token` | What is behind `/s/:token`. Rating: the ticket's number and subject; 1 to 5 and a comment, once. One ticket, or the tickets of an address: the conversation without the team's notes and addresses; `action` is `open`, `reply`, `rate` or, from the list, `new`. |
| `GET /api/public/o/:org/support` | The help page's name, what it also offers, and its Report a Problem form. Every route here answers 404 until Settings opens the page. |
| `GET .../faqs?q&audience&category`, `GET .../articles?q`, `GET .../articles/:id` | Shown FAQs and published articles. |
| `POST .../questions`, `.../problems`, `.../callbacks` | A visitor's question, problem report or callback request. |
| `POST .../tickets/link` | Emails an address the link to its tickets. The answer is the same for an address nobody knows. |
| `POST .../sos` | An urgent alert: a phone or an email, and what and where when known. An organization's own app sends `"app": true`. |
| `POST .../chats`, `.../chats/{look,messages,assistant,person,close,rating}` | The visitor's side of live chat. Starting one answers a `key`; every later call sends it in the body. `assistant` asks AI for its answer, `person` asks for a colleague. |
| `POST .../files`, `.../files/:upload/:n`, `.../files/:upload/done` | A picture for a problem report or an urgent alert, or a file in live chat, in pieces of 200 KB and at most 10 MB. |
| `POST /api/public/support/mail/:key` | An email from a mail provider, to a mailbox's incoming address. |

Forms take 5 a minute from one address and 300 for one organization, reads 60 and 6000, chats 120 and 12000; past that
the answer is 429. A form whose hidden `website` box is filled is thanked and dropped.

Files of visitors are checked by their bytes, never by their name: pictures only with a problem report or an urgent alert,
pictures, PDFs and office files without macros in a chat. 10 a minute and 60 a day from one address; files nobody used hold at most
60 MB for one address and 500 MB for one organization, and go within a day. A file belongs to the organization and the
kind of form it was sent for.

Replies may be formatted (bold, lists, quotes, links). `rich.rs` writes the text anew from a short list of tags, so nothing
that runs is ever stored; emails, transcripts and tools use the same text without formatting.

Personal links, chat keys and incoming addresses open something to whoever has them, so only their SHA-256 is kept, and
no record, event or screen of a member shows one. An incoming address is shown once, to the manager who makes it.

### Learning videos on the help page

When Settings adds `learnings` to what the help page offers, a `Learning videos` tab lists the published videos (search, topic,
saved) under `/api/public/o/:org/support/learnings`: `GET` the list and the video, thumbnail and subtitles; `POST :id/like|save` toggle,
`POST :id/rate` (helpful or not), `POST :id/play`, `POST :id/share`, and `GET/POST :id/comments` with `DELETE :id/comments/:line`. A visitor is a
random key the browser keeps; only its hash is stored. Comments, saving, sharing and rating follow the learning rules in Settings, and a
shared link (`?learning=<id>&ref=share`) puts that video first and counts one link open per visitor and day (`linkClicks` in insights).
Each item carries `languageLabel` and `audioVersions` (`language`, `label`, `url`, `kind`; a sent one plays from `:id/video/:language`). The player
switches language at the playhead: a video takes the player's place where it was; a sound track plays over the silenced video, in step
with its play, pause and seek. The Learnings page offers the same switch in its player and the rows of other languages in its form.
MCP cannot send video bytes, so a video is added on the Learnings page; `support_publish_learning` and `support_delete_learning` work on it.

### The chat button

Settings gives the line to put on any website:

```html
<script defer src="https://support.example.com/chat.js" data-org="your-organization"></script>
```

It draws a button (`data-label`, `data-color`) that opens `/help/<organization>?tab=chat` in a small window, or goes there
when the browser opens no windows. It stores nothing on that website, and passes the page's address without its query.

With "AI answers chats first" on, AI answers from the published FAQs and articles. When it cannot help, fails, or the
visitor asks for a person, the chat goes to the team and the alert rules hear of it. A colleague who answers takes over.

## MCP tools

Every tool checks the same permissions as its route. The ones that change something ask for a reason; those marked *
also need a person's yes.

| Tools | For |
| --- | --- |
| `support_dashboard` (`from`, `to`, `compare`), `support_list`, `support_get_ticket`, `support_find_customers`, `support_customer_history`, `support_transcript`, `support_mail_threads` | Reading a queue, one ticket, one customer, a transcript, the latest emails. |
| `support_open_ticket`, `support_reply_to_ticket`, `support_set_ticket_status`, `support_triage_ticket`, `support_reopen_ticket`, `support_change_tickets`*, `support_rating_link`, `support_email_transcript`*, `support_link_payment`, `support_ask_approval`, `support_withdraw_approval` | Working on tickets. |
| `support_raise_urgent_alert`, `support_take_urgent_alert`, `support_resolve_urgent_alert`, `support_urgent_alert_to_ticket` | Urgent alerts. |
| `support_request_callback`, `support_check_callback_reason`, `support_record_call` | Callbacks. |
| `support_get_chat`, `support_reply_to_chat`, `support_close_chat`, `support_chat_to_ticket`, `support_name_chat_visitor` | Live chat. |
| `support_set_mail_words`, `support_list_inboxes`, `support_read_inbox`*, `support_alert_results`, `support_slack_channels`, `support_test_alert`* | Word rules of a mailbox and the connected inbox it reads (owners and admins), alert rules. |
| `support_ask_playbook` | An answer from the playbook, with the entries it is from. |
| `support_publish_learning`, `support_delete_learning`* | Learnings. |
| `support_learning_languages`, `support_set_learning_languages` | The other languages a learning is heard in, as links. |
| `support_list_subtitles`, `support_save_subtitles`, `support_translate_subtitles`, `support_write_subtitles_from_speech`, `support_delete_subtitles`* | The subtitles of a learning. |
| `support_publish_question`, `support_ignore_question`, `support_report_problem` | Questions and problem reports. |

The engine's record tools cover the other modules.

## Live updates

Pages listen to `/api/o/:org/live`: queues, the open ticket and the open chat reload when their records change, a new
chat plays a sound, and `support.assigned` tells one person they were given a ticket (they also get an email).
`support.sos` says that an urgent alert was raised or taken: every Support page shows it and rings until a colleague
takes it. `support.chat-typing` says that a visitor is typing.

## Events

- Listens to `website.submissions.created` (contact and other forms): the reaction opens a ticket, the extension
  numbers it and puts the message in its thread.
- Listens to `ai.assistant-handovers.created`: a question the AI assistant could not answer becomes a ticket (category
  `question`, channel `app`) of the person who asked. When an admin answers it in the AI portal (`.updated`), the ticket says so.
- Listens to `integrations.inbound-emails.created`: see "Connected inboxes".
- Listens to `integrations.alerts.created`: the news that an email account stopped working, works again or must sign in again
  shows at the mailboxes that read it. A mail that comes through clears it.
- Listens to `communications.messages.updated` and `communications.slack-messages.updated` (sent or failed): the
  outbox record it came from gets the result. When a message to a ticket's customer failed or was skipped, the
  ticket's conversation says so once.
- Listens to `finance.payments.*`, `finance.refunds.*` and `ecomm.orders.*` (created and updated): the tickets that name
  the payment, refund or order keep its status.
- Listens to `crm.survey-mails.created`: somebody confirmed an answer to a survey by email. Alert rules for "A survey is answered
  by email address" tell a Slack channel (or email, WhatsApp, SMS); the answers themselves stay in CRM. Anonymous answers send no event.
- Listens to `bookings.bookings.*`, `bookings.outcomes.*`, `admin.partner-applications.created` and `admin.partner-joined.created`: alert rules for "A booking is made", "A booking is cancelled" (only when its status changes to cancelled), "A result is written after a meeting" and "An application is sent" and "An application becomes a partner" tell a channel, with the name, time and result but no email address or phone. Other changes of a booking say nothing.
- Sends `support.approval-requests.asked` and `.closed` to Admin, and listens to `admin.approvals.updated` for the answer.
- Sends `support.tickets.created` with the ticket's values. A complaint carries the category `grievance`, also when a
  word rule of a mailbox set it: that is what Legal can listen for.
- Sends `support.outbox.created` for every queued message. Communications' reactions deliver them: email, SMS and
  WhatsApp become `messages`, Slack becomes `slack-messages`, and the result comes back as above.

## Connected inboxes

Integrations reads the Gmail and Microsoft 365 inboxes that have **Read incoming email** on and tells every new mail. A
mailbox takes the mails of the inbox with its own address once an owner or admin switches on **Take the emails of the connected
inbox** in its rule; it is off until then, and members cannot change it through the record API either.

- **New mail:** a ticket (or a problem report), sorted by the word rules and answered with the mailbox's reply.
- **Answer:** found by `In-Reply-To` and `References`, by the conversation of the same connection, or by the ticket number in
  the subject. It is added to the ticket without what it quotes, and opens the ticket again within the reopen window.
- **Whose ticket:** only its customer, and people who were in To or Cc of that ticket's mails, add to it. Anybody else who names it
  gets a ticket of their own, with an internal note that says which one was named. The same holds for a mailbox's incoming address.
- **Never a ticket:** mails sent by machines (automatic replies, bounces, newsletters) and the organization's own addresses.
- **Once:** a mail is known by its sender and Message-ID (`_mails`, a year). Its text goes when it is dealt with.
- **Files** stay in the mailbox: the ticket has their names and sizes. Mail is kept as text only.
- A mail that fails is tried five times; then the mailbox says why. An address gets at most 5 automatic replies an hour.

## Limits

- The reopen window counts calendar days in a fixed offset from UTC (Settings), not a named time zone.
- Video size and orientation cannot be checked for linked videos; length and format are.
- Files in a reply are kept with the ticket. The customer's email says they were added but does not carry them.
- The help page has no captcha; the hidden box and the limits above stand in for it. Files are not scanned for viruses: only
  pictures, PDFs and office files without macros are taken, and browsers open them in a sandbox or download them.
- AI uses the organization's own connection in Integrations. Without one, replies use the template, callback reasons are
  taken as they are, and a chat that AI was to answer goes to the team.
- Support reads no mailbox itself: Integrations does (Gmail and Microsoft 365), or a mail provider posts each email to the
  mailbox's incoming address.
- A visitor who clears the browser's data loses the way back to a chat; the team keeps it.
