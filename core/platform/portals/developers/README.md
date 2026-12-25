# Developers portal

API keys and clients, the key API with its docs and tests, signed webhooks with retries, health and logs, for the people who build on the organization's data (developers.dashapp.cloud).

- `portal.json`: the records. API clients, API keys, API requests, webhooks, webhook deliveries, incoming events, integrations and integration logs.
- `server/`: the `portal-developers` crate. The engine plus an extension for everything below.
- `web/`: the portal's pages. Incoming events and integrations are generic; the overview and the other sections are in `web/src/`.

## API keys and clients

A key is `dk_live_` followed by 48 hex characters (24 random bytes). It is shown once, when it is made or rotated. Only its SHA-256 hash is stored, so a lost key cannot be shown again: rotate it instead. The first 10 characters stay on the record so the key can be recognised in lists.

A client is an app or partner that calls the API: owner, contact, environment, scopes and requests per minute. It is made together with its first key. Its scopes narrow those of its keys, its limit counts all its keys together, and it shows its last success, last failure and last error. Suspending it stops all its keys until it is active again; revoking it is for good.

A key is refused when it is unknown, revoked or expired (401), when its client is suspended or revoked (403), when the scope is missing (403), or over the limit (429 with `retry-after`). Without a client, or without a limit on it, 60 calls per minute count. Addresses that send many wrong keys are limited too.

| Scope | Opens |
| --- | --- |
| `read` | The portals, their modules, fields and events. The default. |
| `write` | Sending events in. |
| `events` | The event feed. |
| `webhooks` | Listing, making, changing, testing and deleting webhooks, and their deliveries. |

Records of the other portals are not a scope: they are chosen portal by portal ("Records of other portals" below).

Older scopes (`delete`, `files`, `admin`) stay on their records but open nothing; the setup checks point at them.

## The key API (`/api/v1`, with `x-api-key` or `Authorization: Bearer`)

`server/src/catalogue.rs` holds every call once. The router, the docs page, the tests and the MCP tools read the same table.

| Call | Scope |
| --- | --- |
| `GET /` (the index, no key needed), `GET /whoami` | none |
| `GET /portals`, `GET /portals/{portal}/modules`, `GET /event-types` | `read` |
| `GET /records/{portal}/{module}`, `GET /records/{portal}/{module}/{id}` | read for that portal |
| `POST /records/{portal}/{module}` (kept once per reference), `POST /records/{portal}/{module}/{id}` | read and change for that portal |
| `GET /events` (what changed, oldest first, 7 days, go on with `after`) | `events` |
| `POST /incoming-events` (kept once per client, type and reference) | `write` |
| `GET, POST /webhooks`, `POST, DELETE /webhooks/{id}`, `POST /webhooks/{id}/test` | `webhooks` |
| `GET /webhook-deliveries`, `POST /webhook-deliveries/{id}/retry` | `webhooks` |

Every answer carries `x-correlation-id`, the same id as in the request log. Every error is `{ "error", "code", "correlationId" }`, with `fields` on a 422; the codes are in the index and on the docs page. Other sites may call it from a browser with GET and POST.

The modules, fields and events come from what the portals say they are made of (`<portal>.definition.snapshot`). Private fields and modules for admins only are left out, and never leave in an event.

## Records of other portals

An app can list, read, make and change records of another portal with a key. It cannot delete.

- **Nothing is open by default.** An owner or admin chooses "Read" or "Read and change" per portal, when the key is made or later with "Records" on the API keys page. Keys that were there before have no access until somebody gives it. A client does not give or narrow it; suspending the client stops it like every call.
- **The key works as the person who allowed it** (`recordsBy`). Each call checks that this person is still an owner or admin here, and the other portal checks the person again. When they leave or lose the role, records are closed for the key and the setup checks say so; another owner or admin opens it again by saving "Records" or rotating the key.
- **The organization is always the key's own.** Nothing in the address, the query or the body changes it.

| To | Send |
| --- | --- |
| List | `GET /records/crm/deals?q=office&page=1&pageSize=25&sort=updatedAt&dir=desc&f.stage=won` (`f.` works for fields that can be filtered) |
| Read | `GET /records/crm/deals/{id}` |
| Make | `POST /records/crm/deals` with `{ "values": { … }, "reference": "order-1042" }`. The same reference of one client (or of one key without a client) answers the record that is there, with `"repeated": true`. Wait for an answer before you send it again: two at the same moment can still make two. |
| Change | `POST /records/crm/deals/{id}` with `{ "values": { … }, "version": 3 }`: only the fields that change, and the version you read. 409 when somebody changed it since. |

How it works: `server/src/records.rs` calls the other portal's own service on the private network
(`/api/internal/o/{org}/m/{module}`, `portal_engine::internal`) as that person. That portal applies its own rules: required
fields and formats, its extension's checks, unique values, read-only members, its events, and its change log, where the write
stands under the person's name. Closed for every key, whatever it was allowed: `private` fields (never shown, never taken),
and modules for the platform team. Modules only the portal's own actions change (`"writes": "extension"`) can only be read.

The request log keeps which records and fields a call was about, but no values and no search words: whoever opens this portal
may not be allowed to open the other one.

It needs `RECORDS_KEY` (at least 24 characters) here, and nowhere else. Every other portal holds `RECORDS_TOKEN`, made from that key
and the portal's id (`records_token` in the engine; `deploy.sh` does it), so the token of one portal opens no other. The
services are found at `http://portal-{id}:8080`; `PRIVATE_URL_PATTERN` changes that. Without the key the answer is 503.

## Webhooks

A webhook has a public https address and a list of events: single ones (`crm.deals.created`) or all of a module (`crm.deals.*`). Private, local and cloud-internal addresses are refused when it is saved and again at each delivery. A redirect is not followed: it counts as a failure.

Each delivery is a POST with the event as JSON and these headers:

| Header | What it holds |
| --- | --- |
| `x-dashapp-event`, `x-dashapp-event-id` | The type and the id of the event. The same event can arrive twice: keep the id. |
| `x-dashapp-delivery`, `x-dashapp-timestamp` | The delivery, and the seconds since 1970 it was signed at. |
| `x-dashapp-signature` | `t=<seconds>,v1=<hex>`: HMAC-SHA256 of `<seconds>.<body>` with the signing secret. |

The signing secret (`whsec_…`) is shown once. It is stored sealed (AES-GCM) with `DEVELOPERS_SEAL_KEY`: 32 random bytes, base64 (`openssl rand -base64 32`). Without that variable the key is derived from `MCP_TOKEN`. When the key is lost or changed, old secrets cannot be opened: the checks say so, and the webhook needs a new secret.

A delivery that is not answered with 2xx within 10 seconds is tried again after 1, 2, 4… minutes, 8 times in all. Then it is given up and waits for a person's Retry. The webhook turns `failing` while its deliveries fail and `active` again with the first that arrives. The schedule `developers.deliveries` runs every 10 seconds.

## Extension API (`/api/o/:org/...`, signed in)

Reading health, docs and figures is for everyone who may open the portal; everything else is for owners and admins.

| Route | What it does |
| --- | --- |
| `PUT keys/:id/records` `{ records: { crm: "read", hr: "write" }, version }` | Choose anew which records a key may use. |
| `POST keys`, `POST keys/:id/rotate`, `POST keys/:id/revoke` | Make a key (answers the raw key once), replace it, stop it. |
| `POST clients`, `PUT clients/:id`, `POST clients/:id/status` | Make a client with its first key, change it, suspend, activate or revoke it. |
| `POST webhooks`, `PUT, DELETE webhooks/:id` | Make a webhook (answers the secret once), change, pause or delete it. |
| `POST webhooks/:id/secret`, `POST webhooks/:id/test` | A new signing secret; one signed sample event now, with what the address answered. |
| `POST deliveries/:id/retry` | Send a delivery that was given up again. |
| `GET requests/stats?days=` | Calls, failures, and mean and 95th-percentile time, per day. |
| `GET api/catalogue` | The docs page: calls, scopes, errors, events and the fields of every module. |
| `POST api/test`, `POST api/test-all` | Run one call that changes nothing, or all of them, from the server without a key. Logged. |
| `GET health`, `POST health/checks` | How every way in and out does and how many deliveries wait; checks of the setup with what to put right. |

## Logs

**API requests** holds every call with a key. **Integration logs** holds endpoint tests, webhook deliveries, email and messages sent by the Integrations portal, website forms and calls of AI apps, heard over RabbitMQ. Before a line is stored, keys, secrets, email addresses and phone numbers are masked and long bodies are cut. Nobody can change or delete a line. Request logs, integration logs and deliveries are deleted after 180 days, the event feed after 7.

## Who writes what

API clients, API keys, API requests, webhooks, webhook deliveries, incoming events and integration logs are `"writes": "extension"`: the generic records API and MCP refuse to write them (403). Integrations is a plain list people keep.

## MCP tools

`list_api_keys`, `revoke_api_key`, `list_api_clients`, `set_api_client_status`, `list_webhooks`, `list_webhook_events`, `change_webhook`, `test_webhook`, `list_webhook_deliveries`, `retry_webhook_delivery`, `get_api_reference`, `test_api_endpoint`, `run_safe_api_tests`, `get_connection_health`, `run_setup_checks`, `api_request_figures`. Tools that change something need a reason, and revoking, suspending, changing, testing a webhook and retrying also a confirmation. No tool answers a key or a signing secret, so keys, clients and webhooks are made on the pages, where a person copies it.

## Tests

- Rust (`server/src/*tests.rs`, with MongoDB): keys (shown once, hash only, rotate, revoke, expiry), clients and their limit, scopes, the index and one form of errors, the feed, incoming events, masking, endpoint tests; webhooks with a small server of their own that receives the deliveries (signature, retries, giving up, pause, test, secret), the integration log, health, setup checks and every MCP tool; members, other organizations and bad input at each route.
- Records (`records_tests.rs`): this portal with a CRM of its own behind it. What a key may do, making, repeating and changing records, a key of one organization at the records of another, a person who left, and a portal that does not answer. The engine's own tests of these routes are in `engine/src/internal.rs`.
- Web (`web/src/*.test.tsx`): every page in every state, 100% covered.
