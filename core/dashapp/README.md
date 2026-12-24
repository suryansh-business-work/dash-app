# DashApp (dashapp.cloud)

| Host | What runs there | Container |
| --- | --- | --- |
| `dashapp.cloud` (and `www`, redirected) | Astro website | `website` (`suryanshbusiness/dashapp-website`) |
| `dashapp.cloud/api/graphql`, `/health`, `/mcp` | Rust API: contact form, health, MCP tools | `api` (`suryanshbusiness/dashapp-api`) |
| `mail.dashapp.cloud` | Mailflare webmail, admin and its own MCP (`/mcp`) | `mailflare` (`ghcr.io/hieunc229/mailflare`) |
| internal only | MongoDB 8, single-node replica set with auth | `mongo` |
| internal only | Postfix relay that DKIM-signs Mailflare's outgoing mail | `postfix` |
| `app.dashapp.cloud` | [Standards Portal](../portal/README.md#run-on-a-server); sign-up only for `PORTAL_ALLOWED_EMAILS` | `portal` (`suryanshbusiness/dashapp-portal`) |
| internal only | MongoDB 8 for the portal (it creates a database per app, so it is kept apart from the leads) | `portal-mongo` |
| `<id>.dashapp.cloud` (36 hosts: admin, analytics, logs, ai, integrations, crm, marketing, website, communications, finance, legal, support, tech, developers, hr, employee, client, ecomm, uploads, workflows, agents, intel, localization, mcp, tests, tracker, bookings, realstate, laundry, pos, salon, customers, dine, fleet, inventory, mobile) | [Organization portals](../platform/README.md), one Rust + React/MUI service each, signed in through app.dashapp.cloud | `portal-<id>` (`suryanshbusiness/dashapp-portal-<id>`) |
| internal only | RabbitMQ 4: events between the portals and the super-admin | `rabbitmq` |
| internal only | MongoDB 8 for the organization portals (one database and user per portal) | `platform-mongo` |

Mailflare's first-run wizard is at `https://mail.dashapp.cloud/setup`: whoever completes it becomes the primary admin, and Mailflare then closes registration (register answers 403). Further mailboxes are created by an admin under **Admin → Accounts**.

Nginx on the host terminates TLS with Let's Encrypt certificates from Certbot (auto-renewed by the snap timer, Nginx reloaded by a deploy hook). Only ports 22, 80, 443 and 25 are open (ufw).

## Folders

```text
server/    Rust: Axum, async-graphql, mongodb driver, rmcp (MCP over Streamable HTTP)
website/   Astro static site, served by an unprivileged Nginx container
deploy/    provision.sh, deploy.sh, ci-deploy.sh, docker-compose.yml, Nginx config, MongoDB init, test stack, tests
```

## Server (Rust)

```sh
cd server
cp .env.example .env          # fill APP_ENV, MONGODB_URI, MCP_TOKEN
cargo run
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

- `POST /api/graphql`: `getHealth` and `submitContact(input)`. `submitContact` returns `SubmitContactSuccess | ValidationError | RateLimitedError`; 5 messages per IP per 10 minutes, plus a honeypot field. Introspection and suggestions are off in production; depth 8, complexity 100.
- `GET /health`: `{ status, database }`, 503 when MongoDB is down.
- `/mcp`: MCP (Streamable HTTP). Every request needs `Authorization: Bearer <MCP_TOKEN>`; the Host header must be `dashapp.cloud`. Tools:

| Tool | What it does |
| --- | --- |
| `get_health` | API and database status |
| `list_leads` | Leads, newest first; filter by `status`; page with `after` (max 100) |
| `get_lead` | One lead with its `version` |
| `update_lead_status` | Change status with `expected_version` and a `reason` (optimistic concurrency) |
| `lead_stats` | Totals per status and for the last 7 days |

Every tool call is written to the `mcp_audit` collection. Leads live in `leads`, with a MongoDB JSON Schema validator and indexes created at startup.

## MCP clients

The repository's [.mcp.json](../../.mcp.json) connects Claude Code to both MCP servers. Set the tokens in your environment first:

- `DASHAPP_MCP_TOKEN`: `MCP_TOKEN` from `/opt/dashapp/api.env` on the server.
- `MAILFLARE_MCP_KEY`: create it in Mailflare under **Settings → API keys** with **Allow MCP access**.

## Tests

| Suite | Where | Command |
| --- | --- | --- |
| Server unit, integration, e2e (binary + signals), regression, stress | `server/tests/`, unit tests in `src/` | `cargo llvm-cov --ignore-filename-regex /src/derived/ --fail-under-lines 100 --fail-under-functions 100` (needs `TEST_MONGODB_URI`, a replica set) |
| Website unit and regression (built HTML, CSP, SEO) | `website/tests/unit`, `website/tests/regression` | `npm run build && npm test` (100% coverage of `src/scripts`) |
| Website e2e (Playwright, desktop + Pixel 7) | `website/tests/e2e` | `BASE_URL=http://127.0.0.1:18080 MCP_TOKEN=... npx playwright test` against the test stack |
| Deployment regression (Nginx, Compose, scripts, `nginx -t`) | `deploy/tests/regression.sh` | `bash deploy/tests/regression.sh` |
| Stress (k6: site, GraphQL, MCP, rate limit) | `deploy/tests/stress/` | run by `run-all.sh stress` against the test stack |
| Production sanity (read-only) | `deploy/tests/sanity.sh` | `DASHAPP_MCP_TOKEN=... bash deploy/tests/sanity.sh` |

`deploy/tests/run-all.sh [server website regression e2e stress]` runs the suites in Docker on any machine with Docker and writes logs to `test-results/`. The test stack (`deploy/test-stack/`) is isolated: its own MongoDB on tmpfs, ports on 127.0.0.1 only, never production data.

## Deploy

Deploys run only from GitHub Actions ([dashapp-deploy.yml](../../.github/workflows/dashapp-deploy.yml)); nothing is deployed by hand. On a pull request it runs every test, builds the images and runs e2e and stress on them. On a push to `main` it then deploys:

1. Server, website, super-admin, organization portal (Rust with MongoDB and RabbitMQ, React/MUI builds) and deployment regression tests.
2. Images `suryanshbusiness/dashapp-api`, `dashapp-website`, `dashapp-portal` and one `dashapp-portal-<id>` per organization portal, tagged with the commit SHA.
3. Playwright e2e and k6 stress on those exact images in the isolated test stack.
4. Deploy through the `production` environment: `ssh root@<host> deploy <sha> < bundle.tgz`. The key can run only [deploy/ci-deploy.sh](deploy/ci-deploy.sh), which installs the listed deployment files, pins `IMAGE_TAG` in `/opt/dashapp/.env`, runs `deploy.sh`, and restores the previous tag if the API, website, super-admin or any organization portal is unhealthy.
5. Production sanity checks, then the images are tagged `latest`.

Repository secrets: `DOCKERHUB_USERNAME`, `DOCKERHUB_TOKEN`, `DEPLOY_HOST`, `DEPLOY_SSH_KEY`, `DEPLOY_KNOWN_HOSTS`, `DASHAPP_MCP_TOKEN`, `PORTAL_ALLOWED_EMAILS` (who may sign up on the portal; each deploy writes it into `portal.env`).

One-time server setup: `provision.sh` (Docker, Nginx, Certbot, ufw), a copy of `deploy/` in `/opt/dashapp`, and the deploy key's public half in `/root/.ssh/authorized_keys` as `restrict,command="/opt/dashapp/ci-deploy.sh" ssh-ed25519 ...`. `deploy.sh` creates the secrets on first run (`mongo.env`, `api.env`, `mailflare.env`, `mongo/keyfile`, the SSO key pair in `sso/`, `rabbitmq.env`, `platform-mongo.env`, `platform/<id>.env` with `INTEGRATIONS_KEY` in `platform/integrations.env` `HR_SEAL_KEY` in `platform/hr.env`, `ADMIN_SEAL_KEY` in `platform/admin.env` and `DEVELOPERS_SEAL_KEY` in `platform/developers.env`, `PAYMENTS_KEY` in `platform/tech.env` copied into `platform/client.env`; mode 600, server only; back up these keys: without `INTEGRATIONS_KEY` every provider must be connected again, without `HR_SEAL_KEY` the sealed bank numbers cannot be read, without `ADMIN_SEAL_KEY` the identity documents cannot be opened, and without `PAYMENTS_KEY` the Razorpay secrets must be pasted into Tech → Payments again), issues certificates, installs the Nginx config and starts the containers.

## Mail DNS

Mailflare receives on port 25 and sends through the Postfix relay. These records go in Hostinger DNS (values from the server; see the handover notes): MX `mail.dashapp.cloud`, SPF `v=spf1 mx a:mail.dashapp.cloud -all`, DKIM `mail._domainkey`, DMARC `_dmarc`, CAA `letsencrypt.org`, and reverse DNS (PTR) `148.135.136.107 → mail.dashapp.cloud` in hPanel. Full setup, DNS values and checks: [Mailbox Setup](../../standards/MAIL_SETUP.md).
