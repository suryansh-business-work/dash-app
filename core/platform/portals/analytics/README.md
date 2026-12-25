# Analytics portal

`analytics.dashapp.cloud`: product analytics for an organization's own apps and websites, the growth funnel, revenue,
provider costs, test health, dashboards people make themselves from the records of every portal, insights, goals, alerts,
scheduled report mails, monthly targets of people, a growth planner, app downloads, and dashboards of other departments:
payments, payouts, what became of the money, customers, messages and their cost, campaigns, content, support, people,
staff targets, legal, website forms, links and coupons. The platform team also sees how the platform itself is doing.

Records (`portal.json`): goals, reports, sources, funnels, revenue (payments), costs, test runs, alerts, mail
subscribers, deliveries, Slack notices and chart notes. The extension (`server/src`) adds event ingestion, the views computed from events, the
business dashboards, and the hourly alert checks and scheduled mails.

## Sending events

1. Add a **source** (Tracking setup), one per app or website.
2. An owner or admin creates an **ingestion key** for it. The key is shown once and stored only as a SHA-256 hash.
3. A website puts one tag on every page (`web/public/tracker.js`, shown with the key in it when the key is made):

```html
<script defer src="https://analytics.dashapp.cloud/tracker.js" data-key="pak_…"></script>
```

   It sends visits, pages (also of single-page apps), clicks and where on the page they were, how far a page is
   scrolled, rage clicks, errors and time in front by itself. `dashapp.track(name, properties)` sends an event of your
   own, `dashapp.identify(id)` names a signed-in person, `dashapp.identify(id, { name, email, phone })` also says who
   it is, `dashapp.reset()` forgets them. `data-version="2.1.0"` tells the version of the site. `data-consent="required"` waits for `dashapp.consent(true)`; `data-private` on an
   element keeps its text out, `data-track` names it. A browser that sends Do Not Track or Global Privacy Control is
   never tracked. No cookie is set. Somebody who puts the website on their device as an app sends `app_install`.
4. An app or a server sends batches itself:

```
POST /api/analytics/ingest
x-analytics-key: pak_…
content-type: application/json

{ "userId": "u-1", "deviceId": "device-123", "events": [
  { "eventName": "screen_view", "clientEventId": "8f0c…", "sessionId": "s-1",
    "occurredAt": "2026-12-12T10:00:00Z", "platform": "web", "screenName": "Home" } ] }
```

- 1 to 50 events a batch. Each needs `eventName` (snake_case), `clientEventId` (unique per device: a retried batch is
  stored once), `sessionId` and `occurredAt`. `userId` and `deviceId` may be set on the batch or on each event; an
  event with neither is dropped.
- Optional: `platform` (web, mweb, ios, android, desktop, server), `appVersion`, `osVersion`, `deviceType`,
  `screenName`, `previousScreen`, `path`, `title`, `elementId`, `elementType`, `elementName`, `elementText`,
  `targetHref`, `durationMs`, `properties` (an object, at most 20 keys).
- Parts of a page (`component_view`, `elementId`, `exposure_ms`, `box_x`, `box_y`, `box_w`, `box_h`, `page_w`, `page_h`) are in "Component heatmap" below.
- Optional `context` on the batch says where the visit came from: `referrer`, `utmSource`, `utmMedium`,
  `utmCampaign`, `utmTerm`, `utmContent`, `landingPath`, `language`, `timeZone`. The first batch of a session that
  tells something wins. The channel, browser, system and device type are worked out from it and the `User-Agent`; the
  country from the time zone. Neither the address nor the `User-Agent` is kept, and paths are kept without their query.
- Optional `person` on the batch, `{ name, email, phone }`: who `userId` is. It is dropped unless the organization keeps
  names (Tracking settings).
- For heatmaps: `click_x` and `click_y` (0 to 100, from the left and top of the whole page) in the properties of
  `element_click`, and `scroll_depth` (0 to 100, the furthest seen) in those of the next `screen_view` (with
  `previousScreen`) and of `app_background`. Apps send them the same way.
- A website source with a domain takes events only from pages of that domain and its subdomains (`403` otherwise).
  Web events of known robots are dropped. `DNT: 1` or `Sec-GPC: 1`, and stopped tracking, answer `202` with nothing
  accepted.
- Events dated more than 5 minutes ahead are clamped to now; events older than 7 days are dropped.
- `GET /api/analytics/site` with the same key header answers what the script does beside tracking: `{ googleTag }`.
- Privacy: property names that look secret or personal (password, token, otp, card, email, phone, address…) and free
  text (message, body, comment…) are dropped; emails and long digit runs in text are masked.
- Answers `202 { accepted, duplicates, dropped }`, `401` for a missing or revoked key, `403` for a paused or deleted
  source, `422` with `fields` (`events.2.eventName`) for a bad batch, `429` past 600 requests a minute from one
  address or 12,000 for the organization.
- The route is a public write route (the engine's `Extension::public_routes`): the key authenticates it, so it skips
  the write guard and answers CORS for any origin (no cookies), and a website's own pages may send to it directly.
  An ingestion key in a web page is visible to its visitors: it only adds events to its source; revoke it to stop it.

Events the views read: `screen_view` (screens, entries, exits, time on screen), `element_click` (clickstream),
`app_background` (ends foreground time), `app_crash`, `render_error`, `network_failure` (errors), `rage_click`,
`dead_click`, `excessive_back` (frustration), `sign_up` and `purchase` (growth funnel, retention by sign-up),
`app_install` (the first start of an app on a device, for App downloads).

## Pictures behind heatmaps

Records of `screen-pictures` (section Screen pictures, Product) keep a picture of a page or screen: its name as the tracking
sends it, the platform it is for (`any`, or one platform, which wins on that platform) and one PNG, JPEG or WebP of the whole
page, from top to bottom, up to 8 MB. One picture for each screen and platform (422 for a second). The heatmap answers
`picture: { id, url, platform, record }` (or `null`); the page lays its grid over the picture and takes the picture's shape, so a
click lies where it was made, also in the image it saves. The component heatmap and `get_heatmap` carry the same picture. The
file is the organization's own: only its members read it.

## Component heatmap

The tracking script watches every element with `data-track="name"` (at most 40 on a page, never one inside `data-private`) and,
when a visit leaves the page or the tab goes to the background, sends one `component_view` event for each that was at least half
in view for half a second or more: `elementId` is the name; `properties` hold `exposure_ms`, where it lies (`box_x`, `box_y`,
`box_w`, `box_h`, percent of the whole page, as clicks are placed) and `page_w`, `page_h` in pixels. Apps send the same event.
`GET components?screen=` answers per part: `views` (events), `clicks` (`element_click` with the same `elementId` on the screen),
`clickRate`, `seenShare` (of the screen's views, at most 100), `averageExposureMs`, `box` (averaged; `null` when no place was
told) and `ignored`: seen by at least 20 visits and never clicked. It is time in view, never eye tracking. The page draws the
parts over the screen's picture, or in the shape of the page (`pageRatio`), shaded by time in view, clicks per view or ignored.
Tool: `get_component_heatmap`.

## Google tags

A website's source may have the id of a Google tag (`G-…`, `GT-…`, `AW-…`) and a switch. The tracking script asks for it
once an hour and loads it, only for visitors who may be tracked and not when the page loads it already; taking consent
back switches it off. A site with a content security policy must allow `https://www.googletagmanager.com` and
`https://*.google-analytics.com`.

## Identity

A signed-in event belongs to its `userId`. A signed-out event belongs to the person last signed in on its device, so
browsing before sign-in is not a second person; a device nobody signed in on is a visitor (`d:<deviceId>`).

## Views

| Section | API (`/api/o/<org>/analytics/…`) |
| --- | --- |
| Product overview | `GET product` (with `habits`: how often people come back) |
| Visitors | `GET traffic?credit=last\|first` and any grouping as a filter (`channel=email&country=IN`); grouped by country it is also drawn as dots on a world map (a country's middle; no city: no address is kept) |
| Live | `GET live` |
| Events | `GET events?name=` (`adoption`: the share of the period's people), `GET event-list?name=&kind=screens\|clicks\|errors\|frustration&screen=&element=&person=&session=&source=&page=&pageSize=`, `GET event-list/<id>` |
| Sessions | `GET sessions?problem=any\|errors\|frustration&person=&page=&pageSize=`, `GET sessions/<id>`. "Make a test case" on a visit writes its steps up to the last problem, how exact they are (known by id, by words only, or not known) and a draft Playwright test for a website (`testCase.ts`, in the browser; nothing is kept or run) |
| Screens, Clickstream | `GET screens?name=`, `GET elements?element=&screen=` |
| Journeys | `GET journeys?start=&length=2..6` |
| Funnels | `POST funnel` `{ steps, windowDays }`, `GET funnel-steps` (what was really sent, and ready-made funnels) |
| Retention | `GET retention?basis=first-seen\|signed-up&weekly=` |
| Time spent | `GET time-spent` |
| Heatmaps | `GET heatmap?screen=&by=before\|platform\|version&against=` (10 columns and 20 rows of the page, scroll depth, the difference in points; each saves as an image that names its page and days; `picture`: the one kept for the screen, below) |
| Component heatmap | `GET components?screen=` (named parts of a screen: seen by, clicks, time in view, where each lies, below) |
| Users | `GET users?q=` (id, and name, email or phone where kept), `GET users/<id>` |
| Tracking health | `GET tracking-health`, `GET event-names`, `PUT event-names/<name>` `{ description }` |
| Predictions | `GET predictions` (below) |
| Working time | `GET board/tracker` (from the events of the Time Tracker) |
| App downloads | `GET board/installs`, `POST installs/import` `{ source, platform, file, preview }`, `GET installs/missing` (below) |
| Payments, Payouts, Support, People, Staff targets, Legal, Website forms, Links and coupons, Where the money goes, Customers, Messages and costs, Campaigns, Content | `GET board/<payments\|payouts\|support\|people\|staff\|legal\|forms\|links\|money\|customers\|messages\|campaigns\|content>` (below) |
| Server, Database, Answer times, Background jobs, Server keys | `GET board/<server\|database\|answers\|background\|keys>` (platform team, below) |
| Stored data | `GET storage`, `POST storage/count`, `GET stored-sources`, `POST bulk-delete/count`, `POST bulk-delete` (below) |
| Background jobs | `GET jobs`, `GET jobs/<key>/runs?page=`, `POST jobs/<key>/run`, `GET/PUT storage/all` (platform team) |
| Data access | `GET/POST grants`, `GET readers`, `PUT readers/<area>` |
| Reports | `GET reports/<id>`, `POST reports/<id>/send` |
| Dashboards | `GET/POST dashboards`, `GET/PUT/DELETE dashboards/<id>`, `GET dashboards/<id>/data`, `GET dashboards/<id>/export?format=`, `POST dashboards/<id>/send`, `GET metrics`, `POST metrics/<read\|behind\|explain>` (below) |
| Insights | `GET insights`, `POST insights/explain` |
| Team targets | `GET/POST team-targets?month=&person=&status=`, `GET/PUT/DELETE team-targets/<id>`, `POST team-targets/<id>/<report\|review\|reopen>`, `GET team-targets/summary`, `GET/PUT team-targets/settings` (below) |
| Growth planner | `GET/POST planner/models`, `PUT/DELETE planner/models/<id>`, `POST planner/calculate`, `GET/POST planner/plans`, `GET/PUT/DELETE planner/plans/<id>` (below) |
| Chart notes | `GET notes` (those of a period; written as records of `chart-notes`) |
| Growth, Revenue, Costs, Testing | `GET board/<growth\|revenue\|costs\|testing>` (`suite=` for testing) |

A figure nobody measured is `null` and shown as "No data yet", never as 0. A screen's experience score (0 to 100) falls
with bounces, exits, errors and frustration, and needs 20 views. One read takes at most 200,000 events; `truncated`
says when a period has more.

Testing shows dashapp's own CI runs, so only platform admins see it (403 for everyone else).

Every view takes `days` (7–365) or `from`/`to` (at most a year), `offset` (the viewer's minutes east of UTC, so days
are cut where they live) and, for product views, `platform`. `preset` names a period instead (`today`, `yesterday`,
`this-month`, `last-month` or a month such as `2026-11`). Each figure is compared with the period of the same length
just before, or with `compare=year` the same days a year earlier.

Visitors groups visits by channel, source, medium, campaign, term, content, referring website, first page, country,
language, browser, system and device. A person counts once in each figure. Goals are the organization's goal events;
their value is the `value`, `amount` or `total` property. A goal is credited to the visit it happened in, or to the
person's first visit.

Every chart can be saved as an image: the frames of a dashboard from their menu, the charts of the other pages with the
button under them.

## Dashboards of departments

They count what other portals tell about single records. Nothing is read from another portal: `_facts` keeps one row per
record with the few fields a dashboard needs, made from the record events in the table. Fields a portal calls private are
never kept; employees and people who accepted are kept as a hash, agents and payees as they were told. Payments, payouts,
refunds, messages, campaigns, content, tickets, forms, orders, test runs, errors, sign-in checks and deletion requests go three years after their last change. Counting starts with the first event that arrives; `since` in the answer says when, and a
period is compared with the one before only when that was counted whole.

| Dashboard | Made from | What it cannot know |
| --- | --- | --- |
| Payments | Finance: payments and failed payments | a try again at the provider that Finance does not record |
| Payouts | Finance: payouts, withdrawals | |
| Support | Support: tickets, with their first reply | |
| People | HR: employees | who left before Analytics listened |
| Staff targets | HR: targets, joined to the department of the employee | targets of people HR has no employee for |
| Legal | Legal: policies, acceptances | who was never asked: the rate is of those who ever accepted it and, per policy, of those Legal told about the wording |
| Website forms | Website: submissions; page views of your own tracking | views of a page without the tracking script |
| Where the money goes | Finance: payments, refunds, payouts and withdrawals | provider fees before the provider told them |
| Customers | Shop: customers; of email, phone and address only whether they are filled in | people of your own app who never bought in the shop |
| Messages and costs | Communications: messages, without their text or recipient | a price Communications did not write down |
| Campaigns | Marketing: campaigns and their recipients, without who they are | what a campaign's messages cost, unless it is written on the campaign as spent |
| Content | Marketing: content plan and social posts | |
| Links and coupons | Marketing: links, their clicks (`marketing.link-clicks.updated`) and coupons; shop orders; visits of your own tracking | clicks from before Analytics listened, and the visits of a link without campaign tags, which look like any other |
| Manual tests | Tests: manual runs (`tests.manual-runs.*`) with their counts of passed, failed, blocked, skipped and left cases, per environment | cases run outside a manual run |
| Automated tests | Tests: runs its CI reports sent (`tests.test-runs.*`): passed, failed and flaky tests, time, and the newest line, branch and function coverage of each project | coverage of a single package or file: Tests tells one figure per run, so a package needs a project of its own there |
| Social accounts | Marketing: followers of each account, remembered once a day (`marketing.channels.*`), and likes, comments, shares and views of the posts | followers from before Analytics listened, and the reach of an account: Marketing does not tell it |
| Errors by release | Tech: errors counted together (`tech.error-groups.*`), without their text | single log lines, and how many people an error met |
| Trust and safety | Tech: sign-in checks and requests to delete an account, without the person, the address or the place | reports about members or content (no portal tells them), and blocked callers, which Tech shows to the platform team only |
| Stored files | every portal: its files (`<portal>.files.*`), of each only the size and the kind | files a portal has not told about yet; one tells its older files once, on the day it first can, and they count as new that day |

## The platform itself

Six dashboards under Platform are for dashapp's platform team; the server refuses everybody else (403), also for the export
and the tool. They are no dashboards of an organization: alerts, reports, mails, targets and own dashboards cannot name
them. Nothing is read from another portal. `_readings` keeps what Tech tells (`tech.readings.snapshot`) for 400 days;
`_tool_calls` and `_server_faults` keep, for 100 days, how long each call of a portal's tool took
(`<portal>.mcp-calls.created`) and the errors of its server (`<portal>.server-errors.created`), without who called or what
the error said.

| Dashboard | Shows | What it cannot know |
| --- | --- | --- |
| Server | Processor, memory, disk, load, restarts, busiest days | single containers |
| Database | Size, growth, records, ping with p95 | databases Tech's sign-in may not see, and queries |
| Answer times | How long portals take to answer and tools take to run (usual, p95), failures, errors per portal | the time of each API route: the engine does not tell it |
| Background jobs | Failed runs per job and portal | runs that went well, and how long they took: the engine does not tell them |
| Server keys | Missing and set keys per service, of the organization's list in Tech | |
| Stress tests | Per scenario: runs, completed, failed requests, requests per second, the slowest p95 and p99, most users (`tests.stress-runs.*`, of the organization that is open) | the measurements during a run |

## App downloads

Two numbers that are never mixed: **downloads** as a store counted them, and **first starts**, the devices that sent
`app_install` for the first time. Sign-ups are the first starts whose device sent `sign_up` after it.

Store numbers (`_installs_days`: one per organization, app, day, platform and country) come from a file on the page,
which is checked before it is brought in, or from a job of your own:

```
POST /api/analytics/installs
x-analytics-key: pak_…

{ "days": [{ "day": "2026-12-01", "platform": "ios", "country": "IN", "installs": 42 }] }
```

It takes the key of an app or a server; a website's key is public and is refused. A day sent again replaces its number.
Past days are brought in the same way. There is no direct connection to a store.

Every try, by key, by file or by the assistant, is written to a log (`_installs_log`, kept 400 days): when, how, who, the app, the
days and downloads it held, or why it was turned away. `GET installs/log?page=` answers it newest first, 50 to a page, to
managers only. The page shows it under the store numbers.

## Who opens the ready dashboards

Owners and admins decide per dashboard (`_board_readers`): as usual, owners and admins only, chosen members, or everybody
in Analytics. As usual, the dashboard of a department opens for who may open the portal it is about. The rule is checked
on the server for the page, its export, saved reports (they name what is closed), insights, alerts, figures on dashboards
people make, and the AI tools. The record lists of Revenue and Costs are the engine's own and stay open to everybody in
Analytics; Working time is always for owners and admins.

## Dashboards people make themselves

A dashboard (`_dashboards`) is a name, a usual period, who may open it (`private`, `people`, `team`), an optional mail
schedule and at most 24 figures. A figure is a `metric` and how it is drawn (`number`, `line`, `bar`, `parts`, `list`):

- `{ source: "records", portal, module, measure, number?, field?, value? }`: what records of a portal did. `measure` is
  `created`, `deleted`, `reached` (got `value` of `field`, when added or later) or `average` of `number`; `number` adds
  a number field up; `field` without `value` splits the figure.
- `{ source: "events", event, field?, value? }`: an event of the own apps, split by platform, screen or version.
- `{ source: "figures", figure }`: a figure of the ready dashboards, such as `revenue-collected`.

Records are counted from the events every portal sends (`_activity_days`: one row per organization, day, portal, module,
field and value, with how many were created, deleted and reached and the sums of their number fields). A file field is
counted only as `yes` (a file is attached) or `no`, such as the claims that have no bill; never the file or its name. Nothing
is read from another portal, and no record is loaded for a chart. Counting starts with the first event that arrives: a figure is
`waiting` before that, and `since` says when days before it are not known. Private fields are never counted.

- `GET metrics` lists what the caller may pick. `GET dashboards` also answers ready-made dashboards (`templates`) made of
  what the organization's portals really have: among them staff expense claims with and without a bill, the limits of the AI
  portal that were used up, and logs and errors.
- People see a figure only of portals they may open, also on a dashboard shared with them: its card is `hidden` for the
  rest. Owners and admins see every figure. The owner changes a dashboard, and owners and admins a shared one.
- `PUT dashboards/<id>` sends `{ version, dashboard }`; `409` when somebody else was first.
- `POST metrics/behind` takes a figure apart by every field it can, what moved the most first. `POST metrics/explain`
  has the organization's AI put exactly those figures into words; numbers it writes that are not among them come back as
  `unsupported` and are shown as a warning.
- Only owners and admins have a dashboard mailed (daily, weekly, monthly or by hand) or download it.
- Each person arranges the frames for themselves (the engine's layouts) and saves them as images; so are the ready
  dashboards.

Insights compare a period with the one before: missed targets first, then bad news, then the largest changes, at most a
few of one place. Small counts and small changes are left out. Chart notes say what happened on a day ("New prices") and
are shown under every chart whose period has that day.

## Team targets

An owner or admin assigns a person a target for a month: 1 to 20 goals in the organization's own words, each with a figure
and unit or without. The person reports how far they came (a percentage, and per goal the figure reached and a note) and may
send it again until it is reviewed. A review fixes the percentage that counts and closes the month; it can be opened again
with a reason. Every step is in the target's history, and changes are told to the audit log as `analytics.team-targets.*`.
Members see and report on their own targets only. One target for each person and month; `409` when somebody else was first.

People whose report is missing get one mail a day in the last days of the month and the first of the next (`settings`:
on or off, how many days), from 9 in the morning in the organization's time zone. Mails are `deliveries` of the kind
`target`, as all mails of this portal. What HR pays by stays HR's own target: nothing here touches pay.

## Growth planner

A model names what somebody types (inputs), what is calculated (results, each with a formula over inputs and the results
above it: `+ - * /`, brackets, `ceil`, `floor`, `round`, `min`, `max`; a percentage of 20 counts as 0.2) and up to six
charts. Three come ready (leads to revenue, capacity, subscriptions); owners and admins write the organization's own. A
plan is a model with somebody's figures, kept under a name with a currency; it keeps the model it was made with. Everybody
in the portal sees plans; who made one, owners and admins change it, the rest save a copy. All figures are calculated on
the server, so the page, a saved plan and an assistant agree.

## Tracking settings

`GET/PUT settings` (owners and admins change them; Tracking setup shows them): tracking on or off, the percentage of
visitors tracked (chosen by device, so a visitor's path is whole or absent), events and paths left out, goal events,
one UTC offset for everybody's reports (without daylight saving), how long events are kept (30 to 1095 days, or forever,
which is the default) and how long visits are (`visitRetentionDays`: null is as long as events, 0 is forever). Every 6
hours a sweep deletes what is older.

With `keep_names` (off at first) the names, email addresses and phone numbers the apps send are kept beside the id
(`_known_people`), so that Users finds a person by them. Switching it off deletes them, and so does deleting a person's data.

Single people are shown to members only while `members_see_people` is on; with `reason_to_open_people` everybody says why
before opening one, and the reason goes to the audit log.

### Tracking rules

A rule (`GET/POST rules`, `PUT/DELETE rules/<id>`, at most 100) is an exception to the settings: leave out, keep a part
(1 to 99 percent) or keep everything, for everyone, a platform, a version (`1.4.*`, `<2.0`), a person, a screen, a page, an
event or an element, with a reason and, when wanted, a start and an end. Who is tracked goes from the widest rule to the
narrowest: a person's rule beats a version's, that one a platform's. Between rules of the same width leaving out wins. What is
tracked can only be narrowed. A rule that follows one person in full ends within 30 days. `GET rules/effective` says what
would be stored of something now, and by which rules.

### History, file and reset

Settings and rules are one plan. Every change is a version with who, why and what changed (`GET settings/versions`, the
newest 200); `POST settings/versions/<v>/restore` brings one back as a new version, `POST settings/reset` goes back to the
start. `GET settings/export` is the plan as a file, without rules about single people; `POST settings/import` takes one, and
first only says what would change.

### Access to tracking data

Owners and admins may do everything. A member gets more through a grant (`GET/POST grants`, `POST grants/<id>/end`): look at
single people, download, change tracking or delete data, for a reason and for at most 90 days. It ends by itself.
`GET my-rights` says what the caller may do.

## Stored data and jobs

Once a day, and when an owner or admin asks, Analytics counts what each organization stores (`_storage_days`): rows and
size per kind, and how fast it grows. The platform team can give an organization a limit (`_storage_limits`). Owners and
admins are mailed at 80 and at 100 percent. **A limit only warns**: nothing is refused or deleted by itself.

Who may delete tracking data deletes a part of it: a range of days, a source, events, visits or both. First it is
counted; the delete takes the same choice with those counts and a reason, and `409` says when more arrived since.
The audit log keeps it as `analytics.tracking-data.deleted`.

Background jobs (platform team): alerts and mails every 5 minutes, deleting old data every 6 hours, counting storage
every day. Each run is kept for 30 days (`_job_runs`) with how long it took and what it did. Run now leaves a wish
(`_job_asks`) that the server doing the jobs picks up.

## Predictions

`GET predictions` estimates for everybody seen in the last 28 days the chance that they do not come back, and that they reach
a goal, in the next two weeks. It is arithmetic, not a model: each estimate lists its reasons, and a look back says how often
the same estimate was right two weeks ago. Under 20 people there is no estimate, and the page says so.

## Tracking health

Every batch is counted per source and UTC day (`_ingest_days`): events kept, sent twice, left out (and why: tracking
off, the browser asks not to be tracked, a robot, your list, the sample, too old or about nobody) and batches turned
away (paused source, another website, mistakes). A source is quiet after a day without an event. `_event_names` is the
register of every event name (at most 500 an organization) with the meaning owners and admins give it.

## Files, targets and deleting

- `GET export/<events|sessions|screens|clicks|product|installs, or the area of a dashboard>?format=csv|xlsx|json` takes the filters of
  its page. Owners and admins only, at most 50,000 rows; `x-export-truncated: 1` says the file was cut.
- `PUT targets/<tile key>` `{ value }` (null takes it away) sets what a figure should reach; owners and admins. Totals
  have a target for 30 days, scaled to the period. Every tile then answers `target: { goal, line, met }`.
- `GET person-data?person=` counts and `POST person-data/delete` `{ person, reason }` deletes the events and visits of
  one person or device for good (owners and admins), for a privacy request.
- Changes that leave no record version are told to the audit log as `analytics.<what>`: `ingestion-keys.created` and
  `.revoked`, `tracking-settings.updated`, `mail-settings.updated`, `event-names.updated`, `targets.updated`,
  `tracking-data.exported`, `tracking-data.deleted`, `app-downloads.imported` and `.recorded`, `dashboard-readers.updated`,
  `storage-limit.updated`, `storage.near-limit`.

## Alerts and mails

- An alert watches one dashboard tile, or a figure of a dashboard of one's own (`tile: dashboard-figure`, `figure:
  <dashboard>/<figure>`, set by Watch it) (`ABOVE`, `BELOW`, `RISES BY %`, `FALLS BY %` against the period before). Active
  alerts are checked hourly; a trip mails the recipients at once, then once a day while it stays tripped. Owners and
  admins can check one by hand (`POST alerts/<id>/check`).
- An alert may name a Slack channel too, or only that. The notice becomes an `alert-messages` record; Communications
  hands it to the Slack that is connected under Integrations, and the reaction on
  `communications.slack-messages.updated` copies sent or failed back.
- Analytics mails: a schedule per organization (time, weekday for weekly mails, UTC offset; `GET/PUT mail-settings`)
  and subscribers who pick dashboards, daily or weekly. A server down through the send time sends when it is back.
- Reports: dashboards saved under a name with a period. They open any time, go out by hand, or daily, weekly (on the
  weekday of the mails) or monthly (on the first) to their recipients.
- `GET mail-state`: for each subscriber and report when a mail last went out, how it ended and why it failed, and when
  the next one goes.
- Mails are HTML with the figures in a table, what moved and a button to the page. Reports, subscribers and dashboards
  can start with a few sentences by AI (`aiSummary`); one with a number that is not among the figures is left out.
- Alerts, mails and reports write `deliveries` records (status `queued`), one per recipient. Communications turns each into an email
  (its reaction on `analytics.deliveries.created`), and the reaction here on `communications.messages.updated`
  copies sent or failed, `sentAt` and `error` back. Run state lives in `_alert_state` and
  `_mail_state`, so checks do not make new record versions.

## Use of DashApp itself

Every DashApp portal sends what its people do through the shared shell (ui `useUsage`) to the engine's `POST /o/{org}/usage`,
which tells it as `<portal>.usage.created`: pages opened, clicks with the words of the element, scrolling, the pointer every
quarter second and, once a second, the boxes of the page (where buttons, links, fields and headings are, with their words).
What is typed is never sent: a field is named by its label or placeholder, never its value; numbers of six digits and
emails in any text become `#` and `[email]`, and an element marked `data-private` shows as dots. The person is a hash of
the organization and email.

**DashApp use** (`GET dashapp-use`, owners and admins) counts people, visits, pages and clicks per portal and page, and
the most clicked elements. `_own_views` and `_own_clicks` keep 400 days. A platform admin may read every organization
together (`?all=true`). `PUT dashapp-use/settings` switches counting off or keeping visits as replays on (1 to 90 days).

**Session replays** (`GET replays`): with replays on, `_replays` and `_replay_pieces` keep the steps of each visit until
its days run out, and switching replays off deletes them all. Watching one (`POST replays/{id}/watch`) needs a reason,
which goes to the audit trail with the person; the page plays the boxes, pointer, clicks and scrolling back at 1, 2, 4
or 8 times, and every step can be jumped to. `DELETE replays/{id}` deletes one.

## Screen recordings of your apps

An app of yours may send what its screen shows, for people who agreed: `POST /api/analytics/recordings/frames` with its
`x-analytics-key` (an app key, not a website key), a JPEG of at most 512 KB as the body, and `session`, `screen`,
`platform`, `at` and `consent=true` in the query. Nothing is kept while recordings are off (the default) or without
consent. Frames are kept as files for 1 to 30 days (7 by default) and deleted with their recording. Watching asks why
and writes it to the audit trail, like replays.

## From providers

Three pages read a provider through Integrations, which keeps the keys: Analytics asks with
`analytics.connection-requests.created` and reads the answer, and keeps it 10 minutes. Under "Choose what is read" an
owner or admin writes what to read (`PUT outside`), and the id of a connection when it should not be the default one.

| Page | Reads | Kind asked |
| --- | --- | --- |
| Google Analytics | Active and new users, sessions, page views, engagement rate and average session of a GA4 property, compared with the period before; sources, pages, countries and devices | `analytics.ga-report` (the Analytics connection, with a service account) |
| Store ratings | Average rating, reviews, low ratings and stars per store, the newest reviews and whether they were answered. Google Play tells only the last week; older stars are kept here | `applestats.reviews`, `playstats.reviews` |
| Code quality | The quality gate and its conditions, bugs, vulnerabilities, security hotspots, code smells, coverage, duplication, technical debt, lines of code and the 100 worst open issues | `sonarqube.quality` |

Until the property, app or project is written, the page says so (400).

The job `analytics.stores` reads the ratings of both stores once a day for every organization that wrote an app. Of each review
the stars, the time, the version and whether it was answered are kept for two years (`_store_stars`), never its text or who
wrote it, so the figures also cover what Google Play no longer tells. A review changed at Google Play counts as a new rating. Each
reading is written down for 90 days (`_store_pulls`, `GET outside/stores/log`) and shown under Daily readings.

## AI tools (MCP)

Reading: `get_visitors_report`, `get_live_visitors`, `get_product_overview`, `get_tracked_events`,
`get_screen_report`, `get_click_report`, `list_visits`, `compute_funnel`, `get_retention`, `get_heatmap`, `get_component_heatmap`, `get_time_spent`,
`list_active_people`, `get_business_dashboard`, `get_tracking_settings`, `list_events`, `get_event`, `get_person`,
`get_journeys`, `list_funnel_steps`, `get_tracking_health`, `list_event_names`, `get_saved_report`,
`get_report_mail_status`, `count_person_data`, `list_figures_to_chart`, `read_figure`, `find_what_moved_a_figure`, `get_predictions`,
`list_tracking_rules`, `explain_tracking`, `list_tracking_versions`, `export_tracking_settings`, `list_data_access`,
`explain_figure`, `get_insights`, `list_chart_notes`, `list_dashboards`, `read_dashboard`. Changing, with the rights of the
person: `create_dashboard`, `update_dashboard` and, after a confirmation, `delete_dashboard`.

Targets and plans: `list_team_targets`, `get_team_target`, `get_team_target_summary`, `report_on_my_target`,
`list_growth_models`, `calculate_growth`, `list_growth_plans`, `get_growth_plan`, `save_growth_plan`, `delete_growth_plan`; for
owners and admins `assign_team_target`, `update_team_target`, `review_team_target`, `reopen_team_target`, `delete_team_target`,
`get_target_reminders`, `set_target_reminders`, `save_growth_model`, `delete_growth_model`.

Departments, downloads and stored data: `get_business_dashboard` reads every ready dashboard; `list_days_without_app_downloads`,
`record_app_downloads`, `list_app_download_syncs`, `get_stored_data`, `count_stored_data`, `count_tracking_data`, `list_dashboard_readers`,
`set_dashboard_readers` and, after a confirmation, `delete_tracking_data`. For the platform team `get_platform_dashboard`, `list_analytics_jobs`,
`list_analytics_job_runs`, `run_analytics_job`, `list_storage_by_organization`, `set_storage_limit`.

Changing, for owners and
admins: `send_dashboard_mail` after a confirmation, `check_alert_now`,
`describe_event_name`, `set_figure_target`, `save_tracking_rule`, `end_data_access`, and after a confirmation `update_tracking_settings`,
`delete_tracking_rule`, `restore_tracking_version`, `reset_tracking_settings`, `import_tracking_settings`,
`give_data_access`, `send_saved_report` and `delete_person_data`.

Use of DashApp, recordings and providers: `get_dashapp_use`, `get_dashapp_use_settings`, `list_replays`, `list_screen_recordings`,
`get_provider_settings`, `get_google_analytics_report`, `get_app_store_reviews`, `list_app_store_readings`, `get_code_quality`; with a reason `watch_replay` and
`watch_screen_recording`; `update_provider_settings`; after a confirmation `update_dashapp_use_settings`, `update_recording_settings`,
`delete_replay` and `delete_screen_recording`.

## Cross-portal

- Finance: an invoice updated to `paid` becomes a captured payment (reference: the invoice's id, which every
  invoice has; its number, when it has one, goes in the notes).
- AI: each usage record becomes an AI cost.
- Time Tracker: `tracker.*` totals per person and day, and claimed time, become the Working time dashboard.
