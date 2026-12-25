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
| Messaging | Announcements, Outbox, All templates | module | Plain records; the Outbox is the `messages` module. An announcement has a category (general, policy, event, reminder, urgent) and a "Shown until" day: the Employee portal lists it, and tells people of it, only until that day. |
| Email | Email dashboard | custom (`email-dashboard`) | Attempts, recipients, sent, skipped and failed over 1, 7 or 30 days; why nothing went out; templates that did not deliver; addresses failing again and again; warnings about email that waits or fails. |
| Email | Email templates | custom (`email-templates`) | Templates in HTML, or made of blocks (heading, text, button, picture, line, space, columns) that are dragged into place, with a header/footer fragment, footer note, variables with samples, live preview, save while typing, an AI writer, test send to one address, use counted from the log. Ready-made templates can be added and put back as they were. |
| Email | Fragments | custom (`fragments`) | Reusable headers and footers, with a preview and the templates that use each (and a dialog to choose them). One in use cannot be deleted. |
| Email | Email logs | custom (`email-logs`) | Every email by status, with its steps, how long it took to go out, what a failure means and what to do, its HTML and values; failed, skipped and cancelled ones can be queued again, and those that did not go out yet cancelled, one or many. |
| Email | Mail preferences | custom (`mail-preferences`) | Opt-outs by category and source, one person's preferences today, a change recorded by hand, the change log. |
| Email | Mail automation | custom (`mailboxes`) | The inboxes that are read for new emails: connected or not, when last read, the last error, and what Support does with their mails. Owners and admins connect one by signing in at Google or Microsoft, add another, read one now, stop reading and disconnect. |
| Email | My mailboxes | custom (`my-mailboxes`) | Every member connects their own Gmail or Microsoft mailbox to send emails from, tests it, chooses the one that is used and disconnects it. |
| Email | Warm-up | custom (`warmup`) | A pool of up to 100 mailboxes (a connected Gmail mailbox, or an email sender that only sends) that send each other short, different, AI-written mails and answer some of them, a little more each day, so mail providers learn to trust them. Tabs: a dashboard (health, statuses, where mail landed, a chart per day, sending domains), the mailboxes (switch on or off, own daily limit, reply rate and languages, **Run now**, remove), the log (search, kind, status and where it landed), the sending domains (SPF, DKIM, DMARC, MX and three blocklists, score out of 100, what to fix, check again) and the plan. Owners and admins only. |
| WhatsApp | WhatsApp dashboard | custom (`whatsapp-dashboard`) | The same dashboard for WhatsApp alone. |
| WhatsApp | WhatsApp templates | custom (`whatsapp-templates`) | Header, message, footer and buttons with samples, seen as a phone shows them in light and dark; a test to one number. **Send for approval** hands one to WhatsApp through a connection, and the template follows what WhatsApp decides, with the reason of a refusal. |
| WhatsApp | WhatsApp numbers | custom (`whatsapp-accounts`) | Each connection: the number, its quality, how many new people it may write to a day, the credit left and what is wrong with it. Owners and admins check one now, ask what became of messages without news, and read its templates again. |
| WhatsApp | WhatsApp scenarios | custom (`whatsapp-scenarios`) | An approved template that goes out by itself when something happens in another portal, to the person it is about or to numbers of the team, with a preview, how many went out and a switch. **Ready-made** has a text for everything that can start one and sends the ticked ones for approval in one press. |
| WhatsApp | Provider templates | custom (`whatsapp-approved`) | The templates as the provider has them, with the approval, the reason of a refusal and a preview; an approved one opens in New message. Owners and admins can delete one at the provider. |
| WhatsApp | WhatsApp logs | custom (`whatsapp-logs`) | Every message with its steps and cost, seen as the person saw it. |
| Slack | Slack workspace | custom (`slack`) | The workspace's channels, what the bot may not do there and how to let it, what was posted from here and what was said in Slack with its threads, and a composer that queues a post. Owners and admins create, rename, archive and invite. |
| Slack | Slack logs | custom (`slack-logs`) | Everything posted or tried, and where it came from. |
| OTP | OTP logs | custom (`otp-logs`) | Each code asked for, how it went out and what became of it; **Send a code**. |
| OTP | OTP analytics | custom (`otp-analytics`) | Asked for, verified, failed and expired per day over up to 31 days, and by channel. |
| OTP | Code rules | custom (`code-rules`) | Digits, minutes, wait, wrong codes, resends, codes per person an hour and the WhatsApp template; owners and admins change them, here or beside the log. |
| Calls | Calls dashboard | custom (`calls-dashboard`) | Each carrier's calls, answer rate, talk time and cost; the AI agent's latency (average and 95th percentile). |
| Calls | Numbers, Call routing | module (`call-numbers`, `call-routes`) | The organization's phone numbers with what each is for, and the rules for who takes an incoming call: the first agent of a list, the agent who last spoke to the caller, or each agent in turn, with a fallback. A rule for one number comes before one for every number. |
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
One written in [MJML](https://mjml.io) keeps its source in `mjml` the same way (`mjml.rs`, with the `mrml` crate): the body is the whole
document made from it, at most 10,000 characters, the fragment goes inside its `<body>`, and a source that cannot be read is refused with the reason.

The general fragment, as long as it has its ready-made text, gives way to the organization's brand (Admin, Branding): the email
and its footer sentence go into the same frame as the emails Integrations dresses, in previews too (`library::as_sent`). A
fragment somebody changed or wrote is their design and stays.

Carrier, WhatsApp, MSG91 OTP and Slack credentials are connections in Integrations, not settings here.

## Questions to a provider (`asks.rs`)

What a person waits for and only a provider can answer goes to Integrations as `communications.provider-requests.created`
(`kind`, `args`) and comes back as `integrations.provider-answers.created`. Integrations does each once, however often its
event comes, and starts nothing older than 35 seconds; here the person waits at most 50. Both events are `secret`, and the
answer is erased when it was read.

## Slack workspace (`slack.rs`)

Refresh from Slack brings `slack-channels` in line with the workspace, and a schedule does it every hour once somebody did. A
channel is found by its id, else by its name; purpose, alerts and Active stay as they were chosen here. What is gone from
Slack is marked archived, but only when the list was whole and the bot may see channels of that kind. The topic of a private
channel is not kept. What is said in a channel is read from Slack each time and not stored; a private channel only by owners
and admins, and never a conversation between people. Who posted a message from here may change or delete it in Slack, and
owners and admins every message of the bot; a deleted one stays deleted in the log whatever is reported later. A post may answer in a
thread (`thread`, Slack's moment of the message), go under a name and picture of its own (`senderName`, `senderIcon`) and have a
Block Kit layout (`layout`).

## WhatsApp numbers, approval and scenarios (`whatsapp.rs`, `scenarios.rs`, `ready.rs`)

Only official providers are used. Integrations looks at the connections, hands templates in and deletes them (see Questions to
a provider). Templates can be handed in through Meta, WAPI, Gupshup and AiSensy; those of WATI and Interakt are written in their
own dashboards, and the screen says so. What WhatsApp decides comes back with the list of the provider's templates and is copied
onto the template written here.

A scenario listens to events of other portals:

| From | What happens |
| --- | --- |
| `ecomm.orders` | placed, paid, shipped, out for delivery, not delivered, delivered, cancelled, money given back |
| `ecomm.returns`, `ecomm.customers` | approved, arrived, refused; an account made in the shop |
| `bookings.bookings`, `bookings.waitlist` | confirmed, another time, cancelled, completed; a place came free |
| `finance.invoices` | sent, overdue, paid |
| `finance.failed-payments`, `finance.refunds` | a payment failed, its claim was decided; a refund was paid |
| `finance.payouts`, `finance.withdrawals`, `finance.transfers` | paid; a withdrawal approved or refused |
| `support.tickets`, `support.callbacks` | opened, answered for the first time, resolved; a call back asked for |
| `hr.candidates` | invited to an interview, another day for it, an offer |

Returns, payments and payouts only say an email address. `_phones` (`phones.rs`) keeps the number Customers has for each
address, until the customer is deleted or no longer wants WhatsApp; without a number nobody is written to.

It is switched on only with an approved template whose variables are all filled. One happening sends one message per scenario
and number, however often its event comes (`_scenario_messages` remembers it for 90 days); an event that changes nothing that
counts sends nothing. The message is an ordinary one: opt-outs and sending rules hold, and it is in the log with origin
automation. Bookings can send WhatsApp texts of its own; switch one of the two off, or the guest gets both.

## Mailboxes (`mailboxes.rs`)

Integrations signs in, keeps the tokens and reads (its README, Incoming email); Support makes tickets of the mails and answers.
This page shows both side by side. The sign-in opens at the provider and comes back here; only the person who started it can
end it. Nothing is read before the provider's consent, and disconnecting gives the access back at Google and deletes the tokens.
A mailbox connected here goes with it; one connected in Integrations keeps its app's keys.

`support.mailboxes.created`, `.updated`, `.deleted` and `.restored` keep a copy of Support's rule for each address in the module
`mailboxes` (`"writes": "extension"`: rules are changed in Support). A rule saved before this copy existed appears when Support
saves it again.

## My mailboxes (`own_mailboxes.rs`)

Every member can connect up to five Gmail or Microsoft mailboxes of their own, through the organization's developer app, and send
from them: **Send through, My mailbox** in New message, and in the email window of a lead in the CRM. One of them is the usual
one, which is used. They are for sending only and nothing in them is read. The message carries the person in `sendAs`; only they
can write, change or send it again, everybody else can only cancel it. Opt-outs and sending rules hold as for any email. Campaigns
and typed texts of other channels cannot go this way. Who leaves the organization takes the mailboxes along.

## Email warm-up (`warmup/`)

A mailbox that is new, or has not sent for long, is not trusted: mail from it lands in spam. The warm-up makes a pool of
mailboxes write each other natural mails, find them, rescue what landed in spam and answer some of them, with a few more each
day. Every route and MCP tool of it is for owners and admins; nothing is checked for a plain member.

| Part | What it does |
| --- | --- |
| Pool | The module `warmup-mailboxes` (`"writes": "extension"`, one record per address, at most 100). A mailbox joins from an account of Integrations (`kind` gmail or smtp) and starts switched off. Each has on or off, its own most a day (0 sends nothing), reply rate and languages (empty follows the plan), a status, a health score and the last problem. |
| Plan | `_warmup_plan`, one document per organization: mails on the first day (1 to 100), more each day (0 to 10), the most a day (at least the start, at most 100), the share answered (0 to 100), weekdays only, the sending window and its time zone, the Gmail label of the pool's mail, the languages, and the failed share at which a mailbox pauses itself (1 to 50). The tag is put in every mail so receivers find it; a new tag only changes new mail. |
| Round | The schedule `communications.warmup` runs every 5 minutes (lease 15 minutes). Per organization, one round at a time (`_warmup_runs`): send what is due, look for mails sent earlier at their receivers, rescue, answer, refresh health and statuses, and check up to 5 stale domains. A mailbox's daily quota (plan start plus the days it has warmed times the increase, at most the cap) is spread over the window by its time zone; weekends are skipped when the plan says so. |
| Mail | The AI (`records.ai()`) writes each mail and each answer in one of the languages the plan or the mailbox offers (the organization's option list `warmup-languages`; the language text can be changed there). The prompts are `communications.warmup-mail.system`, `.user`, `communications.warmup-reply.system` and `.user`, editable in the AI library. When the AI fails or answers badly, the row is `failed` with the reason and nothing is sent. |
| Placement | A mail is searched in its receiver (spam and bin too) and filed as inbox, promotions, another tab, spam or never arrived (not found within 24 hours). A found mail is opened, a spam one is moved out and filed under the plan's label, it is marked important, and sometimes answered (the reply rate). |
| Health | Of the last 7 days: mails that reached an inbox over those found anywhere or lost. Statuses: warming up, ready (14 days and over 90%), needs recovery (health under 70%: it sends half as much), paused (switched off, or paused by itself when more than the plan's failed share of the last day, at least 5 attempts, failed since it was last switched on), and sign in again (Integrations refused). |
| Log | `_warmup_log`, every mail and answer with its status, placement and what the receiver did; rows older than 120 days go (TTL index). |
| Domains | `_warmup_domains`: per sending domain SPF, DKIM (common selectors), DMARC (policy none scores less), MX and three blocklists, a score out of 100 and the fix for each missing part. Checked daily by the round, and by **Check again**; only a domain of the pool can be asked for. DNS is read through the system's resolver (`hickory-resolver`, as the Admin portal). |

Providers are only reached through Integrations (`asks.rs`): nothing here holds a key. The questions, as `mailbox.<name>`:
`accounts` (what Mail automation reads), `warmup-senders` (`{ items: [{ id, name, address }] }`), `warmup-send`
(`connection`, `kind`, `from`, `to`, `subject`, `text` answers `{ id }`), `warmup-find` (`connection`, a Gmail `query`;
answers `{ found: null | { id, threadId, labels, subject, messageId, references } }`), `warmup-rescue` (`connection`, `id`,
`label`), `warmup-read` (`connection`, `id` answers `{ subject, text }`) and `warmup-reply` (`connection`, `from`, `to`,
`subject`, `text`, `threadId`, `inReplyTo`, `references` answers `{ id }`). `warmup-rescue` adds INBOX, IMPORTANT and the label and removes SPAM, UNREAD and the four category tabs. A refusal that says the sign-in is over stops the
mailbox with a note to connect it again; any other refusal belongs to that mail only. **Integrations has to answer these
questions and authorize Gmail with the modify and send permissions before real mail goes out**; until then each try is logged
as failed with the reason and nothing is sent. The tests play Integrations with a fake provider.

**The permission.** Gmail only joins when its owner gave the warm-up Google's extra permission. `accounts` tells each Gmail mailbox's `warmup`: `off` (never asked), `ready` or `reauthorize` (null for an email sender). Only `ready` Gmail mailboxes (and email senders) can be added to the pool (422 under `connection` otherwise). The pool shows the same state on each Gmail mailbox (`warmup`, with its `connection`; null when Integrations cannot tell), the candidate picker lists every Gmail mailbox with it, and a mailbox that is `off` or `reauthorize` has **Authorize** or **Authorize again**, which opens Google's sign-in page. Only the warm-up screens ask `mailbox.connect` and `mailbox.add` with `warmup: true`, so Google asks for the permission at once; the connect and add of Mail automation do not send it. After Google, the person comes back to Mail automation.

The mailbox record keeps the id of its Integrations account in the `connection` field. It is no credential, but the engine's
`private` flag hides a field only from events, so a plain member who can read the module `warmup-mailboxes` sees that id.

## Messages that carry a code

Whoever reads a sign-in code, a gift card code or a link that signs a document could use it, so nobody reads such a message
here (`secrets.rs`). It is marked `secret` when it is written, and that mark cannot be taken off:

- by its sender, with `secret: true` in the values of the event that asks for it (this is what a portal should do);
- by the reactions of `portal.json`, for the kinds of notice that always carry one (`ecomm.notices` of the kinds code,
  gift-card and cart, `legal.notices` of the kinds signature and copy,
  `bookings.notices` of every kind but team, `crm.survey-mails` of the kind code, and all of `hr.mails`, `tech.mails`, `client.mails` and `marketing.mails`);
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
| `client.mails` (status queued) | email: `messages`, always hidden (authentication for the code of somebody who applies as a partner, transactional for what became of it); written by `notices::letter` too |
| `marketing.mails` (status queued) | email: `messages`, always hidden (authentication for the code of somebody who enters a contest, transactional for a winner); written by `notices::letter` too |
| `crm.survey-mails` (status queued) | email: `messages` (kind code: authentication, hidden; kind copy: transactional) |
| `analytics.alert-messages` (channel slack) | `slack-messages` |
| `tests.alerts` (status queued) | `slack-messages`: the failure alert of an end to end run, to the channel the platform team chose |
| `logs.alert-messages` | email, SMS, WhatsApp: `messages` (category internal); Slack: `slack-messages` |
| `ai.limit-alerts` | an email in `messages` |
| `crm.broadcast-messages` | `messages` on the broadcast's channel (category marketing, origin campaign); a WhatsApp template keeps its `template`, `templateLanguage`, `variables` and `mediaUrl` |
| `ai.flow-messages` (status queued) | a WhatsApp `messages` record (category service, origin automation) with the flow's `body`, or its `template`, `templateLanguage` and `mediaUrl`; the result goes back to the flow through `communications.messages.updated` |
| `marketing.tasks` (kind email or whatsapp, status queued: sequence steps) | `messages` to `toEmail` / `toPhone` (category marketing, origin automation); the result sets the task's status, `doneAt` and `note` |

**Safety mode of the Tests portal.** `tests.safety-mode.created` and `tests.safety-mode.updated` (from `tests` only; `safety.rs`):
while an end to end run is on and the mode holds messages or codes, every channel that is not paused yet is paused, with the
reason "Safety mode: an end to end run is on", so real people get nothing (authentication codes are skipped while a channel
is paused, as always). When it ends, if `purgeTestData` is set, the held messages to the test domain or phone number are
cancelled, and only the channels it paused itself are un-paused; a pause someone else made stays.

An event can arrive twice. The second one finds its message, and one that is no longer `queued` stays as it is, so nothing
goes out twice.

## One-time codes (`otp.rs`)

A code proves that a number or address is somebody's. This portal decides who gets one and keeps the log; Integrations
makes the code, sends it, shows the page where it is typed and checks it. The code is in no event, record, log or answer.

| | |
| --- | --- |
| Ask | Another portal publishes `<portal>.otp-requests.created` with `identifier`, `channel` (sms, whatsapp, email, voice), `purpose`, and if it likes `returnUrl` (a page of this platform) and `userIp`. Only the portal the event is named after counts. A person uses **Send a code** or the tool `send_code`. |
| Refused | A number or address that is not one, a channel that is stopped, or too many codes to one person in an hour. The asking portal gets a row with status `failed` and the reason; a person sees it under the field. |
| Hear | `communications.otp-logs.created` and `.updated` with `source` `<portal>.otp-requests:<id>`: status `queued`, `sent` (then `page` is the address to open for the person), `verified`, `failed` or `expired`. |

A portal that makes and checks its codes itself (the shop, bookings, laundry, customers, Tech, surveys) has them carried as a message of
the category `authentication`. Once such a message went out or failed it is in the log too, with `ownCode`: to whom, by what and for which
portal, never the subject. Whether it was typed only that portal knows, so these do not count in the verify rate.

The row is settled by `integrations.otp-results.created`, taken from Integrations only. A report that comes twice, late or in
the wrong order changes nothing that is over. The log is `"writes": "extension"`: nobody can write "verified" by hand.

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
| `POST email/render` | `{ body, subject, fragment, footerNote, vars }`: the HTML through the fragment, with errors and warnings. With `design` (blocks) or `mjml` instead of `body` it also answers the `body` they make; 422 says which block, or what in the MJML, is wrong. |
| `GET email/domains`, `POST email/domains/check` | The domains the email connections send from (`domains.rs`), each looked up once a day: SPF, DKIM, DMARC, mail servers and block lists as a score out of 100, and the score before. A lower score is looked at again an hour later before the notice `domain-score` goes to owners and admins. |
| `GET email/templates/{id}/versions` | What the template said before (at most 50, newest first; `versions.rs`). Saves of one person within ten minutes are one version. |
| `POST email/templates/{id}/test` | `{ to, vars }`: one address only (422 otherwise); queues `[Test] subject` with origin `test`. |
| `POST email/send` | `{ template, to, vars, language }`: queues the email, or logs it skipped (template off, opted out) or failed (no template, no address, render error, over 10,000 characters). |
| `POST preferences` | Records a change; a WhatsApp or SMS one needs the `phone` it is about, required categories cannot be switched off, a mangled ref is dropped. |
| `GET preferences/summary?days=&channel=` | Opt-outs and opt-ins by category and source over 1 to 365 days (default 30). |
| `GET preferences/person?email=&channel=` | One person's categories today and their changes, newest first. |
| `GET otp/analytics?start=&end=&today=` | Per-day OTP counts and totals; the window is checked (field errors). |
| `POST otp/send` | `{ identifier, channel, purpose, returnUrl }`: sends a one-time code; 422 under the field when it cannot. |
| `GET otp/rules`, `PUT otp/rules` | How codes work here; owners and admins change them with the version they read. |
| `GET calls/stats?days=` | Per-carrier stats and AI latency over 1 to 366 days (default 30). |
| `GET slack/summary` | Slack messages by status and origin. |
| `GET slack/workspace`, `POST slack/workspace` | What is known of the workspace and the bot's permissions; reads it again. |
| `POST slack/channels`, `POST slack/channels/{id}/do/{action}` | Owners and admins: `{ name, topic, private }` makes a channel; join, rename, topic, invite (`{ emails }`) or archive. |
| `GET slack/channels/{id}/history?before=&thread=` | What was said, newest first, or one thread. |
| `PUT`, `DELETE slack/channels/{id}/messages/{ts}` | Changes (`{ text }`) or deletes a message of the bot. |
| `GET whatsapp/accounts`, `POST whatsapp/accounts/{id}/{look,reconcile,read-templates}` | The connections; owners and admins check one, ask what became of messages, read its templates. |
| `POST whatsapp/templates/{id}/submit`, `DELETE whatsapp/catalogue/{id}` | Owners and admins: `{ connection }` sends a template for approval; deletes one at the provider. |
| `GET`, `POST whatsapp/scenarios`, `PUT`, `DELETE whatsapp/scenarios/{id}`, `POST whatsapp/scenarios/preview` | The scenarios and what they can listen to; owners and admins change them; a preview saves nothing. |
| `POST whatsapp/scenarios/ready` | Owners and admins: `{ event, connection }` writes the ready-made text of a happening as the template `ready_<event>`, sends it for approval and makes its scenario, which switches itself on once the template is approved. |
| `PUT whatsapp/scenarios/picture` | Owners and admins: `{ picture }`, above the ready-made texts and in every scenario whose template shows a picture and that names none. |
| `GET warmup/dashboard?days=` | Owners and admins: the pool by status, average health, the last 7 days and where mail landed, a chart per day (7, 14 or 30 days, in the plan's time zone), the domains and the plan. |
| `GET`, `POST warmup/mailboxes`, `PUT`, `DELETE warmup/mailboxes/{id}` | The pool with each mailbox's numbers; `{ kind, connection }` adds one (422 under the field for an account Integrations does not offer or an address already in the pool as the other kind; an address already in it signs in again with the new connection; 422 when the pool is full); `{ maxPerDay, replyRate, languages }` sets its own limits (null or empty follows the plan); removing one deletes its log rows. |
| `POST warmup/mailboxes/{id}/{enable,disable,run}` | Switches it on or off (422 when it must sign in again); **Run now** does one round for it at once, still within its day's quota (409 while a round runs). |
| `GET warmup/accounts` | The Gmail mailboxes (each with `warmup`: `off`, `ready` or `reauthorize`) and email senders of Integrations, and a note when they could not be listed. Only `ready` Gmail mailboxes can join. |
| `POST warmup/accounts/{connection}/authorize` | Owners and admins: the sign-in page (`{ id, url }`) of a Gmail mailbox of the organization, asking for the warm-up's permission at once (404 for a connection that is not one of its Gmail mailboxes). |
| `POST warmup/accounts` | `{ like, name }` (the id of a Gmail mailbox whose app it signs in through, a name of 1 to 60 characters): the sign-in page of another Gmail mailbox, with the warm-up's permission. |
| `GET warmup/logs?search=&kind=&status=&placement=&sort=&dir=&page=&pageSize=` | A page of the log (page sizes 10, 25, 50, 100; sort by sentAt, fromEmail, toEmail, kind, status or placement). |
| `GET`, `PUT warmup/plan`, `POST warmup/plan/tag` | The plan; saving checks every limit by field (422); a new tag for new mail. |
| `GET warmup/domains`, `POST warmup/domains/check` | The pool's domains with their kept check; `{ domain }` checks one now. |
| `GET`, `POST my-mailboxes`, `POST my-mailboxes/{id}/{connect,usual,test,disconnect}` | The own mailboxes of who asks, and the apps to sign in through; `{ like }` adds one and, like connect, answers the sign-in page. |
| `GET`, `POST mailboxes`, `POST mailboxes/{id}/{connect,read,stop,disconnect}` | The inboxes with Support's rules; owners and admins: `{ like, name }` adds one through the app of another and, like connect, answers the sign-in page. |

The logs, dashboards, rules and ready-made templates (`desk.rs`):

| Route | Does |
| --- | --- |
| `GET calls/words`, `PUT calls/words` | Whether every recorded call is written down by itself (`{ automatic }`; owners and admins change it). |
| `POST calls/{id}/words` | The recording of a call as text, with a summary, the mood and the outcome by AI; a transcript that is there already is kept (`call_words.rs`). |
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
| `GET channel-connections` | How the email, WhatsApp, SMS, calling and chat connections stand now, asked of Integrations (`connections.status`), which of them a message can be sent through (`choices`), and where they are set up; `away` when Integrations does not answer within 4 seconds; on the dashboard and in New message (`connected.rs`). |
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
`get_preference_summary`, `get_otp_analytics`, `get_call_statistics`, `write_down_call`, `set_up_ready_whatsapp_scenario`, `test_call_routing`, `get_slack_summary`, `get_slack_workspace`,
`read_slack_channel`, `check_message`, `list_whatsapp_accounts`, `list_whatsapp_scenarios`, `preview_whatsapp_scenario`, `list_inboxes`,
`list_provider_templates`, `get_code_rules`, `get_notice_rules`, `preview_notice`, `list_campaigns`, `get_campaign`, `check_campaign`.

Writes (with a reason): `install_starter_templates`, `connect_fragment`, `draft_email`, `record_preference_change`, `save_campaign`, `sync_slack_channels`,
`check_whatsapp_account`, `ask_whatsapp_deliveries`,
`design_email_template`, `list_email_template_versions`, `restore_email_template_version`, `list_sending_domains`, `check_sending_domain`; and, only
after the person confirms, `retry_messages`, `delete_log_rows`, `send_template_email`, `send_template_test`,
`update_sending_rules`, `reset_to_original`, `send_message`, `cancel_messages`, `update_notice_rule`,
`send_campaign_test`, `change_campaign`, `delete_campaign`, `send_code`, `update_code_rules`,
`manage_slack_channel`, `change_slack_message`, `submit_whatsapp_template`, `delete_provider_template`,
`save_whatsapp_scenario`, `delete_whatsapp_scenario`, `manage_inbox`, `add_inbox`. The records of every module have the engine's own tools.

Warm-up (`warmup/tools.rs`, owners and admins): reads `get_warmup_dashboard`, `list_warmup_mailboxes`, `list_warmup_accounts`, `get_warmup_plan`,
`search_warmup_log`, `get_warmup_domains`; writes with a reason `add_warmup_mailbox`, `authorize_warmup_mailbox` (the sign-in page of a Gmail mailbox with the warm-up's permission), `connect_warmup_gmail` (another Gmail mailbox), `switch_warmup_mailbox`, `set_warmup_mailbox_limits`,
`save_warmup_plan`, `check_warmup_domain`; and, only after the person confirms, `remove_warmup_mailbox`, `renew_warmup_tag` and `run_warmup_now`
(it sends real mail).

The calculations live in `rules.rs` with unit tests; `tests.rs`, `desk_tests.rs`, `compose_tests.rs`, `campaigns_tests.rs`,
`design_tests.rs`, `notices_tests.rs`, `otp_tests.rs`, `slack_tests.rs`, `whatsapp_tests.rs`, `mailboxes_tests.rs`, `secrets_tests.rs` and the tests of `warmup/` (`warmup/fakes.rs` plays the providers and DNS) run the routes end to end against MongoDB
(`TEST_MONGODB_URI`).

## Web (`web/src`)

One file per custom page with a `*.test.tsx` next to it; `schemas.ts` holds the form rules (the same messages the
server uses), `api.ts` and `deskApi.ts` the calls, `LogTable.tsx` the table every log page shares, and
`MessageFields.tsx` the fields of a message that New message and Campaigns share. Run the tests with `npx vitest run --root portals/communications/web` from
`core/platform`.

## What was said in a call

A recorded call becomes a transcript through the organization's transcription connection (the `transcript` lookup of Integrations), and the AI (prompt `communications.call-summary`) writes its summary, mood and outcome. Somebody presses the button in the call, or owners and admins switch it on under Calls dashboard for every recorded call from then on: a few calls every two minutes, each tried once by itself; a failure is a line in the call's log. There is no live transcript: none of the connected carriers sends the words of an ordinary call while it goes on.

## Incoming calls and workflow lines

No telephony runs in this portal. Integrations reports a ringing call as `integrations.inbound-calls.created` (`from`, `to`, `reference`, `provider`, optional `contact`); the portal writes the call once for each reference (direction inbound, status ringing), picks the agent from the routing rules (`inbound.rs`) and leaves a line in the call's timeline. The carrier hook that raises that event is Integrations' part.

When a Workflows run ends (`workflows.runs.updated`) and names its call in `call` (the call's id, Integrations' id or the carrier reference), each of its steps (`path`, at most 40) and its outcome are added to that call's timeline as `workflow` lines (`workflow.rs`), once each. A workflow can also write a `call-events` line itself with a record action.
