# Support portal

`support.dashapp.cloud`: customer tickets with their conversation and first-reply times, callback requests, live
chat, urgent alerts, a playbook for the team, FAQs and the questions people ask, learnings (help videos) with insights, reported problems, mail
automation and alerts. Two kinds of page open without sign-in: `/s/<token>` (a personal link from an email: rate a
closed ticket, read and answer one ticket, or all the tickets of an address) and `/help/<organization>` (the public help
page, once it is turned on in Settings; with live chat, My tickets and urgent help when Settings adds them).

- `portal.json`: 20 modules, KPIs, charts, sections and reactions.
- `server/`: the engine plus an `Extension`. `src/routes.rs` has the routes, `src/rules.rs` the logic and its unit
  tests, `table.rs` the server side tables, `transcripts.rs` the transcripts (their Word file is the engine's `docx.rs`), `customers.rs` the
  customer history, `rating.rs`, `my_tickets.rs` and `help.rs` the public pages, `me.rs` help in the customer apps, `visitor_chat.rs` and `visitor_live.rs` the customer's side of
  live chat, `sos.rs` urgent alerts, `payments.rs` the payment a ticket is about, `mail_rules.rs` word rules and incoming
  addresses, `mail_in.rs` what an arriving email does, `dashboard.rs` the dashboard, `rich.rs` the formatted text of replies, `uploads.rs` the files of
  people who do not sign in, `subtitles.rs` the subtitles of learnings, `versions.rs` a learning in other languages, `inbox.rs` the inboxes connected in Integrations, `alerts.rs` alert rules, `approvals.rs` what needs a yes from Admin, `suggest.rs` the drafted reply of a ticket, `playbook.rs` answers from the playbook, `canned.rs` the canned replies, `comments.rs` taking comments off learnings, `promises.rs` the time to resolve, `escalate.rs` escalations, `overdue.rs` the hourly look at tickets close to or past a promised time, `ask.rs` the AI prompts, `hours.rs` when people answer live chat, `chat_desk.rs` who gets a new chat, `mcp.rs` the MCP tools. The Learning console is `audience.rs` (who may watch, areas, chapters), `progress.rs` (how far each person got), `team.rs` (the training report of the team), `playlists.rs`, `learn.rs` (the library and the player's data) and `learn_mcp.rs`. End-to-end tests are in
  `src/tests.rs`, `src/more_tests.rs`, `src/new_tests.rs`, `src/visitor_live_tests.rs`, `src/file_tests.rs`, `src/dashboard_tests.rs`, `src/inbox_tests.rs`, `src/answer_tests.rs`, `src/subtitles_tests.rs`, `src/versions_tests.rs`, `src/desk_tests.rs` and `src/learn_tests.rs`.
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
| `learning-playlists` | Ordered groups of learnings (name, about, area, order, shown). Written through their own routes only, which keep the rules. |
| `learning-subtitles` | The subtitles of a learning, one track per language: who or what wrote them, and whether a person checked them. Written through their own routes only. |
| `problems` | Report a Problem submissions (`RPT-000001`), device details and screenshots. |
| `mailboxes` | Support mailboxes and their rule: reply template, ticket or problem, reply time, word rules, and whether it reads the connected inbox. |
| `outbox` | Every message Support wants sent: automatic replies, agent replies, updates, alerts. |
| `alert-rules` | Which event alerts which Slack channel, email, WhatsApp or SMS destination, in the usual text or in the rule's own words (`message`, with `{{title}}` and `{{detail}}`). |
| `chats`, `chat-messages` | Live chat sessions (`CH-XXXXXX`) and their messages. |
| `sos-alerts` | Urgent alerts (`SOS-XXXXXX`): how to reach the person, where they are, who took it and how it ended. |
| `settings` | One record: first-reply and resolve hours by priority (`promises`, with the priorities that have none), reopen window and its time zone, the Report a Problem form, learning rules, what the help page also offers (live chat, My tickets, urgent help, learning videos, a small sum on its forms), the first line of a chat, who takes chats, the opening hours of live chat with their time zone and offline message, and switches that start off: WhatsApp updates to customers, the AI check of callback reasons, AI answering chats first, the public help page. |

## API of its own (`/api/o/:org/support/...`)

| Route | Does |
| --- | --- |
| `GET dashboard?from&to&compare` | What waits right now, and a period of at most 366 days (any two dates, or a press for the last 7, 30, 90 or 365 days, this month or last month) next to the same number of days just before it (`compare=before`, the default) or the same dates a year earlier (`compare=year`; anything else answers 400). Thirteen numbers of the period are compared (tickets opened, resolved and finished late, callbacks made, chats started, problems reported, questions asked, urgent alerts raised, first reply on time, time to first reply, time to resolve, satisfied customers, average rating). Charts: tickets opened and resolved by day, average first-reply and resolve minutes of the tickets opened each day, chats, callbacks and urgent alerts by day; breakdowns of the tickets opened by status, priority, category and channel and by rating stars, and of the problems reported by category; who resolved the most. Each number that is a list is counted with the filters its tile opens the list with. |
| `POST table/:module` | One page of a queue's table (tickets, callbacks, problems, urgent alerts, learnings, questions, mailboxes, alert rules …): search, column filters, sort and, for tickets, urgent and overdue first. |
| `POST table/:module/bulk` | `ignore` many questions, or switch `on`, `off` or `delete` many alert rules. Takes the same selection as `tickets/bulk` and answers how many changed and why others could not. |
| `GET/PUT settings` | Read (everyone) or change (owners and admins) the settings, checked. |
| `POST tickets` | Opens a ticket: number, first-reply due time from the priority, first message, `ticket-created` alert. |
| `GET tickets/:id` | Ticket, conversation, first-reply state (`met`, `late`, `overdue`, `due-soon`, `on-track`, `none`), the same for its time to resolve (`resolve`) and reopen window. The time to resolve counts from when the ticket was opened, also while it waits for the customer; a reopened ticket keeps it, and a new priority sets it again until the ticket is done. The table filters by it (`resolution`), and the dashboard counts tickets past it and tickets finished late. |
| `POST tickets/:id/replies` | `agent` reply (waits on the customer, stamps the first reply, queues an email), `note`, or `customer` message (reopens within the window). |
| `POST tickets/:id/status`, `/triage`, `/reopen`, `/feedback` | Status with a system line and customer update; priority (recomputes both due times), category, assignee; reopen with a reason; rating once, after resolution (2 or less alerts). |
| `POST tickets/bulk` | One status, priority or assignee for many tickets: chosen ones, everything a table query matches, or a row range of it. Answers how many changed and why others could not. |
| `POST tickets/:id/rating-link` | A link the customer can rate a resolved or closed ticket with, once, within 30 days. |
| `PUT tickets/:id/payment` | The payment, refund or order a ticket is about (`reference`; empty takes it off). Finance's and the shop's events then keep its status; a finished refund tells the customer and resolves the ticket. |
| `POST tickets/:id/approval`, `DELETE tickets/:id/approval` | `{ what, why, kind: refund\|expense\|change\|other }` asks owners and admins for a yes, in Admin under Approvals; the second takes it back, as closing the ticket does. The answer shows on the ticket and in its conversation. |
| `POST playbook/ask` | `{ question }`: AI answers only from the playbook: `{ known, answer, sources: [{ id, question }] }`. Nothing fits: `known` is false and it says "I don't know". |
| `POST tickets/:id/escalate` | `{ reason }`: see Promised times. A finished ticket is refused. |
| `POST tickets/:id/draft` | AI writes the next reply from the conversation (without internal notes), the FAQs and the published articles: `{ reply, sources: [{ module, id, title }] }`. It is only a draft: nothing is saved or sent, and the agent changes it and sends it. |
| `GET canned-replies?q&offered`, `POST canned-replies`, `PUT/DELETE canned-replies/:id` | Answers the team wrote once (`title`, `category`: a ticket category or empty, `body`, `active`), at most 500, in `_canned_replies`. The Canned replies page keeps them; the picker in the reply box of a ticket and a chat (`offered=true`: only the ones in use) adds one after what is typed. Nothing is sent by itself. |
| `GET tickets/:id/transcript?format=txt\|docx`, `POST tickets/:id/transcript/email` | The transcript without internal notes, as a text or Word file, or emailed to `to`. The same two exist for `chats/:id`. |
| `GET customers?q` | People who wrote before, by name, email or phone, for the customer picker of a new ticket. |
| `GET customer?email&phone` | Everything one customer asked: tickets, callbacks, chats, reported problems and questions, newest first, with their open tickets and average rating, and their last 20 shop orders (`orders`; told by `ecomm.orders.*`, so an order from before Support listened comes in when it changes). |
| `POST callbacks`, `callbacks/:id/outcome` | New request; `contacted` or `close` with minutes and conclusion. |
| `POST callbacks/check` | AI says whether a callback reason is clear, and what to ask when it is not. |
| `POST chats`, `GET chats/:id`, `POST chats/:id/{messages,claim,close,reopen,read,ticket}` | The live chat inbox: the first agent message picks the chat up, a visitor reopens a closed chat within the window, a chat becomes a ticket. |
| `POST chats/:id/customer` | "Add to CRM": writes `customerAt` on the chat, once; CRM hears it and adds the visitor as a customer contact. Needs an email or a phone. |
| `POST chats/:id/typing`, `PUT chats/:id/visitor` | Shows the visitor that an agent is typing; writes down who the visitor is (name, email, phone), which joins the chat to that customer's history. |
| `POST sos`, `sos/:id/{acknowledge,resolve,ticket}` | Logs an urgent alert from a call, takes it (the person is told), writes how it ended, makes a ticket from it. |
| `GET alert-rules/results`, `POST alert-rules/:id/test` | How the last message of each alert rule went, and a test message. |
| `GET alert-rules/channels` | The channels of the Slack workspace, to choose where a Slack rule goes (owners and admins). Support holds no key: it asks Integrations with `support.connection-requests.created` (kind `slack.channels`) and hears `integrations.connection-answers.created`, as Tech and Finance do. The rule keeps the channel's id as its destination and its name in `destinationName`. |
| `POST faq-submissions`, `/:id/convert`, `/:id/ignore` | Ask, publish as an FAQ, set aside. |
| `POST problems` | Report a problem with the Settings categories and minimum length. |
| `POST learnings`, `PUT learnings/:id`, `POST learnings/:id/activity`, `GET insights?from&to&learning` | Learnings checked against the Settings rules; activity counted; insights over at most 366 days. |
| `GET learnings/:id/comments`, `POST .../comments/:comment/remove` | The newest hundred comments of the help page, and taking one off with a `reason`, which stays with the deleted record. |
| `POST learnings/video`, `POST learnings/video/:key/:n`, `POST learnings/video/:key/done`, `GET learnings/:id/video` | Sends a video from a device in 200 KB pieces (a request holds 256 KB). `done` reads the file itself (MP4/MOV `moov`, WebM EBML) for its length, size and whether it is vertical, and checks them against the Settings rules (formats, size, length, orientation). The learning takes the kept video with `videoFile`; `GET` streams it with byte ranges. Unused uploads expire after a day. |
| `audioVersions` of `POST/PUT learnings`, `GET learnings/:id/video/:language` | The same recording in up to 5 other languages: each a language of the list other than the video's own (once), an https link to a video or a sound file (mp3, m4a, aac, ogg, wav), or a video sent like the main one (`file`), at most 2 seconds longer or shorter than the video. Kept as a JSON list with its kind (video or sound); a sent video streams with byte ranges and goes when its language does. |
| `audience`, `audienceEmails`, `audienceRoles`, `area`, `playlist` and `chapters` of `POST/PUT learnings`, `PUT learnings/:id/audience`, `PUT learnings/:id/chapters` | Who may watch (`everyone`, `staff`, `customers`, `chosen`), for a chosen audience the lower-cased emails (at most 100) and roles (`owner`, `admin`, `member`), the area (a value of the Learning areas list of the organization), the playlist and up to 40 chapters (a whole second inside the video, a title of at most 80 characters). A field an edit leaves out stays as it is; the two `PUT` routes change only these. |
| `POST learnings/:id/status`, `DELETE learnings/:id` | Publishes a learning or takes it back to draft, with the same checks; deletes it. |
| `GET learnings/:id/subtitles`, `PUT/DELETE .../:language` | The tracks of a learning; saves one from a WebVTT or SubRip file (200 KB) or from typed lines, or deletes it. `GET .../:language/file` is the track as WebVTT for the player. |
| `POST learnings/:id/subtitles/:language/translate`, `.../listen` | AI translates a track line by line; a speech service of Integrations writes the first one. Both stay unchecked until a person saves them, and neither writes over a checked track. |
| `PUT mailboxes/:id/rule`, `POST mail/preview`, `POST mail/inbound`, `GET mail/threads?mailbox` | Mailbox rule (owners and admins), reply preview (worded by AI when the rule says so; the template when AI does not answer), the latest emails with what became of each, and an email that arrived (new thread: ticket or problem plus auto-reply; known thread: added to its ticket). |
| `PUT mailboxes/:id/words` | A mailbox's word rules (owners and admins): when an email says one of the words, its ticket gets the rule's category, priority and colleague. The first rule that fits wins; at most 20. |
| `GET mail/addresses` (also answers `inboxes`: the connected inboxes mails were told of, whether a mailbox takes them, and whether the email account behind each still works), `POST/DELETE mailboxes/:id/address` | The mailboxes with an incoming address; makes one (shown once; a new one replaces the old) or stops it (owners and admins). |

### The Learning console

The `Learning console` page (`learn`) is for every person of the organization, also for a member limited to that page: it shows the published learnings the person may watch, with search and filters (topic, area, playlist, language, finished or not), what they are in the middle of, what to watch next, and a player that starts where they stopped, lists the chapters beside the video (a click jumps), and leads through the playlist. Where a person stopped is kept by the player every 10 seconds, on pause and at the end; from 90 percent on a video counts as finished and stays so until the person says otherwise or starts it again. Everyone's progress is their own (`_learning_progress`, by email).

| Route | For |
| --- | --- |
| `GET learn?q&topic&area&playlist&language&show&page&pageSize` | The library: `items` (with `progress`, `playlistTitle`, `position`), `continue` (started, not finished, newest first, at most 6), `next` (after the last finished video of each playlist the person started, then what is new to them, at most 5), `facets` (topics, areas, languages and playlists with counts) and `stats`. `show` is `todo`, `started` or `done`; 12 a page, at most 50. |
| `GET learn/:id` | One video to watch: `videoUrl`, `audioVersions`, `subtitles`, `chapters`, `progress` and its `playlist` with `previous` and `next`. A video the person may not watch, or a draft, is `404 This video is not here any more.` |
| `PUT learn/:id/progress` (`positionSec`, `done`), `DELETE learn/:id/progress` | Keeps where the person is, and marks finished or not; starts it again. The first save of a day counts a play and a view in the insights, a finish marks the view as completed. |
| `GET learn/:id/video`, `.../video/:language`, `.../subtitles/:language` | The streams, checked with the same audience; they sit under `learn` so a member limited to that page can watch. |
| `GET team-training?from&to&area`, `GET team-training/:email` | Owners and admins only. For each colleague: the videos meant for them, how many are finished, the minutes watched, the active days and the days in a row; for one colleague also every video and the minutes of each day. The time is what really played between two saves (`_learning_watched`, by person, video and day), so a video that was finished by a jump to its end is marked as skipped. Nothing is known from before the time was kept. |
| `GET/POST playlists`, `PUT/DELETE playlists/:id`, `POST playlists/:id/order` | Playlists with their videos in order and the videos in none. A name is unique, a delete refuses a playlist that still holds learnings, and `order` (`ids`) puts the named learnings in the playlist in that order and takes the others out. |

Who may watch: `everyone` (also the help page), `customers` (the help page only), `staff` (every person of the organization; when the learning has an area that is one of the portals, only members who may open that portal, and managers), and `chosen` (the listed emails or roles; strict, also for owners). A learning saved before there was an audience is for everyone. The Learnings page lists every learning for its editors, whatever the audience, so they can preview it. A read-only member cannot keep their place.

The help page (`GET /api/public/o/:org/support/learnings`) shows only `everyone` and `customers` videos, with `chapters` and, for a visitor key, `progress`; `POST /api/public/o/:org/support/learnings/:id/progress` (`visitor`, `positionSec`, `done`) keeps a visitor's place.

### Promised times

Every hour (`support.promises`) the open tickets of each organization are looked at. One that is in the last quarter of the
time to its first reply or to resolve it, or past it, goes into one email to whoever has it, or to everyone in Support when
nobody has it: at most once a day for each of these times, and never while the ticket waits for its customer. The alert rules
"A ticket is close to a promised time" and "A ticket is past a promised time" tell a channel. Settings turns this off.

`POST tickets/:id/escalate` with a `reason` puts the priority one step up with its due times, counts the `escalation` level, keeps the
reason as an internal note and tells whoever has the ticket (an email, and `support.escalated` on their open pages). A ticket
that went past a promised time within the last day is escalated the same way by itself, once; Settings turns that off.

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
| `POST .../chats/live` | The same `key`, answered with a stream of server-sent events for the visitor's open page: an empty `changed` when their own chat changed or an agent types, and the page asks `look`. At most 4 pages per chat. A page without the stream asks every 4 seconds. |
| `POST .../files`, `.../files/:upload/:n`, `.../files/:upload/done` | A picture for a problem report or an urgent alert, or a file in live chat, in pieces of 200 KB and at most 10 MB. |
| `POST /api/public/support/mail/:key` | An email from a mail provider, to a mailbox's incoming address. |

### In the customer apps (`server/src/me.rs`)

Every customer app has the same help, under `/api/public/support/:org/me`. The customer signed in with the Customers portal
(`x-customer-session`), which proves their phone: their tickets and calls are those with that phone, by its last ten digits,
also when the team typed it. An email never opens anything here, and what is somebody else's answers 404. It is open while
the help page is; without it `help` says so and all else answers 404.

| Route | What |
| --- | --- |
| `GET screens/help`, `help/question/:id`, `help/new`, `help/call`, `help/ticket/:id` | The screens, drawn by the app |
| `GET questions?q&category&page&pageSize` | Shown FAQs, as a list |
| `POST tickets` `{category, subject, message, photo}` | A ticket (channel `app`); at most 10 an hour. Answers its `id` and `route` |
| `POST tickets/:id/replies` `{body, photo}`, `POST tickets/:id/rating` `{rating, comment}` | An answer or a rating, by the rules of the personal ticket page |
| `POST calls` `{reason, when}` | A callback request; `when` is empty or one of the times on the screen. One at a time |
| `POST photo` | One picture as the form part `file`, at most 10 MB, when Settings takes pictures with a problem. The answer goes into `photo` of a ticket or reply |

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

Settings can name the colleagues who take chats (at most 20). A new chat, or one AI hands over, then goes to the one with a Support page
open first, then with the fewest open chats, then who was given one longest ago (`_chat_agents`; an open page says so every minute with
`POST here`). They hear it on their open pages (`support.chat-assigned`) or, with none open, by email. The chat stays `waiting`: anyone may
still pick it up, and the visitor reads a name only then. Nobody is given a chat outside the opening hours.

`chat_clock.rs` looks at quiet chats every 15 seconds. When Settings has a time for it, AI steps in for a visitor nobody answered in
time, with a line that says so; it does that once, and never after it gave the chat to the team. A chat in which nobody wrote for the set
minutes is closed, unless the visitor waits for an answer; both sides read when (`closesAt`). Settings can also email every closed
chat to its visitor. All three start off.

Settings can give live chat opening hours: from when to when on each weekday, in a named time zone; an end before the start is on the
next day. Outside them the help page and the chat show the offline message (`chatAway`, `away`), and AI answers first even
when it is off otherwise. A visitor who asks for a person then, or whom AI cannot help, reads that the team answers when it is back.

## MCP tools

Every tool checks the same permissions as its route. The ones that change something ask for a reason; those marked *
also need a person's yes.

| Tools | For |
| --- | --- |
| `support_dashboard` (`from`, `to`, `compare`), `support_list`, `support_get_ticket`, `support_find_customers`, `support_customer_history`, `support_transcript`, `support_mail_threads` | Reading a queue, one ticket, one customer, a transcript, the latest emails. |
| `support_open_ticket`, `support_reply_to_ticket`, `support_set_ticket_status`, `support_triage_ticket`, `support_reopen_ticket`, `support_escalate_ticket`, `support_change_tickets`*, `support_rating_link`, `support_email_transcript`*, `support_link_payment`, `support_ask_approval`, `support_withdraw_approval` | Working on tickets. |
| `support_raise_urgent_alert`, `support_take_urgent_alert`, `support_resolve_urgent_alert`, `support_urgent_alert_to_ticket` | Urgent alerts. |
| `support_request_callback`, `support_check_callback_reason`, `support_record_call` | Callbacks. |
| `support_get_chat`, `support_reply_to_chat`, `support_close_chat`, `support_chat_to_ticket`, `support_name_chat_visitor`, `support_chat_to_customer` | Live chat. |
| `support_set_mail_words`, `support_list_inboxes`, `support_read_inbox`*, `support_alert_results`, `support_slack_channels`, `support_test_alert`* | Word rules of a mailbox and the connected inbox it reads (owners and admins), alert rules. |
| `support_learning_comments`, `support_remove_learning_comment`* | Comments under a learning on the help page. |
| `support_draft_reply` | A drafted reply for a ticket, not sent. |
| `support_canned_replies`, `support_save_canned_reply`, `support_delete_canned_reply`* | Ready answers for tickets and chats. |
| `support_ask_playbook` | An answer from the playbook, with the entries it is from. |
| `support_publish_learning`, `support_delete_learning`* | Learnings. |
| `support_learning_library`, `support_watch_learning`, `support_save_learning_progress`, `support_restart_learning` | The Learning console for the connected person (every member): what they may watch, one video, their place. The operator sees what a manager sees and has no progress. |
| `support_team_training` | How the team is doing with the learning videos, or one colleague (owners and admins). |
| `support_playlists`, `support_save_playlist`, `support_delete_playlist`*, `support_order_playlist`, `support_set_learning_audience`, `support_set_learning_chapters` | Arranging learnings (owners and admins): playlists, who may watch, area, chapters. |
| `support_learning_languages`, `support_set_learning_languages` | The other languages a learning is heard in, as links. |
| `support_list_subtitles`, `support_save_subtitles`, `support_translate_subtitles`, `support_write_subtitles_from_speech`, `support_delete_subtitles`* | The subtitles of a learning. |
| `support_publish_question`, `support_ignore_question`, `support_report_problem` | Questions and problem reports. |

The engine's record tools cover the other modules.

## Live updates

Pages listen to `/api/o/:org/live`: queues, the open ticket and the open chat reload when their records change, a new
chat plays a sound, and `support.assigned` tells one person they were given a ticket (they also get an email).
`support.sos` says that an urgent alert was raised or taken: every Support page shows it and rings until a colleague
takes it. `support.chat-typing` says that a visitor is typing.

A visitor has no account and never gets that stream: `chats/live` lets through a bare hint about their own chat only.

## Events

- Listens to `ecomm.questions.created` (the contact page of the shop) and `website.submissions.created` (contact and other forms): the reaction opens a ticket, the extension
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
- Sends `support.learning-audience.updated` whenever a learning is made, changed, published, taken back, put in a playlist, given chapters or deleted. Its `data` is `{ id, title, values }` and `values` is `{ audience, audienceEmails, audienceRoles (a list for `chosen`, otherwise null), area, playlist, playlistTitle, status (`draft`, `published` or `removed`), topic, language, durationSec, videoUrl (a link; null for a video sent to Support), chapters: [{ startSec, title }] }`. See "Showing a learning in another portal".
- Sends `support.outbox.created` for every queued message. Communications' reactions deliver them: email, SMS and
  WhatsApp become `messages`, Slack becomes `slack-messages`, and the result comes back as above.

## Showing a learning in another portal

A portal that wants a learning in its own pages (a Finance video on the Finance pages) keeps its own copy by listening to `support.learning-audience.updated`: it stores the `values` by `id` and drops the copy when `status` is `removed`. It then shows a copy when `status` is `published`, and the person fits the audience: `everyone` for all, `staff` for every member of the organization, `chosen` when their lowercase email is in `audienceEmails` or their role in `audienceRoles`, and `customers` never in a staff area. The `area` is the value of the organization's Learning areas list; a portal shows the videos of its own area (`area` equal to its id). A link video (`videoUrl`) plays straight from its address, with `chapters` beside it. A video sent to Support streams only from Support (`GET /api/o/:org/support/learn/:id/video`, checked there for the person), so another portal shows it as a link to the Support console. Portals never call each other: what a person watched stays in Support.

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

- A shared player in the UI kit and the Learning console inside other portals are not built here: that is work for `core/platform/ui` and the portals themselves. Until then Support's own player and the event above are what other portals have.
- The reopen window counts calendar days in a fixed offset from UTC (Settings), not a named time zone.
- Video size and orientation cannot be checked for linked videos; length and format are.
- Files in a reply are kept with the ticket. The customer's email says they were added but does not carry them.
- The help page's forms can ask a small sum (Settings, off at first; `GET /api/public/o/:org/support/sum`, then `sum` and `sumAnswer` with the form); a picture captcha of another company is not used. Files are not scanned for viruses: only
  pictures, PDFs and office files without macros are taken, and browsers open them in a sandbox or download them.
- AI uses the organization's own connection in Integrations. Without one, replies use the template, callback reasons are
  taken as they are, and a chat that AI was to answer goes to the team.
- Support reads no mailbox itself: Integrations does (Gmail and Microsoft 365), or a mail provider posts each email to the
  mailbox's incoming address.
- A visitor who clears the browser's data loses the way back to a chat; the team keeps it.
