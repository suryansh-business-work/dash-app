# Tests portal

`tests.dashapp.cloud`: how good a business's software is. Its CI sends test results and coverage; its people run manual
test cases step by step; the portal says how ready each project is for release, which tests are flaky, what broke since
the last run, and which bugs are open.

The portal never runs tests, never executes code and never opens a link it is given. Nothing about any repository is
built in: projects, suites, kinds of tests, case types, board columns and environments are the organization's own.

- `portal.json`: 12 modules, 6 option lists, KPIs, charts and sections.
- `server/`: the engine plus an `Extension`. `intake.rs` is the public API a CI posts to, with `tokens.rs`, `report.rs`
  (the JSON shape), `junit.rs` on `xml.rs` (a small XML reader without DTDs or entities of its own) and `coverage.rs`.
  `code.rs` keeps what a code scanner found, `load.rs` the figures of load tests, `errors.rs` turns errors of the
  organization's apps into bugs and crashed screens, `scenarios.rs` lists every automated test with its last result,
  `case_log.rs` says who changed what on a case, `overview.rs` answers the front page.
  `runs.rs` reads, compares and finds flaky tests, `confidence.rs` scores, `manual.rs` and `steps.rs` run cases by hand,
  `desk.rs` has a case's page and comments (only the writer of a comment may change it), `bug_share.rs` the link that
  lets somebody without an account read one bug (`/s/<token>`; never people, files, the stack or the ticket), `bugs.rs`, `settings.rs`, `routes.rs`, `mcp.rs`. End-to-end tests are in
  `src/tests.rs` and `src/story_tests.rs`. The platform team's end to end and stress tests are `e2e.rs`, `stress.rs`,
  `safety.rs`, `github.rs` (what is asked of Integrations), `prefs.rs`, `platform.rs` (routes) and `platform_mcp.rs`, with
  tests in `platform_tests.rs`.
- `web/`: the generated app plus pages of its own (`src/custom.tsx`), each with a vitest test next to it.

## Modules

| Module | What it holds |
| --- | --- |
| `projects` | An app, website or service: its main branch, owner, and whether it is archived (then its CI is refused). |
| `suites` | Groups of test cases of a project. |
| `flows` | The catalogue of flows by part of the business and feature: who does it, the steps, the review, the manual case and the automated test that check it. |
| `cases` | Manual test cases: what to do and what should happen per step, priority, type, stage (the board's column), app or area, environment, day it is due, assignee, files, and the automated test that covers it. |
| `plans` | A saved choice of cases (suite, types, priorities, stages, tags). |
| `manual-runs`, `case-results` | A run of chosen cases and the result of each: steps as they were when the run began, a mark and note per step, evidence, who and when. |
| `test-runs` | An automated run in short. Its tests, files and metrics are in collections of the portal's own. |
| `bugs` | Bugs, by severity and status, with the steps to see them and the day they are due. One failure has one open bug: raising it again counts it. |
| `e2e-runs` | Every end to end run started from here: who, when, trigger (by hand or schedule), branch, suites, status and result. |
| `safety-mode` | One record per organization: whether outgoing messages are held for a run, which, until when, and what to clear after. |
| `alerts` | A failure message for a Slack channel; Communications posts it. |
| `stress-runs` | Every stress test: scenario, users, seconds, target, status, and what the runner measured. |

`manual-runs`, `case-results`, `test-runs`, `e2e-runs`, `safety-mode`, `alerts` and `stress-runs` are `"writes": "extension"`: only
the routes below write them.

## Sending results (`/api/ci/...`, public, with a token)

A token belongs to one project, is shown once, is kept only as a hash, can expire and be revoked, and says when it was
last used. Send it as `Authorization: Bearer dtt_...` or `x-api-key`. The portal's page "Connect your CI" has a GitHub
Actions step and curl commands to copy.

| Route | Does |
| --- | --- |
| `GET ci/check` | Says whether the token works, and for which project. |
| `POST ci/results` | JUnit XML, or `{ "tests": [{ name, suite, file, status, durationMs, message, details, flaky }], "metrics": { "p95Ms": 320 }, "status", "startedAt", "durationMs" }`. A test may also have `steps: [{ name, status }]` and `links: [{ label, url }]` (video, screenshots, trace). |
| `POST ci/quality` | What SonarQube or another scanner found: see below. |
| `POST ci/inventory` | `{ "places": [{ name, files, tests, mocks }] }`: how many tests and mocks each part of the code has. The newest count of a branch replaces the one before; the page "Tests and mocks" shows it. |
| `POST ci/coverage` | An lcov report, Istanbul's `coverage-summary.json`, or `{ "lines": 87.5, "branches": 70, "functions": 91 }`. |

A **load test** may add, to the same JSON, how its figures went and every address it called:
`"timeline": { "seconds": [0, 10], "series": { "users": [10, 50], "p95Ms": [120, 180] } }` and
`"endpoints": [{ "name": "GET /orders", "count": 900, "errors": 4, "p50Ms": 40, "p95Ms": 320, "p99Ms": 700 }]`. They show
inside the run, in the trend over runs, and on "API speed".

A **code report** (`POST ci/quality`) is JSON. Only `gate` or one count is needed:
`{ "tool": "SonarQube", "gate": "OK", "bugs": 0, "vulnerabilities": 1, "hotspots": 2, "smells": 40, "duplicationPercent": 1.2,
"coveragePercent": 88, "lines": 52000, "debtMinutes": 240, "issues": [{ "type", "severity", "message", "rule", "file", "line", "link" }] }`.
`tool` may be called `kind`, the gate is `OK`, `passed`, `ERROR` or `failed`, and at most 200 issues are kept. The
scanner's own address and token stay in the CI. A failed gate on the main branch stands in the way of a release unless
Settings says otherwise.

The query says what the report is about: `run`, `kind`, `branch`, `commit`, `link`, `environment`, `author`, `name`;
`part` for one shard of several; `chunk` and `chunks` for a report cut into pieces. A run is known by project, kind and
`run` (else the commit, else the report itself), so sending it again updates it and never adds a second one. Answers: 201
for a new run, 200 for a known one, 202 for a piece that waits for the rest.

Limits: 250 KB a request and 40 pieces a report, 10,000 tests a part, 50 parts and 50,000 tests a run; 240 requests a
minute from one address and 600 for one organization. Past a limit the answer says which.

## API of its own (`/api/o/:org/...`)

Anyone who can open Tests in the organization reads, runs cases and raises bugs. Tokens, settings and deleting automated
runs are for owners and admins; finishing, reopening and deleting a manual run also for the person who started it.

| Route | Does |
| --- | --- |
| `GET quality?project=` | Release confidence: score, level, signals with their weights, and what stands in the way. Without `project`, of every project in use. |
| `GET run-choices`, `trend?project&kind&branch&days`, `flaky?project&kind&branch`, `history/:test?project` | Branches and kinds with runs; runs over time; flaky tests and why; one test over its runs. |
| `GET front` | The overview: runs, failures, crashed screens, open bugs, manual runs and scans lately. |
| `GET scenarios?project&kind&branch` | Every automated test with its last result, steps, links and the case it covers; and cases whose test never ran. |
| `GET figures?project&kind&branch&days`, `speed?project&kind&branch` | Figures the runs sent, run by run; every address from the newest load test beside the one before. |
| `GET code-quality?project&branch` | The newest code report of each tool, and the ones before it. |
| `GET screens?app&crashed&days` | Screens of the organization's apps that had errors, the most first. |
| `GET cases/:id/changes` | Who changed which field of a case, and when. |
| `GET runs/:id`, `runs/:id/tests?status&q&suite&sort&page`, `runs/:id/compare?with=`; `DELETE runs/:id` | One run, its tests, and what newly fails, is fixed, slower, added or gone since the run before (or any other run). |
| `POST runs/:id/bugs`, `case-results/:id/bug` | Raises a bug for a failure, or answers the open one it has. |
| `GET/POST ci/tokens`, `DELETE ci/tokens/:id` | Tokens: list, make (the secret is in this answer only), revoke. |
| `GET/PUT tests-settings` | Weights, levels, the coverage a release needs, bugs by themselves, after how many times an error is a bug, whether the scanner's gate counts, how many cards a board column holds, days to keep runs. |
| `GET cases/:id/page`, `POST cases/:id/comments`, `DELETE cases/:id/comments/:comment` | A case with its history, bugs, automated test and comments. Its files (`attachments`, at most 10, the engine's own limit) show in the page as a gallery: pictures as they are, other files by name. |
| `POST cases/:id/delete` (`{reason, version?}`), `GET case-deletions` | Deletes a case with a reason (3 to 500 characters) and removes its files at once, except a file another case or bug also holds. The reason and the names of the files that went and stayed are kept in `case_deletions`; each removed file is told to Uploads as `tests.files.deleted` with the person and the `reason`. A case deleted any other way (the generic API, MCP or a bulk delete) loses its files too, when the portal hears `tests.cases.deleted`, with a plain reason. |
| `POST bugs/:id/ticket` | Asks Time Tracker for a ticket of the bug. A bug that has one is answered as it is; a closed one, or one that is not a bug, is refused. |
| `GET bugs/:id/page` | One bug as its own page (`?bug=<id>` of the Bugs section, so it survives a reload and a bookmark): times seen in each environment (kept from the errors Logs tells of, `app_error_envs`), people affected, the device (platform) it was seen on last, the error and its stack, and the changes of its status from the change log. |
| `POST manual-runs`, `GET/PUT/DELETE manual-runs/:id`, `POST manual-runs/:id/{assign,finish,reopen}` | A manual run from a project, a plan, chosen cases or the failed cases of an earlier run; its detail has the report. |
| `PUT case-results/:id` | Marks and notes per step, the result, a note and evidence. A failed or blocked case needs a note. |

Every six hours, runs older than the organization's limit (180 days unless changed, 0 keeps them) are deleted with their tests.
Bugs stay. Release confidence reads the newest run of each kind on a project's main branch.

## End to end and stress tests (platform team only, staging only)

Pages, routes and tools of this part answer the platform team alone (a signed-in super-admin, or the operator's own
client); anyone else gets 403. Their sections are marked `"admin": true`. The portal holds no GitHub or Slack key: it
asks Integrations (`tests.connection-requests.created`, answered by `integrations.connection-answers.created`) to start a
workflow (`github.workflow-dispatch`) and to list the Slack channels (`slack.channels`).

| Route | Does |
| --- | --- |
| `GET/PUT e2e/settings` | The project, repository, workflow file and branch, suites, the schedule (daily or weekly, time in UTC), the safety mode (hold messages, hold one-time codes, clear the test accounts' held messages, their email domain and phone, the longest a run may take) and the failure alert (a channel of `slack.channels`). A save names the version it read; a stale one answers 409. |
| `GET e2e/runs`, `POST e2e/runs` | The newest runs and the safety mode; start one (`{ ref?, suites?, project? }`; what is left out comes from the settings). The portal makes the run's `dispatch_id` and gives it to the workflow as an input, with `suites` (comma separated) and `safety_mode`. One run at a time: 409 while one is going. |
| `POST e2e/safety/end`, `GET e2e/channels` | End the safety mode by hand; the channels of the Slack workspace. |
| `GET/PUT stress/settings` | Switch stress tests on, the workflow, the one allowed host (it must have a label called `staging`; its subdomains are allowed too), most users, longest run, the percent of failing requests that stops a run, and how full the server may be. |
| `GET stress/runs`, `POST stress/runs` | The newest stress tests with the limits; start one (`{ scenario, users, durationSeconds, rampSeconds, target }`). The limits are checked here and again when the runner begins: https only, no credentials, port 443, the allowed host or below it. The workflow gets `dispatch_id, scenario, users, duration_seconds, ramp_seconds, target`. |
| `GET stress/runs/:id`, `POST stress/runs/:id/stop` | The live view (the run and a point per report; the page asks again every 3 seconds while it is on); ask the runner to stop. After each report of a running test Tech answers how full DashApp's own server is (`tech.server-load.created`): it is shown with the report, and a processor or memory at the limit in two reports after each other stops the run. |

**Results.** The workflow sends its test results as always (`POST ci/results?run=<dispatch_id>&kind=e2e`, with its project's
token). A finished test run whose `run` is a started run's id settles it (passed or failed), ends the safety mode and, if
it failed, writes one `alerts` record. A run that gives no result within the settings' minutes is "timed out". The
schedule starts at most one run a day, and a run that is already going stops a second start.

**Stress runner** (the same token, run must be of its project): `POST ci/stress/:dispatch_id/claim` (the runner begins; the
answer has the scenario, users, seconds, ramp and target, or `accepted: false` when the limits changed), `.../report`
(`{ users, requests, errors, rps, p50Ms, p95Ms, p99Ms }` of the last seconds; the answer says `stop: true` after a Stop, or
when more than the settings' percent of the requests failed) and `.../finish` (`{ outcome?: "failed", summary?, message? }`). A
test nobody picks up in 15 minutes, or that stops reporting for 3, ends as timed out or failed. Reports are kept for 30 days.

**Safety mode.** A run with any safety setting on writes the `safety-mode` record before the workflow starts, and ends it
when the run ends, by hand, or at the longest time. Its changes are the events `tests.safety-mode.created` and
`tests.safety-mode.updated` (`active`, `muteMessages`, `holdOtp`, `purgeTestData`, `testDomain`, `testPhone`). Communications
reacts: it pauses the channels while the mode is on (one-time codes are skipped, as for any paused channel), and when it
ends clears the held messages of the test accounts if asked, and un-pauses only the channels it paused itself.
The alert is an `alerts` record (`tests.alerts.created`) that Communications turns into a Slack message.

The workflow files are the organization's own: they must declare the inputs above, and the CI keeps its scanner and
repository secrets. The scanner's own address and token stay outside this portal.

## Events

Out: the engine's record events of every module, such as `tests.test-runs.created` and `tests.bugs.created`, for Workflows
and other portals. In: `tech.bug-requests.created` ("Create a bug" on an error in Tech) raises a bug in the project named like the
app, made when there is none; the same error is counted on its bug until that is closed. `logs.bug-requests.created` ("Open a
bug" on an error group in Logs) does the same. `logs.error-reports.created` counts each error group, and one seen as often
as Settings says (5 times unless changed, 0 never, at most 20 bugs a day) becomes a bug by itself: one per group, with its
count and people. `logs.error-decisions.created` moves that bug: resolved makes it fixed, ignored not a bug, and an error
that comes back opens it again. Every handler may hear an event twice and counts it once. The portal also hears its own
`tests.cases.*`, for the history of a case, and its own `tests.test-runs.*`, which settles an end to end run, and the
answers of Integrations.

"Make a ticket" on a bug sends `tests.ticket-requests.created`. Time Tracker makes one ticket per bug, and its `tracker.tasks.*`
with the `source` `tests.bugs:<id>` put the ticket's key, address and state on the bug. A finished ticket does not change the
status of the bug; a deleted one leaves the bug free for another.

## MCP tools

Every tool checks the same permissions as its route. The ones that change something ask for a reason; those marked * also
need a person's yes.

| Tools | For |
| --- | --- |
| `tests_overview`, `tests_error_screens`, `tests_scenarios`, `tests_figures`, `tests_api_speed`, `tests_code_quality`, `tests_case_changes` | What the pages of the same names show. |
| `tests_release_confidence`, `tests_get_run`, `tests_list_run_tests`, `tests_compare_runs`, `tests_flaky`, `tests_history`, `tests_trend` | Reading results. |
| `tests_raise_bug`, `tests_delete_run`* | Acting on an automated run. |
| `tests_get_case`, `tests_get_bug`, `tests_make_ticket`, `tests_delete_case`* (with a reason), `tests_case_deletions`, `tests_comment_case`, `tests_start_manual_run`, `tests_get_manual_run`, `tests_assign_cases`, `tests_record_result`, `tests_finish_manual_run`, `tests_reopen_manual_run`, `tests_delete_manual_run`* | Manual testing. |
| `tests_list_ci_tokens`, `tests_create_ci_token`, `tests_revoke_ci_token`*, `tests_get_settings`, `tests_save_settings` | Setup. |
| `tests_e2e_runs`, `tests_e2e_start`*, `tests_e2e_get_settings`, `tests_e2e_save_settings`, `tests_safety_mode`, `tests_safety_mode_end`, `tests_slack_channels` | End to end runs and the safety mode (platform team). |
| `tests_stress_runs`, `tests_stress_start`*, `tests_stress_live`, `tests_stress_stop`, `tests_stress_get_settings`, `tests_stress_save_settings` | Stress tests (platform team). |

The engine's record tools cover projects, suites, cases, plans and bugs.
