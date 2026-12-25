# Logs portal

An audit trail of every change in every portal, the apps' telemetry and errors, blocked requests, message and payment logs, and alerts when something happens too often (logs.dashapp.cloud).

- `portal.json`: the records. It subscribes to every event (`subscribe: ["#"]`, `store: "audit"`), so the Events page shows every change in every portal. Modules: telemetry logs, blocked requests, message logs, payment logs, campaign logs, campaign recipient logs, alert rules and raised alerts.
- `server/`: the `portal-logs` crate. The engine plus an extension: `find.rs` (search and delete), `intake.rs` (keys and the public API), `mask.rs` (what must not be kept), `groups.rs` (errors that are the same one), `own.rs` (DashApp's own errors), `blocked.rs` (blocked requests), `campaigns.rs` (campaign logs), `payments.rs` (payment logs), `settings.rs` (what is kept, the daily clean-up), `alerts.rs` (the rules, every minute), `figures.rs` and `monitor.rs` (Monitoring), `import.rs` (a logs file), `mcp.rs` (tools).
- `web/`: the portal's pages. The custom sections are in `web/src/`; every list of logs is one table, `LogsTable.tsx`.

## Reactions

- `integrations.deliveries.created` / `.updated` (email, SMS, WhatsApp): a message log row, kept up to date with the delivery's status, with the template it used.
- `communications.messages.created` / `.updated` to `skipped`, and `communications.messages.created` already `failed` (an email, SMS or WhatsApp message that could not be made: no such template, no address, a text that does not fit): a message log row with the reason. A message nobody sent never reaches Integrations; the ones that were sent, and the ones that failed at the provider, come from the deliveries, not from here.
- `<portal>.blocked-requests.created` from the rate limiter in every portal ("Rate limits" in `core/platform/README.md`): a blocked request, in the organization whose rules they are. Nobody writes one by hand.
- When a message goes out, its cost is written on the log (`server/src/cost.rs`), from the prices in Settings: one for a channel, a calling code (the longest that fits wins) and a kind of WhatsApp message (`category`: `marketing`, `utility`, `authentication` or `service`, which Integrations puts on its deliveries), where the code counts before the kind. A kind that is only known with the delivery report finds its price then. A later price changes no older log; a WhatsApp message that fails after all costs nothing. Logs from before a price was set have no cost.
- `finance.payments.created` / `.updated` (`payments.rs`): a payment log row for every payment, kept up to date: waiting (`created`), `captured`, `failed`, `partially-refunded` or `refunded`, with the amount, gateway fee, what was given back, the gateway reference and the error. An invoice that is paid has its payment, so it is logged once.
- `marketing.campaigns.*`, `marketing.campaign-recipients.*`, `crm.broadcasts.*`, `crm.broadcast-messages.*` (`campaigns.rs`): one campaign log for each campaign and one recipient log for each person it was sent to. The counts of a campaign (waiting, sent, delivered, read, failed, skipped, opened, clicked, unsubscribed) move with its people, one count from the old state to the new, so the same event twice counts once. A message written to one lead by hand belongs to no campaign. A person told of before the campaign starts the campaign's row, and the campaign fills it in later. These rows cannot be deleted; they follow the campaigns.
- Communications: what became of a raised alert's message (its status, when it was sent, the error).

## Extension API (`/api/o/:org/...`)

| Route | What it does |
| --- | --- |
| `GET monitoring?days=` or `?from=&to=` | Telemetry by level and day with the noisiest errors, delivery rates and cost per channel, payment success, blocked requests per rule, events per portal, refunds, accepted policies and AI use counted from those events (`happened`), how often each enabled alert rule matched and told somebody, the period before, and the targets. At most 366 days. Any member. |
| `POST logs/{module}/search` | `telemetry`, `message-logs`, `payment-logs`, `campaign-logs` or `campaign-recipient-logs` (filter the people of a campaign by its `campaign` key) by words (`q`), `filters` on any field, `sort`, `page` and `pageSize`. Answers `{ items, total, page, pageSize, at }`, and `totals` per status for payments. Any member. |
| `POST logs/{module}/delete` | `{ ids }` (at most 1,000), or the words and filters of a search with its `at` as `before`: logs that came in later stay. Payments and campaign logs cannot be deleted. Owners and admins. |
| `POST telemetry/import` | Load a logs file (the explorer's export, `{ dashapp_logs_export: 1, ... }`, or a plain list) into telemetry. Logs keep their `logId`, so the same file loads once; a file with one unreadable log is refused whole. Owners and admins. |
| `GET log-settings`, `PUT log-settings` | Which levels are kept and for how many days (0 is for ever), how long message logs stay, what messages cost (`messagePrices`), and the targets of Monitoring. Members read; owners and admins save. |
| `GET log-keys`, `POST log-keys`, `DELETE log-keys/{id}` | The organization's API keys, at most 25. A key is shown once, when it is made; only its hash is kept. A key that sends may name the `sites` it works on. Owners and admins. |
| `GET error-groups?status=&q=&app=&environment=&sort=&page=`, `GET error-groups/{id}` | Errors that are the same one: how often, first and last, how many people, releases, state; one with its stack, its last 30 days and its newest logs. Any member. |
| `PUT error-groups/{id}` `{ status, note }`, `POST error-groups/{id}/bug` `{ title, severity, description }` | Resolve, ignore or open again; ask the Tests portal for a bug, once until it is resolved and comes back (409). Any member. |
| `POST own-errors` | What broke on a page of this portal, from its own web app. Any member, 20 calls a minute. |
| `GET own-errors`, `GET`, `PUT own-errors/{id}`, `POST own-errors/{id}/bug` | DashApp's own errors, like error groups. Platform admins only. |
| `GET blocked-stats` | What the rate limits refused and what watching rules would have refused in the last 24 hours: per hour, by rule, caller and portal. Any member. |
| `GET alerts/now` | Every rule with what it counts now, what is usual and when it last told somebody. Any member. |
| `POST alerts/{id}/test` | Sends one rule's message now, marked as a test. Owners and admins. |

## Public API (with a key)

The key goes in `x-api-key` or `Authorization: Bearer`. It decides the organization.

| Route | What it does |
| --- | --- |
| `POST /api/logs/v1/ingest` | `{ logs: [...] }` from an app or a web page, with a key that sends. Answers 202 `{ saved, skipped, refused }`. A `logId` is saved once, and levels that are off are dropped. A call holds 500 logs and 256 KB; 300 calls a minute from one address and 6,000 for one organization. A key with `sites` works on those websites only (`Origin`). |
| `GET /api/logs/v1/logs` | Logs for another tool, with a key that reads, never from a web page: `q`, `level`, `environment`, `app`, `since`, `until`, `limit` and `after` (the `next` of the answer before). |

## What is never kept

Before a log is stored, also from an imported file, `mask.rs` strikes out: values under names such as password, token, cookie or API key, in structured data and in text (`password=…`); sign-in headers, signed tokens, private keys and keys of well-known services; emails, sign-ins and secrets in web addresses; card numbers.

## Error groups

Every error an app sends gets a fingerprint of its app, name, component and message without numbers, and is counted on its group: times, people (only a hash of each), releases, environments, first and last. A group is `open`, `resolved` or `ignored`. A resolved one that happens after it was resolved opens again by itself; an ignored one keeps counting, but no rule minds it. Groups go when their last error is older than errors are kept. Imported files make no groups.

DashApp's own errors are groups too, in a place of their own that only platform admins see. They come from this portal's pages (`POST own-errors`), from `<portal>.screen-errors.created` events of other portals, and from `<portal>.server-errors.created` when a portal's server answered 500, panicked, or could not handle an event, job or schedule (see "DashApp's own errors" in `core/platform/README.md`): `{ values: { errors: [{ name, message, stack, component, page, release }], person } }`, where `person` is a hash and the event's organization is `platform`. They stay 90 days. Phone apps tell theirs through the Mobile Apps portal (`mobile.screen-errors.created` with `platform` `android` or `ios`); the first line of the stack names the app, its organization, the phone and its system.

## What is kept

Until an organization saves its own settings, logs of the apps stay 365 days and message logs stay for ever. The clean-up runs once a day. Payment logs are never removed.

The payment logs add up the payments found above the table (per status, the gateway fees and what was given back). **Export** offers CSV, Excel and PDF: the PDF opens the browser's Print dialog with the totals on its first lines, and the dialog saves it as a PDF.

## Alerts

A rule watches events that fit a pattern, logs of the apps (by level, environment and app), one kind of error (the one seen most), new kinds of errors (also resolved ones that came back), or messages that fail. It tells when it counts so many within 5 minutes to a day, or when the count rises by so many percent over the average of the 24 periods before. Then it stays quiet for as long as the rule says. An alert is an `alert-messages` row in the state `queued`, one for each address (`copy` marks all but the first): the Communications portal sends it and reports back. The portal's own alert events are never counted.

## Events it publishes

- `logs.error-reports.created`: a kind of error an app sent, once per fingerprint in a call, with `count` in this call, and the group's `total`, `people`, `status`, and whether it is `new` or came back (`again`).
- `logs.error-decisions.created`: somebody resolved, ignored or opened an error again.
- `logs.bug-requests.created`: somebody asks for a bug of an error; the Tests portal opens it.
- `logs.alert-messages.created`: an alert to send.
- `logs.cleanups.created`: who deleted how many logs, and which.
- `logs.settings.created`: somebody changed what is kept.
- On the organization's live stream, `logs.arrived`: how many logs an app just sent.

## MCP tools

| Tool | Who |
| --- | --- |
| `search_logs`, `log_figures`, `alerts_now`, `log_settings`, `error_groups`, `error_group`, `decide_error_group`, `open_error_bug` | Every member |
| `send_test_alert`, `log_keys`, `make_log_key` | Owners and admins |
| `delete_logs`, `save_log_settings`, `revoke_log_key` | Owners and admins, with `confirm: true` |

## Who may read what

Owners and admins can let a member only read here, or open only some pages ("Who may do what" in the account menu, or `set_member_access` over MCP). Every page may be given alone except API keys and Settings; the routes each page needs are its `paths` in `portal.json`. Someone who only reads can still search: `POST logs/{module}/search` only asks.

## Who writes what

Telemetry, message logs, payment logs, campaign logs, campaign recipient logs and raised alerts are `"writes": "extension"`: only the import, the public API, the reactions and the extension write them. The generic records API and MCP refuse (403). Blocked requests and alert rules are plain records.

## Tests

- Rust (`server/src/tests.rs`, `service_tests.rs`, `group_tests.rs`, `campaign_tests.rs`): campaign logs and their counts, payments of every state, skipped messages, error groups and DashApp's own errors, importing, monitoring and its periods, searching and deleting (filters, other organizations, members), keys and the public API, settings and the clean-up, alert rules, their quiet time and tests, and the MCP tools.
- Web: every page and state, 100% covered (`npx vitest run --coverage`).
