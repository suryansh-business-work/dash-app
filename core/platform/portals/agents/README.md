# Agents portal

`agents.dashapp.cloud`: chat bots that answer customers on WhatsApp. Build them on a canvas, choose the numbers they
answer on, watch the live chats, take over from a bot, and read every run.

The portal never talks to WhatsApp itself. Integrations holds the numbers and their keys, tells this portal what
people wrote, and sends what it queues.

## How a message is answered

1. `integrations.inbound-messages.created` puts the message in its chat's inbox, once per event `data.id`.
2. A worker takes the chat's lease and its items one by one. What an item changes (the run, the transcript, the queued
   messages and their events) is saved in one transaction, so a restart never answers twice or loses a message.
3. Who answers, in this order:
   - a stop word (`STOP`) opts the person out on every number and ends their runs; a start word opts them in again;
   - an opted-out person gets nothing;
   - while a person of the team has the chat, bots stay quiet and the chat is marked as waiting;
   - the bot that waits for this answer, unless another bot's words may start it at any time;
   - a live bot of the number whose trigger word fits, else the number's default bot, else a bot without words.
4. Timers (every 2 seconds) go on with delays and end the waits nobody answered.

Rules that always hold:

- Free text goes out only within 24 hours of the person's last message. Outside it only an approved template is
  queued (a known template is checked first: its status, its number of values, its file); anything else is refused (to a person) or fails the run (to a bot), and the event log says why.
- A person who opted out gets nothing from a bot, also when they opted out while the model was writing its answer.
- 40 bot messages in 5 minutes to one chat stop its bots for an hour, so two bots cannot talk to each other for ever.
- Answering as a person pauses the bots of the chat for the takeover hours: the bot's own, else the organization's
  (4 by default; 0 = until the chat is given back).
- A run keeps the steps it started with; changing the bot changes only later runs.

## Who waits for a person

A chat waits when a bot gives it away (a handover step), when a bot gives up (a fault, its limit, or answers it does not
understand with no step for that), or when somebody writes while bots are quiet. The queue is `GET chats?view=waiting`:
the longest wait first, each with why and since when. A chat leaves it when a person answers, when it is given back, or
when a bot goes on after one that gave up. Who opted out never waits.

Every page has a bell with the chats that wait and that this person has not seen (`bot_seen`). When a chat comes into
the queue the open pages ring: a sound, and a notice of the computer when the person allowed it. Both are switches on
Live chats and count for that browser.

## What a bot is made of

Steps: start, message, buttons (3 at most), list (10 at most), question (text, number, email, phone, date or file,
checked and saved as an answer), media, template, keywords, condition, set a value, delay, AI answer, AI sort, tag, hand
over to a person, end. Texts may use `{{message}}`, `{{contact.name}}`, `{{contact.phone}}`, `{{number}}`, `{{bot}}`,
`{{business}}` and every saved answer. AI steps ask the model through the engine (`records.ai()`), never directly.

A bot is a draft, live or paused. It goes live only without problems (no number, a step nothing leads to, an endless
circle, a text WhatsApp would refuse, a template it rejected or one with the wrong number of values, …). In test mode it answers only
its test contacts. Deleting a bot ends its runs.

**Published and changed.** What people save on a live bot (steps and settings) waits in `bot_drafts` and changes nothing
for customers until it is published; `values.draftAt` says that a bot has such changes. `publish` checks them, gives them
to the customers and counts a new `publishedVersion`; `discard` throws them away. Pausing a bot and switching it on again
leaves its changes unpublished. A bot that answers nobody and has no such changes is changed at once, and counts a new
version when it goes live. A test run and a copy take the bot as it is drawn.

## What it holds (`portal.json`)

| Module | What it is |
| --- | --- |
| `bots` | The bots: status, trigger words, numbers, test contacts, takeover hours. |
| `numbers` | The WhatsApp numbers connected in Integrations and the default bot of each. |
| `contacts` | The people who wrote, their tags and whether they opted out. |
| `messages` | Everything sent, with what became of it (filled by the reactions on deliveries). |
| `handovers` | Chats a bot gave to a person, with what the bot learned first. |

Beside them the server keeps `bot_flows` (the drawn steps), `bot_drafts` (unpublished changes), `bot_chats`, `bot_transcript`, `bot_runs`, `bot_inbox`
(30 days), `bot_log` (180 days), `bot_settings`, `bot_seen`, `bot_ai` and `bot_templates` (what Integrations tells about the WhatsApp
templates).

## API (`server/`, under `/api/o/{org}`)

Every member may use these unless marked (A): owners and admins only.

- `GET bots`, `GET bots/{id}`; (A) `POST bots`, `PUT bots/{id} {version, values, graph}`, `DELETE bots/{id}`,
  `POST bots/{id}/status {status}`, `POST bots/{id}/publish|discard {version}`, `POST bots/{id}/duplicate`. A bot is read
  with its unpublished changes: `{ bot, graph, issues, published: { version, at }, draft: { at, by } }`.
- `POST bots/check {values, graph}` (the problems of unsaved steps), `POST bots/{id}/test {graph, input}` (walks the steps,
  sends nothing), `POST bots/{id}/start {phone, number, name}`.
- `GET numbers`; (A) `PUT numbers/{id} {bots, defaultBot}`.
- `GET templates?q=` (the WhatsApp templates Integrations knows, those that may be sent first).
- `GET chats?view=all|waiting|quiet|bot&q=&number=&page=&pageSize=`, `GET chats/{id}?before=`,
  `POST chats/{id}/reply {text, mediaUrl, mediaType, template}`, `POST chats/{id}/pause {hours}`,
  `POST chats/{id}/release`.
- `GET waiting-chats` (the newest 30 chats that wait: `{ items: [{ id, name, phone, why, since, note, new }], total, new }`),
  `PUT waiting-chats {seenAt}` (this person has seen them until then).
- `GET report?from=&to=&offset=&bot=`: see Analytics below.
- `GET runs?status=&bot=&q=`, `GET runs/{id}`, `POST runs/{id}/cancel`.
- `GET log?type=&q=`; (A) `GET tool-log?outcome=&q=` (what AI assistants did through MCP).
- `GET bot-settings`; (A) `PUT bot-settings {stopWords, startWords, stopText, startText, takeoverHours, version}`.

Open pages hear `agents.chat {chat, waiting, rings}` on the live stream when a chat moves; `rings` when it just came
into the queue.

## Analytics (`report.rs`)

`GET report` counts the conversations that started in a range of days (the last 30 when left out, at most 366; `offset`
is the minutes the days are ahead of UTC): people, chats, and how the runs ended, in total, per day and per bot. A run is
**finished**, **given to a person**, **abandoned** (no answer in time, no answer the bot understands, or an opt-out),
**failed**, **stopped** (by a person or another bot) or still going on; `rate` is the share of the ended ones that finished
or were given to a person. `ai` counts what the AI steps asked the model (`bot_ai`, kept 400 days): calls, failures, time
and tokens. With `bot` the answer has `steps`: how many people reached each step of the bot as it is drawn now, and how
many conversations were lost there. Steps are counted from the runs, which remember where they were (`seen`). Runs in
test mode are left out.

## Events

In: `integrations.inbound-messages.created`, `integrations.numbers.created|updated|deleted`,
`integrations.templates.created|updated|deleted`, `integrations.deliveries.created|updated` (source `agents.messages:<id>`).

Out: `agents.messages.created` (Integrations sends it; buttons and lists go as objects), `agents.handovers.created` (a
chat needs a person), and the usual record events of the modules.

## MCP tools

`list_bots`, `get_bot`, `create_bot`, `save_bot`, `publish_bot`*, `discard_bot_changes`*, `set_bot_status`*, `duplicate_bot`, `delete_bot`*, `test_bot`,
`start_bot_for_contact`*, `list_bot_numbers`, `link_number_bots`, `list_whatsapp_templates`, `list_chats`, `get_chat`, `reply_in_chat`*,
`pause_bots_in_chat`, `release_chat`, `list_bot_runs`, `get_bot_run`, `get_bot_report`, `cancel_bot_run`, `list_bot_events`,
`get_bot_settings`, `save_bot_settings`. Those with * ask for confirmation. The permissions are those of the API.

## Pages (`web/src/`)

Bots (list and builder: `Bots.tsx`, `Builder.tsx`, `Canvas.tsx`, `flowKinds.tsx`), numbers, live chats, the bell of who waits (`Waiting.tsx`), analytics (`Report.tsx`), runs, the event
log with the AI tools' log, and settings. The tests are beside them.

## Checks

From `core/platform`: `cargo clippy -p portal-agents --all-targets -- -D warnings`, `cargo test -p portal-agents` (needs
MongoDB, `TEST_MONGODB_URI`), `npx vitest run --root portals/agents/web --coverage`, `npm run build -w portals/agents/web`.
