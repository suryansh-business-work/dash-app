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
| `/apply/{org}` | anybody, once the organization opened it | Confirm an email address with a code, fill in the form, attach files, follow the application, answer questions, withdraw, apply again after the wait |
| `/partner`, `/partner/{org}/{partner}/…` | a person of an active partner, signed in with their DashApp account, when the organization lets partners in | Home, documents, requests and support, policies and answers, money |

**The code.** Six digits by email, good for 15 minutes and 5 tries; 5 codes an hour for one address, 6 a minute for one
caller. Only hashes are stored. The answer is the same for a known and an unknown address. The right code gives a key
for a day (header `x-apply-key`) that opens the applications of that address at that organization, and nothing else.

**Files.** At most 5 a request, 10 MB each, sent in pieces; the first bytes must fit the kind of file. A file belongs to
its request: only that partner opens it here, and owners and admins of the organization from their review.

**Requests.** One module, `partner-cases`, for four kinds: application, document, support and service (a partner that wants
to be one of another kind too). A decided request cannot change; the person can withdraw one that waits. A document or a
service waits once at a time, and 20 requests of a kind at most.

**Safety.** Every read and write filters by organization and by partner. Somebody who is not a person of that partner gets
the same 404 as for a partner that does not exist, also owners and admins. `server/src/tests/partners.rs` proves it for
another partner and another organization.

| Route | Does |
| --- | --- |
| `GET /api/apply/{org}` | The form |
| `POST …/code`, `POST …/key` | Sends a code; gives a key for the right one |
| `POST …/files` | A piece of a file |
| `GET/POST …/mine`, `POST …/mine/reply`, `POST …/mine/withdraw` | The applications of that address |
| `GET /api/partner` | The partners this person belongs to, over all organizations |
| `GET /api/partner/{org}/{partner}` | Home: what waits, documents, newest requests, money in short |
| `GET/POST …/cases`, `GET/POST …/cases/{id}`, `POST …/cases/{id}/withdraw`, `GET …/cases/{id}/files/{file}`, `POST …/files` | Requests |
| `GET …/reading` | Published policies, and the answers for everyone by topic |
| `GET …/money`, `GET …/statement?from=&to=` | Payments Finance told of, and the statement as a PDF |

| Event | Use |
| --- | --- |
| `admin.partner-forms.snapshot`, `admin.partner-accounts.snapshot` (read) | `{ org, values }`: the settings, and a partner with its people |
| `admin.partner-answers.created` (read) | A question, an answer or the decision |
| `finance.payouts.*`, `finance.withdrawals.*` (read) | Money, matched by the payee's email with the people of the partner |
| `legal.policies.*`, `support.faqs.*` (read) | Published policies; active answers for everyone |
| `client.partner-cases.*` (sent) | A request came in or got new lines; Admin reads it |
| `client.mails.created` (sent, secret) | A letter (code, received, question, decision) for Communications to send |

Finance does not tell a balance, what may be withdrawn, the accounts of a payee, or commission and tax of a payment. The
money page says so and shows none of them, and there is no withdrawal from here.

## API (`/api/o/{org}/client/…`)

| Route | |
| --- | --- |
| `GET nav` | Navigation with badges (unpaid invoices, tickets waiting for the client) |
| `GET screens/{route}` | dashboard, projects, project/new, project/{id}, payments, invoice/new, invoice/{id}, payment/{id}, support, ticket/new, ticket/new/{project}, ticket/{id}, insights |
| `GET lists/{name}` | projects, invoices, payments, tickets, updates, campaigns (`page`, `pageSize` ≤ 25, `q`, `status`, `project`, `invoice`) |
| `GET signals?after=&wait=` | The long poll |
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
