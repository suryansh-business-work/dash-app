# End-to-end and accessibility tests of the portals

Playwright opens every page of every organization portal in a real browser. Each portal runs as in production: its
built server binary, its built web app, a real MongoDB and, when its address is given, a real RabbitMQ. The pages come
from each portal's `portal.json`, so a new page or module is covered without a new test.

This folder is an npm package of its own (own lock file, not a workspace of `core/platform`). The portals have no way
in that exists for tests: people sign in with the same `dashapp_sso` cookie, signed with a key pair made for the run.

| File | What it proves |
| --- | --- |
| `tests/pages.spec.ts` | Every page, its create dialog and one record. On a page of the portal's own also its tabs (8 at most), the form behind its first "New ..." button and the first record it lists. Each loads with data, shows its heading, has no console error and no failed request, and passes the accessibility check below |
| `tests/records.spec.ts` | Every generic record page: a form sent empty names what is missing, then create, edit, search, filter, delete and restore |
| `tests/access.spec.ts` | A member without the portal, an owner of another organization and a person without a session get nothing, in the page and from the API |
| `tests/keyboard.spec.ts` | Skip link, visible focus, menus by arrow keys, dialogs that keep and give back the focus, Escape |
| `tests/flows.spec.ts` | Longer work in Ecomm (an order takes stock), Support (a ticket's life) and CRM (a lead through the pipeline) |
| `tests/together.spec.ts` | Customers, Dine, Salon, Developers and Fleet at once, joined by RabbitMQ: one sign-in for every app; a food order through the kitchen, the rider and the door code into the customer's history; a table's QR; a salon booking to its commission; deliveries with two drops from an app outside and an AI app; the same flows through the MCP tools (`src/together/mcp.ts`); and the owner of another organization, who tries every route and tool with these ids and gets nothing (`src/together/isolation.ts`; a new route or tool goes in `calls.ts`) |

**The accessibility check** (`src/audit.ts`) runs at 375, 768 and 1440 px, in light and dark (what opens inside a portal's own page: phone light and dark, desktop dark): axe with every WCAG 2.0,
2.1 and 2.2 A and AA rule (colour contrast and target size included), and three checks of our own. Nothing may be wider
than the page. On a phone everything people tap is at least 24x24 px, and primary buttons, menus and icon buttons
44x44. Nothing may open by a mouse click only. No rule is switched off and no element is left out. What axe cannot
decide by itself (text over a picture) is listed as `unsure` in the findings, for a person to look at.

Nothing leaves the machine: the browser gets a pixel or an empty page for every address outside the portal.

An error a page causes on purpose goes into `src/expected.ts` with its reason. A failed test is not run again: one that
passes the second time hides a bug.

## Run it here

Needs Node 24, a MongoDB replica set (`mongod --replSet rs0`, once
`rs.initiate()`), and the portals you want to test, built. From `core/platform`:

```sh
cargo build --release -p portal-crm
npm run build -w @dashapp/web-crm
cd e2e
npm ci
E2E_CHANNEL=chrome E2E_PORTALS=crm npx playwright test                  # an installed Chrome (or msedge): nothing to download
E2E_CHANNEL=chrome E2E_PORTALS=crm npx playwright test tests/pages.spec.ts -g crm/leads
```

Without `E2E_CHANNEL` Playwright uses its own Chromium (`npx playwright install chromium`).

| Variable | Meaning | Default |
| --- | --- | --- |
| `E2E_PORTALS` | Only these portals (`crm,ecomm`) | all in `catalog/apps.json` |
| `E2E_CHANNEL` | An installed browser: `chrome`, `msedge` | Playwright's Chromium |
| `E2E_WORKERS` | Portals tested side by side | 6, in CI 3 |
| `PORTAL_BIN`, `PORTAL_WEB` | Where the built server and web app are, from `core/platform`; `{id}` is the portal | `target/release/portal-{id}`, `portals/{id}/web/dist` |
| `TEST_MONGODB_URI` | The MongoDB server. Each portal gets a database `e2e_<portal>_…`, dropped at the end | `mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true` |
| `TEST_AMQP_URL` | With it organizations and people arrive as events from the super-admin, as in production. Without it events are off and the same documents are written by `src/seed.ts` | none |
| `E2E_TOGETHER` | Runs `tests/together.spec.ts`, by itself: `E2E_TOGETHER=1 TEST_AMQP_URL=… npx playwright test tests/together.spec.ts`. `ci.sh` does it when all its portals are under test | none |
| `PORTAL_IMAGES` | For `ci.sh`: take the portals out of these images, `{id}` is the portal | none |
| `REPORT_DIR` | Writes `a11y-<shard>.json`: `{"kind":"a11y","passed":true,"pages":N,"violations":0,"failures":0}`. `pages` counts page states (a page, its dialog, its record), `failures` failed tests | none |

Every finding, with its element and where it shows, is in `test-results/a11y-findings.json` after a run.

## Run it in CI

One command, on `ubuntu-24.04` with Node 24 and Docker (both there on a GitHub runner with `actions/setup-node`):

```sh
PORTAL_IMAGES="suryanshbusiness/dashapp-portal-{id}:$GITHUB_SHA" REPORT_DIR="$GITHUB_WORKSPACE/ci-report" \
bash core/platform/e2e/ci.sh 1/4
```

`ci.sh` takes the server and the web app out of the portal images of the commit (`unpack.sh`), starts MongoDB (`core/ci/mongo.sh`),
installs this package and Playwright's Chromium, and runs the tests. Without `PORTAL_IMAGES` it tests the portals in
`core/platform/out/<id>/{portal,web}`. That is what the workflow does: its images job puts every portal there once, the ones
it did not build out of their images, and hands the folder to all shards, because Docker Hub counts every pull. It ends with an error when a test fails or a page has
a finding, and names them in the log and in the run summary. All portals are about 70 minutes of tests (14 minutes here with
6 workers), so use several jobs side by side: the argument is the shard, `1/4` to `4/4`. A shard is a part of the tests; a
portal whose tests fall into two shards starts in both. `E2E_PORTALS` limits a run to the portals a change touches: their
own folders, or all when `ui` or `engine` changed.

Each shard writes `$REPORT_DIR/a11y-<shard>.json`; for the pull request add up the numbers of all shards.

## Add to it

- A new page: nothing to do. If its records are written only by the portal's own code, `src/seed.ts` stores them as
  documents; a portal that needs better data gets an entry in `src/seeds/index.ts`, through the portal's own routes.
- A new rule on a field: the sample values may break it. The test `<portal>: takes the sample records` then names the
  field; give it a fitting value in `SPECIAL` in `src/values.ts`.
- A longer flow: `tests/flows.spec.ts`, in organization B, which starts empty.
