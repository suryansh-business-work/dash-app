# Client portal

`client.dashapp.cloud`, and the **DashApp Client** app for Android and iOS (`app/`). A client organization of
DashApp sees:

1. **Dashboard**: active projects, what is outstanding and overdue, open tickets and tickets waiting for its reply, and
   the win rate, with banners for what needs attention.
2. **Projects**: status, progress (follows the done milestones), milestones, updates from the team, the project's
   invoices and tickets.
3. **Organizations**: the header's organization switcher (web) and the app bar's (app).
4. **Payments**: invoices (an issued invoice past its due day shows as overdue), "Pay online" when the invoice has a
   payment link, and "Report a payment" (UTR or transaction reference) that the team confirms or rejects.
5. **Support**: tickets (`T-0001`, …) with a live chat; a reply from the team marks the ticket "Waiting for you".
6. **Sales & marketing**: the organization's own CRM deals and leads and Marketing campaigns, measured against common
   B2B benchmarks over the last 90 days: win rate, sales cycle, velocity, pipeline coverage, lead conversion, budget
   used, cost per lead, CAC, ROAS, email open rate, click-through and unsubscribe rate, each rated good, fair or low.
7. **AI connection** (web only: it has addresses to copy): the MCP address of every portal the person may connect to an AI
   app, short steps, and for each closed portal the reason: AI apps are off, off in that portal, for owners and admins
   only, or no access. The rules come from the MCP portal, and each portal's own `/mcp` checks them again
   (`server/src/ai.rs`). No portal knows an organization's plan, so a plan is never named as a reason.

The DashApp team (platform admins) uses the same screens with more on them: create projects and invoices, add
milestones and updates, confirm payments, plus the raw records under "Team records".

## How it is built

- `server/src/screens.rs` builds every page as an SDUI screen (format: `../../sdui/README.md`), checked with
  `dashapp_sdui::check` before it is sent. The web portal (`web/src/custom.tsx`, React + MUI) and the app render the
  same JSON, so a new screen ships to both without an app release.
- `server/src/lists.rs` answers the paged lists; `work.rs` holds every action (who may do it, the record change, the
  signal it publishes).
- `server/src/signals.rs`: each change publishes a signal (`ticket.message`, `invoice.updated`, `project.updated`,
  `insights.changed`, …) to `_client_signals` (kept a day); open screens long-poll `signals` and refresh what they show.
- `server/src/mirror.rs` keeps copies of the organization's CRM deals and leads and Marketing campaigns from their
  events (`crm.deals.*`, `crm.leads.*`, `marketing.campaigns.*`): portals never call each other. `analytics.rs`
  computes the figures from these copies.
- Every module is `"writes": "extension"`: the generic records API and MCP can read but not write them.

**AI tools.** Besides the engine's generic record tools, `server/src/mcp.rs` gives an AI app what the pages do:
tickets and their chat, projects, milestones and updates, invoices, reported payments, the Razorpay link and the sales
and marketing figures. They run the same functions as the pages, so the table below holds for them too.

## Who may do what

| | Member | Owner or admin | DashApp team |
| --- | --- | --- | --- |
| See every screen, open tickets, chat | yes | yes | yes |
| Report a payment | | yes | yes |
| Create and change projects, milestones, updates, invoices; confirm payments | | | yes |

## Partners

A partner is whoever works with an organization from outside: a supplier, a seller, a host, an agency. The word, the
kinds, the questions, the documents and the checks are settings of each organization in the **Admin** portal (Partner
onboarding), which also reviews and decides. This portal holds what the person outside sees and sends
(`server/src/partners/`, `web/src/partners/`).

| Page | Who | What |
| --- | --- | --- |
| `/apply/{org}` | anybody, once the organization opened it | Confirm an email address with a code, fill in the form, attach files, keep an unfinished form, follow the application, answer questions, withdraw, apply again after the wait |
| `/partner`, `/partner/{org}/{partner}/…` | a person of an active partner, signed in with their DashApp account, when the organization lets partners in | Home, documents, requests and support, own gigs, policies and answers, money |

**The code.** Six digits by email, good for 15 minutes and 5 tries; 5 codes an hour for one address, 6 a minute for one
caller. Only hashes are stored. The answer is the same for a known and an unknown address. The right code gives a key
for a day (header `x-apply-key`) that opens the applications of that address at that organization, and nothing else.

**Files.** At most 5 a request, 10 MB each, sent in pieces; the first bytes must fit the kind of file. A file belongs to
its request: only that partner opens it here, and owners and admins of the organization from their review.

**An unfinished form.** "Save and go on later" keeps what was filled in for 30 days, one per address and organization, and
only for whoever holds the key of that address: nothing is kept before the code was typed. Sending the application or
"Delete it" removes it. Files wait a day, as before.

**Agreements.** A published Legal policy with the type "Partner agreement" is part of the application form. The person reads
each to its end and types their full name once. The application keeps the exact text, the version, the SHA-256 of the text,
the name and the time, and the review in Admin shows a "Signed" line. When the wording changed in the meantime, the form
shows the new one and asks again. A policy that was published before this portal kept agreements has to be saved once in
Legal, since Legal sends no snapshot to this portal (`server/src/partners/agreements.rs`).

**Phone.** "Confirm by SMS", on the form and on the partner's home, asks Communications for a code
(`client.otp-requests.created`). The code is typed on the page of the organization's SMS provider in Integrations and never
passes through here. It needs the organization's SMS connection, and nobody has to do it. 5 codes an hour for a person and
for a number, one a minute. A confirmed number goes with the application and with later requests
(`server/src/partners/phones.rs`).

**Bookings.** When a person of the partner takes bookings (matched by the address of the resource or the event in Bookings),
home shows what is coming, done, called off and missed, the last 12 months and the next ones. Copies hold no name and no
contact of a visitor and end 400 days after the booking. Bookings sends no snapshot, so the numbers start with what
changed after this portal began to listen (`server/src/partners/bookings.rs`).

**Banners.** The partner keeps a logo, a photo, a line and a colour, and downloads banners in four sizes. The browser draws
them (`web/src/partners/banner.ts`); the words are black or white, whichever has more contrast on the colour.

**Switch.** Somebody with more than one place (partners, or organizations they are a member of) gets "Switch" on every page of
a partner; the tab stays the same. In the portal's header a member who works for a partner too gets the way there.

**AI apps.** Partners have no AI connection page: MCP answers members only. An organization can give an outsider a shared
connector in the MCP portal.

**Accounts.** A person whose partner was approved signs in with the address of the application. The letter and the page
say that "Create an account" on the sign-in page makes one, with a code to that address.

**Wallet and withdrawals.** Finance tells what each payee has (`finance.payee-wallets.snapshot`): balance, what can be
taken out, the smallest amount and the verified accounts, of which only the name and the last four characters are kept
and shown. The person chooses an account and an amount; the server checks both again and takes away what they asked for
that Finance has not counted yet. One click is one request: the page sends a key, and the same key gives the same request
back. At most 10 wait, 20 tries a minute. Finance decides, and its answer and reason show in the list
(`server/src/partners/withdraw.rs`).

**Own gigs.** Where the organization lets partners post (Website portal, Gig settings), "My gigs" has the form, the person's
posts with where each stands, the note after a no, and who is interested. Website keeps the board and decides; here every
step is a request and shows as sent until the answer comes. A refused one opens again with what was typed and the message at
each field. After a minute without an answer one may try again. A contact never comes to this portal: somebody asks for it
with a reason, and Website emails it to them and writes it down. An event may carry more, but only the fields of
`partners/gigs.rs` are kept. A post belongs to the address that made it, not to the partner's other people. At most 20 gigs
run or wait, 200 are kept, 20 writes a minute. With posting off, the tab and all routes are gone (404).

**Requests.** One module, `partner-cases`, for four kinds: application, document, support and service (a partner that wants
to be one of another kind too). A decided request cannot change; the person can withdraw one that waits. A document or a
service waits once at a time, and 20 requests of a kind at most.

**Safety.** Every read and write filters by organization and by partner. Somebody who is not a person of that partner gets
the same 404 as for a partner that does not exist, also owners and admins. `server/src/tests/partners.rs` proves it for
another partner and another organization. The address in a withdrawal request is the one of the signed-in person, read from
their session and never from the call, and they have to be an active person of an active partner of that organization at
that moment: `server/src/tests/partners_money.rs` proves it for a colleague, another partner, a member, an owner, the same
person elsewhere, somebody signed out and a paused partner. The same holds for the address in a gig request, which Website
trusts as well (`server/src/tests/partners_gigs.rs`).

| Route | Does |
| --- | --- |
| `GET /api/apply/{org}` | The form |
| `POST …/code`, `POST …/key` | Sends a code; gives a key for the right one |
| `POST …/files` | A piece of a file |
| `PUT/DELETE …/mine/draft` | Keeps or deletes the unfinished form; `GET …/mine` gives it back |
| `GET/POST …/mine`, `POST …/mine/reply`, `POST …/mine/withdraw` | The applications of that address |
| `GET/POST …/mine/phone` | How the code for the phone number stands; sends one |
| `GET /api/partner` | The partners this person belongs to, over all organizations, and the organizations they are a member of |
| `GET /api/partner/{org}/{partner}` | Home: what waits, documents, newest requests, money and bookings in short |
| `GET/POST …/phone` | The person's own number, as above |
| `GET/PUT …/banner`, `GET …/banner/{logo\|photo}` | What the banners are made of |
| `GET/POST …/cases`, `GET/POST …/cases/{id}`, `POST …/cases/{id}/withdraw`, `GET …/cases/{id}/files/{file}`, `POST …/files` | Requests |
| `GET …/reading` | Published policies, and the answers for everyone by topic |
| `GET …/money`, `GET …/statement?from=&to=` | Payments Finance told of, the wallet and the requests of this person; the statement as a PDF |
| `POST …/withdrawals` | `{ key, amount, accountId, note }`: asks Finance to pay out |

| `GET …/gigs` | `{ review, categories, currency, posts }`: what the form needs, and the person's own posts |
| `POST …/gigs` | `{ key, gig }`: a new gig; the same key is the same gig |
| `PUT/DELETE …/gigs/{id}`, `POST …/gigs/{id}/close`, `POST …/gigs/{id}/reopen` | Changes, deletes, closes or opens one |
| `POST …/gigs/{id}/contacts` | `{ interest, reason }`: asks for the contact of somebody who is interested, by email |

| Event | Use |
| --- | --- |
| `admin.partner-forms.snapshot`, `admin.partner-accounts.snapshot` (read) | `{ org, values }`: the settings, and a partner with its people |
| `admin.partner-answers.created` (read) | A question, an answer or the decision |
| `finance.payouts.*`, `finance.withdrawals.*` (read) | Money, matched by the payee's email with the people of the partner |
| `finance.payee-wallets.snapshot` (read) | What a payee has, per address |
| `finance.withdrawal-requests.updated` (read) | What became of a request, with the reason |
| `client.withdrawal-requests.created` (sent) | `{ email, amount, accountId, note }`: somebody asks to be paid out |
| `website.gig-setup.snapshot` (read) | Whether partners may post gigs, the kinds of work and the currency; one per organization |
| `website.gig-posts.snapshot` (read) | The answer to a gig request, and how a post stands; an older one never replaces a newer one |
| `client.gig-requests.created` (sent) | `{ request, post, action, email, name, phone, gig, interest, reason }`; `email` is always the address of the session |
| `legal.policies.*`, `support.faqs.*` (read) | Published policies and agreements; active answers for everyone |
| `bookings.bookings.*`, `bookings.resources.*`, `bookings.events.*` (read) | The numbers of a partner's bookings |
| `client.otp-requests.created` (sent) | `{ identifier, channel, purpose, userIp }`: a code by SMS, please |
| `communications.otp-logs.*` (read) | How that code stands, and the page to type it on |
| `support.settings.*` (read) | Whether the help page shows learning videos: a button on the partner's page then opens them |
| `client.partner-cases.*` (sent) | A request came in or got new lines; Admin reads it |
| `client.mails.created` (sent, secret) | A letter (code, received, question, decision) for Communications to send |

The money page shows what was earned, commission and tax of a payment only where Finance tells them, and no wallet for an
address Finance does not know as a payee. Home draws what came in over the last 12 months.

## API (`/api/o/{org}/client/…`)

| Route | |
| --- | --- |
| `GET nav` | Navigation with badges (unpaid invoices, tickets waiting for the client) |
| `GET screens/{route}` | dashboard, projects, project/new, project/{id}, payments, invoice/new, invoice/{id}, payment/{id}, support, ticket/new, ticket/new/{project}, ticket/{id}, insights |
| `GET lists/{name}` | projects, invoices, payments, tickets, updates, campaigns (`page`, `pageSize` ≤ 25, `q`, `status`, `project`, `invoice`) |
| `GET signals?after=&wait=` | The long poll |
| `GET ai` | The AI connection page: each portal with its address, or why it is closed |
| `GET insights` | The figures as JSON |
| `POST tickets`, `GET/POST tickets/{id}/messages`, `POST tickets/{id}/status` | Support |
| `POST projects`, `POST projects/{id}`, `POST projects/{id}/milestones`, `POST projects/{id}/updates`, `POST milestones/{id}/status` | Projects |
| `POST invoices`, `POST invoices/{id}/cancel`, `POST invoices/{id}/payments`, `POST payments/{id}/decision` | Billing |
| `POST invoices/{id}/razorpay` | A Razorpay payment link for what is still due (owners and admins); answers `url` |

**Paying online with Razorpay.** The account is set in the Tech portal (Payments, platform admins only). Its
`tech.payment-gateways.*` events carry the key id and the secrets sealed with `PAYMENTS_KEY`, which only Tech and Client
hold; this portal keeps the newest in `_client_gateway`. When it is on, an invoice shows "Pay ₹… with Razorpay": the
button makes (or reuses) a Payment Link and opens Razorpay's page. Razorpay confirms the payment twice, both signed
with HMAC-SHA256: the return to `GET /api/client/razorpay/return` (key secret) and the webhook
`POST /api/client/razorpay/webhook` (`payment_link.paid`, webhook secret). Whichever comes first books one confirmed
`razorpay` payment and settles the invoice. Each organization's own integrations stay in the Integrations portal.

Creating a project, invoice or ticket answers its `route`, which the screens navigate to.

**App sign-in.** The app opens `GET /api/client/app/handoff?state=<random>` in the system browser. Signed out, it goes
through DashApp sign-in and comes back; signed in, it redirects to `dashappclient://signed-in?token=…&state=…`. The app
checks `state` and sends the token as `Authorization: Bearer` (the engine accepts it like the SSO cookie).

## Tests

`cargo test -p portal-client` (the integration tests in `server/src/tests.rs` need MongoDB: `TEST_MONGODB_URI`);
`npm test -w @dashapp/web-client -w @dashapp/sdui` from `core/platform` (both fail below 100% coverage); the app: `app/README.md`.
