# Communications portal

`communications.dashapp.cloud`: everything the organization says to people (email, SMS, WhatsApp, Slack, sign-in
codes and calls) and the logs of it. Nothing is sent from here: a message, Slack message or OTP request is saved
with status `queued`, Integrations sends it through the organization's connection, and a reaction copies the result
(status, provider, reference, error, link) back onto the record.

## Sections

| Group | Section | Kind | What it does |
| --- | --- | --- | --- |
| Messaging | Dashboard | custom (`dashboard`) | Everything sent on every channel over days someone chooses, against the period before: delivered, read, failed, cost, templates, why messages failed, monthly targets, and warnings about a channel that is stuck or keeps failing. Each person arranges the widgets. |
| Messaging | Sending rules | custom (`sending-rules`) | Per channel: stop everything, the most messages in 24 hours and per person in 7 days, a monthly target, and what each kind of message costs when the provider does not say. Admins change them. |
| Messaging | New message | custom (`compose`) | An email, SMS or WhatsApp message to up to 200 people, each with a message of their own: typed, from a template, or from a WhatsApp template the provider approved; copies, an answer address, files, a header picture, now or at a set time. The server checks it first: who gets it, who opted out, the cost and a preview. |
| Messaging | Campaigns | custom (`campaigns`) | One message for a list of up to 10,000 people, pasted or read from a CSV whose columns fill its variables: checked first (who it reaches, who opted out, what is missing, the cost, how many days it takes), tested on one address, then sent now, at a set time or every few days; paused, resumed, cancelled, copied, and its failed messages sent again. More than 200 people needs an owner or admin. |
| Messaging | Notices by email | custom (`notices`) | Which notices of the other portals are also emailed, a switch for each kind, with a preview. Admins change them. |
| Messaging | Announcements, Outbox, All templates | module | Plain records; the Outbox is the `messages` module. |
| Email | Email dashboard | custom (`email-dashboard`) | Attempts, recipients, sent, skipped and failed over 1, 7 or 30 days; why nothing went out; templates that did not deliver; addresses failing again and again; warnings about email that waits or fails. |
| Email | Email templates | custom (`email-templates`) | Templates in HTML, or made of blocks (heading, text, button, picture, line, space, columns) that are dragged into place, with a header/footer fragment, footer note, variables with samples, live preview, save while typing, an AI writer, test send to one address, use counted from the log. Ready-made templates can be added and put back as they were. |
| Email | Fragments | custom (`fragments`) | Reusable headers and footers, with a preview and the templates that use each (and a dialog to choose them). One in use cannot be deleted. |
| Email | Email logs | custom (`email-logs`) | Every email by status, with its steps, how long it took to go out, what a failure means and what to do, its HTML and values; failed, skipped and cancelled ones can be queued again, and those that did not go out yet cancelled, one or many. |
| Email | Mail preferences | custom (`mail-preferences`) | Opt-outs by category and source, one person's preferences today, a change recorded by hand, the change log. |
| Email | Mail automation | module (`mailboxes`) | Mailboxes and the queue their mail opens; the mailbox itself is connected in Integrations. |
| WhatsApp | WhatsApp dashboard | custom (`whatsapp-dashboard`) | The same dashboard for WhatsApp alone. |
| WhatsApp | WhatsApp templates | custom (`whatsapp-templates`) | Header, message, footer and buttons with samples, seen as a phone shows them in light and dark; a test to one number. Approval happens at the provider. |
| WhatsApp | Provider templates | custom (`whatsapp-approved`) | The templates as the provider has them, with the approval, the reason of a refusal and a preview; an approved one opens in New message. |
| WhatsApp | WhatsApp logs | custom (`whatsapp-logs`) | Every message with its steps and cost, seen as the person saw it. |
| Slack | Slack workspace | custom (`slack`) | Channels, each channel's messages and a composer that queues a post. |
| Slack | Slack logs | custom (`slack-logs`) | Everything posted or tried, and where it came from. |
| OTP | OTP logs, OTP analytics | custom (`otp-logs`, `otp-analytics`) | Each code asked for; per-day traffic over up to 31 days. |
| Calls | Calls dashboard | custom (`calls-dashboard`) | Each carrier's calls, answer rate, talk time and cost; the AI agent's latency (average and 95th percentile). |
| Calls | All calls, Event log | custom (`calls`, `call-events`) | Calls in and out, by direction, carrier and number, with recording, searchable transcript and what happened step by step; a running call updates by itself. Placed calls are created by a reaction to Integrations' call deliveries, and each change of a call writes an event. |

Every log page has tabs with counts, a time window, search, saved views, a column chooser and export. Owners and admins can
delete rows, or everything older than an age; rows still on their way always stay.

Every message obeys the mail preferences on its way to `queued`, whoever queues it (a person, a retry, another
portal's campaign): people who switched its category off are taken out of the recipients, and a message nobody is left
for is logged as `skipped` with the reason, which the source portal's reaction copies back. Email goes by the address,
WhatsApp by the number on the change (with or without the country code); required categories are always sent.

It also obeys the sending rules of its channel (`outbox.rs`): a stopped channel or a full day puts it on `held` with the
reason, and a schedule lets held messages go, oldest first, once there is room. A sign-in code never waits: it passes the
daily limit, and is skipped when the channel is stopped. A person over the weekly limit is taken out of the recipients.
A message stays at the furthest step it reached (read never goes back to sent), and gets its cost from the rates when the
provider gives none.

A message can also be `scheduled` (it goes at `sendAt`) and `cancelled` (before it went out). While Integrations tries again after
the provider could not be reached, the message stays `queued` with `nextTryAt` and shows as "Trying again". The moments the
provider reports (`sentAt`, `deliveredAt`, `readAt`) are copied onto it and never taken away.

An email may carry `cc`, `bcc`, `replyTo` and files; a WhatsApp message `templateLanguage` and `mediaUrl` (`envelope.rs` checks
them for every sender). Copies obey the opt-outs too. Files are given to Integrations as addresses that work for 3 days.

An email to one person gets that person's own unsubscribe link: where the template writes `{{unsubscribe_url}}`, and as a
line at the end of a marketing email that has none. The link opens the public page below. Every email of a kind people may
switch off also gets `unsubscribeUrl`, the one-click address mail apps show as "Unsubscribe".

A campaign (`campaigns.rs`) is a record with its message as JSON; its people wait in the collection `_campaign_people`
(`roster.rs`), which no record route reads. A schedule writes their messages a batch at a time, so they obey the opt-outs and
sending rules like any other, and nobody gets one twice. A code cannot be sent as a campaign.

A template made of blocks keeps them in `design`; `design.rs` checks them and writes `body` from them on every save (tables and
inline styles, text escaped, links only to https, mailto, tel or a variable). HTML changed by hand empties `design`.

The general fragment, as long as it has its ready-made text, gives way to the organization's brand (Admin, Branding): the email
and its footer sentence go into the same frame as the emails Integrations dresses, in previews too (`library::as_sent`). A
fragment somebody changed or wrote is their design and stays.

Carrier, WhatsApp, MSG91 OTP and Slack credentials are connections in Integrations, not settings here.

## Messages that carry a code

Whoever reads a sign-in code, a gift card code or a link that signs a document could use it, so nobody reads such a message
here (`secrets.rs`). It is marked `secret` when it is written, and that mark cannot be taken off:

- by its sender, with `secret: true` in the values of the event that asks for it (this is what a portal should do);
- by the reactions of `portal.json`, for the kinds of notice that always carry one (`ecomm.notices` of the kinds code,
  gift-card and cart, `legal.notices` of the kinds signature and copy,
  `bookings.notices` of every kind but team, `crm.survey-mails` of the kind code, and all of `hr.mails` and `tech.mails`);
- else by its category (authentication), or by a code or a personal link in the text of a message that is not marketing.

Its text never enters the record: `body`, `variables` and `attachments` (a file opens for whoever has its address) stay empty and the subject says only what it is. The text waits in
`_secret_texts`, which no route, export or tool reads. When the message is sent its status is `sending` (Being sent) instead
of `queued`; the portal hears its own event, gives Integrations the text in one event and erases it. A message that ends
another way (skipped, cancelled, deleted) loses its text at once, and a schedule sees to what was missed. It cannot be sent
again by hand. Messages from before this rule are gone through when the portal starts and hourly for three days. For every
message `body` and `variables` are private fields: generic MCP tools, webhooks, workflows and the index of Intel leave them out.

## The outbox of every portal

Other portals never send. They queue a record, and a reaction here turns it into a `messages` (or `slack-messages`)
record with status `queued`; Integrations sends it, and the source portal's own reaction on
`communications.messages.updated` / `communications.slack-messages.updated` finds its record through the message's
`source` and copies the result back.

| Queued in | Becomes |
| --- | --- |
| `support.outbox` (status queued) | email, SMS, WhatsApp: `messages` (category support); Slack: `slack-messages` |
| `legal.notices` | an email in `messages` (category legal) |
| `analytics.deliveries` | an email in `messages` (reports and alerts) |
| `finance.alert-messages` | email, WhatsApp: `messages` (category billing); Slack: `slack-messages` |
| `ecomm.notices` (status queued) | email: `messages` (category transactional) |
| `bookings.notices` (status queued) | email, WhatsApp: `messages` (category transactional; codes authentication) |
| `website.notices` (status queued) | email: `messages` (transactional, marketing or internal, as the notice says) |
| `hr.mails` (status queued) | email with its file: `messages`, always hidden (the category HR names: transactional, or authentication for codes and sign-in help); written by `notices::letter`, since HR keeps no records of them |
| `tech.mails` (status queued) | email: `messages`, always hidden (authentication for codes, transactional for addresses to confirm, incidents and release notes); written by `notices::letter` too |
| `crm.survey-mails` (status queued) | email: `messages` (kind code: authentication, hidden; kind copy: transactional) |
| `analytics.alert-messages` (channel slack) | `slack-messages` |
| `logs.alert-messages` | email, SMS, WhatsApp: `messages` (category internal); Slack: `slack-messages` |
| `ai.limit-alerts` | an email in `messages` |
| `crm.broadcast-messages` | `messages` on the broadcast's channel (category marketing, origin campaign) |
| `marketing.tasks` (kind email or whatsapp, status queued: sequence steps) | `messages` to `toEmail` / `toPhone` (category marketing, origin automation); the result sets the task's status, `doneAt` and `note` |

An event can arrive twice. The second one finds its message, and one that is no longer `queued` stays as it is, so nothing
goes out twice.

## Notices by email (`notices.rs`)

| Event | Emailed to | Kinds |
| --- | --- | --- |
| `employee.notices.created` | the employee | leave, salary, bank, target, expense; and what only tells (request, growth, record, checklist, news), unless the person switched notifications off |
| `hr.candidates.updated` | the applicant | interview (and another day for it), offer, not this time; each off until an admin switches it on, the note on why never sent |
| `admin.member-changes.created`, `.updated` | the person it is about | invited, access changed, suspended, restored, removed |
| `admin.approvals.updated` | who asked (not when they decided it themselves) | approved or denied |
| `tech.login-verifications.updated` | who could not sign in | an exception was approved (until when) or rejected, with the note |
| `tech.deletion-requests.created`, `.updated` | whose account it is | the request came in, was done, refused or taken back |
| `integrations.alerts.created` | every owner and admin | a connection stopped, works again, has a low balance or expires soon |

Each is sent once. The email uses the organization's template with the kind's name (`employee_notice`, `employee_update`, `applicant_interview`, `applicant_offer`, `applicant_rejected`, `member_invited`,
`member_access`, `member_suspended`, `member_restored`, `member_removed`, `approval_decided`, `sign_in_exception`, `account_deletion`,
`connection_alert`) when it has one, else the ready-made text; a template switched off stops it. Reasons and review notes are never in the email, nor any
amount the notice itself does not show.

`integrations.templates.created`, `.updated` and `.deleted` keep the list of the provider's WhatsApp templates
(`whatsapp-catalogue`, `catalogue.rs`).

## API (`server/src/routes.rs`, under `/api/o/{org}`)

Every route needs a member of the organization in this portal.

| Route | Does |
| --- | --- |
| `GET email/dashboard?days=` | The dashboard over 1 to 90 days (default 7) from the `messages` log. |
| `GET email/usage` | Sent, skipped and failed per template, with the last send and attempt. |
| `POST email/render` | `{ body, subject, fragment, footerNote, vars }`: the HTML through the fragment, with errors and warnings. With `design` (blocks) instead of `body` it also answers the `body` they make; 422 says which block is wrong. |
| `POST email/templates/{id}/test` | `{ to, vars }`: one address only (422 otherwise); queues `[Test] subject` with origin `test`. |
| `POST email/send` | `{ template, to, vars, language }`: queues the email, or logs it skipped (template off, opted out) or failed (no template, no address, render error, over 10,000 characters). |
| `POST preferences` | Records a change; a WhatsApp one needs the `phone` it is about, required categories cannot be switched off, a mangled ref is dropped. |
| `GET preferences/summary?days=&channel=` | Opt-outs and opt-ins by category and source over 1 to 365 days (default 30). |
| `GET preferences/person?email=&channel=` | One person's categories today and their changes, newest first. |
| `GET otp/analytics?start=&end=&today=` | Per-day OTP counts and totals; the window is checked (field errors). |
| `GET calls/stats?days=` | Per-carrier stats and AI latency over 1 to 366 days (default 30). |
| `GET slack/summary` | Slack messages by status and origin. |

The logs, dashboards, rules and ready-made templates (`desk.rs`):

| Route | Does |
| --- | --- |
| `GET logs/{module}` | A page of `messages`, `slack-messages`, `otp-logs`, `calls` or `call-events`: `q`, `f.<field>`, `eq.<text field>`, `from`, `to`, `sort`, `dir`, `page`, `pageSize`, with the count of each status. |
| `POST logs/{module}/delete` | Owners and admins: `{ ids }` or `{ before, channel }`, at most 200 a call; answers `{ deleted, kept, remaining }`. |
| `POST messages/retry` | `{ ids }`: queues failed, skipped and cancelled messages again, and says why one cannot go. |
| `POST messages/cancel` | `{ ids }`: stops messages that did not go out yet, and says why one cannot be. |
| `GET compose` | What a message can start from: the templates in use with their variables, and the fragments. |
| `POST compose/check` | A message (`compose.rs`): who gets it, errors by field, warnings, cost, preview; saves nothing. |
| `POST compose/send` | Writes it, one message per person, queued or scheduled; 422 with the errors by field. |
| `GET campaigns`, `POST campaigns` | The campaigns with their numbers; a new draft `{ name, message, people, addPeople, sendAt, repeatDays }`. |
| `GET campaigns/{id}`, `PUT campaigns/{id}`, `DELETE campaigns/{id}?version=` | One with the first people of its list; `{ version, campaign }` changes a draft; deletes one that sends nothing any more. |
| `GET campaigns/{id}/check`, `POST campaigns/{id}/test` | What is wrong, who it reaches, cost and preview; `{ to }` sends one person's message to another address. |
| `POST campaigns/{id}/do/{action}` | start, pause, resume, cancel, retry or copy. |
| `GET whatsapp/catalogue?status=&q=` | The provider's templates and how many there are of each approval. |
| `GET notices`, `PUT notices/{kind}`, `GET notices/{kind}/preview` | The notices sent by email; admins switch one on or off with the version they read; what it looks like. |
| `GET messages/{id}/delivery` | Its steps, how long it took to go out, what a failure means, and whether it can be queued again. |
| `GET traffic?channel=&from=&to=` | The dashboard's numbers, the period before, and warnings. |
| `GET sending-rules`, `PUT sending-rules/{channel}` | The rules; admins save them with the version they read. |
| `GET library`, `POST library` | The ready-made templates and which are here; adds the missing ones. |
| `POST library/templates/{id}/reset`, `POST library/fragments/{id}/reset` | Puts a ready-made one back as it was. |
| `POST library/fragments/{id}/connect` | `{ templates, allWithout, dryRun }`: which email templates use it. |
| `POST library/draft` | The AI writer: a subject and body; saves nothing. |
| `POST library/templates/{id}/test-message` | A WhatsApp or SMS template to one number. |

Public, without signing in: `GET` and `POST /api/t/{token}` (kind `preferences`, `preferences.rs`), shown at
`/s/{token}` by `PublicPreferences.tsx`: a person switches each kind of email on or off and may say why. `GET
/api/attachment/{token}` gives a file of an email for 3 days; `POST /api/unsubscribe/{token}?c=<category>` is the one-click
unsubscribe of mail apps (opened in a browser, it shows the page instead).

## MCP tools (`mcp.rs`)

Reads: `search_message_log`, `get_message_delivery`, `get_messaging_dashboard`, `get_email_deliverability`,
`get_email_template_usage`, `preview_email`, `get_sending_rules`, `list_starter_templates`, `get_person_preferences`,
`get_preference_summary`, `get_otp_analytics`, `get_call_statistics`, `get_slack_summary`, `check_message`,
`list_provider_templates`, `get_notice_rules`, `preview_notice`, `list_campaigns`, `get_campaign`, `check_campaign`.

Writes (with a reason): `install_starter_templates`, `connect_fragment`, `draft_email`, `record_preference_change`, `save_campaign`,
`design_email_template`; and, only
after the person confirms, `retry_messages`, `delete_log_rows`, `send_template_email`, `send_template_test`,
`update_sending_rules`, `reset_to_original`, `send_message`, `cancel_messages`, `update_notice_rule`,
`send_campaign_test`, `change_campaign`, `delete_campaign`. The records of every module have the engine's own tools.

The calculations live in `rules.rs` with unit tests; `tests.rs`, `desk_tests.rs`, `compose_tests.rs`, `campaigns_tests.rs`,
`design_tests.rs`, `notices_tests.rs` and `secrets_tests.rs` run the routes end to end against MongoDB
(`TEST_MONGODB_URI`).

## Web (`web/src`)

One file per custom page with a `*.test.tsx` next to it; `schemas.ts` holds the form rules (the same messages the
server uses), `api.ts` and `deskApi.ts` the calls, `LogTable.tsx` the table every log page shares, and
`MessageFields.tsx` the fields of a message that New message and Campaigns share. Run the tests with `npx vitest run --root portals/communications/web` from
`core/platform`.
