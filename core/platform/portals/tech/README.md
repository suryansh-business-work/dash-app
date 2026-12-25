# Tech portal

Engineering issues, releases and incidents, plus the technical records an organization runs on. The definition
(`portal.json`) holds the records; the Rust extension (`server/src/`) adds the calculations and workflows; the web app
(`web/src/`) adds the custom sections.

## Modules

| Module | What it holds |
| --- | --- |
| `issues`, `releases` | Engineering work and versions shipped (Support bug tickets become issues by reaction). |
| `monitors`, `incidents`, `incident-actions`, `maintenance` | Addresses checked around the clock, outages with their updates and follow-ups, planned work. `public` puts each on the status page. |
| `error-groups` | The errors of the organization's own apps, the same one counted together (written by the extension, from the Logs portal's events). |
| `status-reports` | Reports of something not working, with screenshots; visitors of the status page write them too. |
| `runtime-errors` | Errors, crashes and warnings the apps report. |
| `feature-flags` | Flags with a group (one level deep), rollout share, environments and email/domain targeting. |
| `package-updates` | Declared dependency ranges (npm or crates.io) against the newest published version. |
| `env-keys` | The important keys a platform needs to run (database, cache, queue, secrets file, public address, signing secrets, ports), per service and environment, by name only. Values are never stored. Keys of outside services (Slack, mail, payments, AI, storage, calling, social, DNS, GitHub...) are kept in Integrations: they are left out of the lists, imports and "missing" counts (`envkeys.rs`). |
| `domains`, `dns-records`, `ssl-certificates` | Registrations, records (staging twins are named `staging.<host>`; a proxy target maps a host to a port), certificates. |
| `rate-limit-rules`, `blocked-clients` | Limits per surface, app, operation or path; callers a rule blocked. |
| `login-verifications` | Sign-ins the organization's apps report, with shortened addresses, and the exceptions people ask for when a check fails. Written by the extension; members see their own. |
| `deletion-requests` | Account deletions, each waiting the organization's retention days, closed once the person is gone from every place. |
| `it-assets`, `it-licences`, `it-apps`, `it-holdings` | Devices, paid software with seats, tools outside DashApp, and who has or had which of them. |
| `it-access`, `it-purchases`, `it-changes` | What people ask for: access, things to buy, changes to systems; moved only by their steps. |
| `it-vulnerabilities`, `it-cloud`, `it-network` | Known weaknesses, rented servers and their cost, networks. |
| `backups` | Database backups: when each ran, its size and where it is kept. |

**The server itself is for dashapp's platform admins only.** Runtime health, package updates, environments, staging
hosts, port mapping, certificates, rate limits (with systems and blocked clients), backups, server keys, the server and
its database describe the one server every organization shares, so an organization's owners and admins do not see those sections and get 403 from
their routes and records. Of the settings they see and change only their own (deletions, sign-ins, release notes and the status page). Portal health, portal modes and the errors inside
the portals themselves are for platform admins too.

## IT register

`server/src/it.rs` (who has what, requests) and `it_desk.rs` (the desk, one person, emails). The ordinary forms cannot name
the holder of a device, change the seats used or decide a request; `before_write` keeps those values, and these steps do it:

- `it/give` and `it/holdings/{id}/end` hand a device (one holder), a seat (no more than bought) or access over and take it back.
  Each time is a record in `it-holdings` and stays there.
- A request goes `requested`, then `approved` or `rejected` (owners and admins, never their own while somebody else could decide),
  then `done` for access, `ordered` and `received` for a purchase, `done`, `failed` or `rolled-back` for a change. A standard
  change is approved at once. A finished access request gives, changes or ends the access. What was decided is not edited or deleted.
- Access with a last day ends by itself after it. DashApp cannot take it away in the other application: its owner gets an email.
- Who starts and leaves comes from HR (`hr.employees.*`, kept in `tech_it_people`): new people miss the applications marked
  "Every new person gets it", and leavers show what they still have. People HR saved before this portal listened appear once
  HR saves them again. Suspending the account itself is done in Admin.
- Once a day (`tech.it`) one email per person says what ends soon (warranties, licences with their unused seats, cloud resources, domains,
  certificates, access, weaknesses to fix): when it comes within the days of Settings, a week before and on the day.

## Status page and monitors

- The schedule `tech.monitors` runs every minute and asks each monitor that is due (every 1 to 60 minutes, at most 50
  monitors per organization). Only public internet addresses are asked: an address that leads to a private network is
  refused, also after a redirect or a changed DNS answer. Two failed checks in a row are an outage: it opens an
  incident (`autoIncident`) unless planned work covers the service, and the first good check resolves that incident.
- Results stay in `tech_monitor_state`, `tech_monitor_days` (uptime per day) and `tech_monitor_checks`, so a check
  writes no record version. Going down and coming back publish `tech.monitor-changes.created`.
- The same schedule starts and completes `maintenance` at its times.
- An incident keeps why it happened (`category`, `systems`, `rootCause`). What is left to do because of it is a list of its own,
  `incident-actions`, each with an owner and a day; the ones past their day are marked. No reminder is sent for them.
- The page itself is an engine link (`/s/<token>`, kind `status`), without sign-in. Owners and admins publish it, give
  it a new address or take it offline. It shows public monitors, incidents and planned work only, and no internal
  addresses, names of people or error texts. Visitors may report a problem when Settings allows it, with up to three
  pictures (the browser makes them at most 240 KB each).
- Visitors may ask for emails about incidents (`acceptSubscribers` in Settings). The address gets a link and counts only
  once it is confirmed there (`tech_subscribers`; an address that does not confirm is forgotten after 7 days). The
  schedule `tech.status-emails` sends one email when a public incident starts, has a new update or is over, and
  `tech_told` remembers what was said, so nothing is said twice. Every email has a link (kind `status-mail`) that stops them.
  Planned work is told the same way: when it is planned, when it starts and when it is over.
- Who reports a problem gets a number (`PR-XXXX-XXXX-XXXX`) and looks up there how far it is. When they left an address,
  an email says so once it is closed, with the words of the resolution.

## Emails

Tech sends no email itself. It publishes `tech.mails.created` (secret: it may hold a code or a private link) and
Communications sends it; `communications.messages.*` says what became of it. `tech_mails` keeps to whom and which
subject for 90 days, never the text. While an organization has
email paused in Communications, a code is skipped and other emails wait. The emails that a deletion request is in, done or refused come from Communications,
which hears `tech.deletion-requests.*`.

## Problem reports

`status-reports` holds what visitors and colleagues say is broken. Closing a report (resolved or dismissed) needs the
words that help the next person (`resolution`), also when it is saved with the plain form, and keeps the moment
(`closedAt`). From a report one incident and one issue are made and linked. Every step is a line of its history.

## Sign-ins and exceptions

An app reports each sign-in with a `sign-ins` key. When a check failed, the person may ask for an exception; an owner
or admin who is not that person decides it once, and it counts for the hours set in Settings. The app asks
`/sign-ins/check` before it lets somebody in. Records keep a shortened IP address; the whole one and the point on the map
are in `tech_sign_in_details`, for owners and admins only, and whoever opens the log or one sign-in is written down
(`tech_trail`). `tech.sign-ins` runs daily and deletes sign-ins and looks older than the organization keeps them.
DashApp's own sign-in does not report here.

## Account deletions

The organization lists the places it keeps customers in (Settings). Each is ticked when the person is gone from it
(`tech_deletion_ticks`); only then can the request be closed as deleted. At that moment Tech erases what it knows itself:
the person's sign-ins, their name on reports and issues, their place in flag targeting and their table token. Other
portals are places to tick: they hear `tech.deletion-requests.updated`, but Tech does not delete there. `tech.deletions`
runs hourly, writes into the history that a day has come, and closes a due request by itself when Settings says so and
every place is ticked and no portal is known to keep a record of the person.

**The public page** (`/s/<token>`, kind `account-deletion`; Account deletions puts it online) lets people ask
themselves, or take their request back. They name their address and type the code that was sent there: 6 digits, kept only
as a hash (`tech_codes`), 15 minutes, 5 tries, 3 codes an hour for an address and 300 a day for an organization. The page
answers the same for every address until the code is right, so it never says whether an address is known.

**From the customer apps.** A customer asks in the app and proves the phone they signed in with (Customers portal,
`leaving.rs`). Tech hears `customers.account-deletions.created` and makes the same kind of request (`server/src/leaving.rs`),
with the phone in the place of the email; its `source` names the customer's wish, so the app learns the day from
`tech.deletion-requests.*`. `customers.account-deletions.updated` with `kept` cancels it. Because the customer was shown a
day until which they can change their mind, such a request cannot be completed before it, and its day can only move later.

**What other portals keep.** Tech hears `*.*.created`, `updated`, `deleted` and `restored` and remembers which records
name an address, or a phone in a field such as `phone` or `customerPhone`, with both hashed (`tech_holdings`). A request shows those lists with links. It knows only what was
said since it began to listen, and it only points: no portal lets another one erase its records. The request also says
what stays: backups, the audit history in Logs, messages that were sent, and records older than that.

## Apps in stores

Mobile apps keeps the apps (`tech_apps`), their builds (`tech_app_builds`), their releases (`tech_app_releases`) and the
devices that checked in (`tech_installs`, forgotten when they do not come back). Before a release the server checks the
build, its name, number, signing date, file and notes, that it was built for production, that the version is newer, went to
testers, has no open error of its own, and that no other release of the app runs; one thing that stops it refuses the
release, a warning has to be accepted. Tech sends no push message: somebody sends the build and writes down where the release
stands. An app that checks in hears whether it can or must update.

### In the stores (`appstores.rs`, `storework.rs`, `store_mcp.rs`)

Tech never holds a store key. It asks Integrations through the ask pattern (`tech.connection-requests.created`, kinds `appstore.*` and
`googleplay.*`), which calls App Store Connect or the Google Play Developer API with the organization's own connection.

- **Store status** (custom section `store-status`, `GET stores/status?refresh=`): one row per app and store with the newest build,
  what the store says, the live version, the last release sent and what stops the next one. What a store said is kept 15 minutes
  (`tech_store_reads`); `refresh=true` asks again.
- **Checklist** (`GET apps/{id}/store`): each item is `pass`, `warn`, `stop` or `unknown` with what the store says and the exact fix:
  the connection, the app in the store, then for iOS the editable version, its build, listing, screenshots, privacy policy, age rating,
  App Review contact and demo account; for Android the default listing, icon, feature graphic, phone screenshots, contact email and a
  production release; the countries against the ones chosen here; and a custom app guide (Apple Business Manager) for custom apps.
- **Store settings** (`PUT apps/{id}/store`, owners and admins): countries (`all` or the territories named, App Store codes of three
  letters, Google Play of two), distribution (`public` or `custom`, iOS only), the repository, folder and branch of the listing files,
  and the App Review contact (all of it or none).
- **Countries** (`POST apps/{id}/store/availability`): pushed to the App Store territory by territory. Google Play lets no tool change
  them: the answer is 409 with the Play Console path.
- **Store listing** (`PUT/DELETE apps/{id}/store/listings/{locale}`, `POST apps/{id}/store/listings/push`, `tech_store_listings`):
  title, subtitle, short and full description, keywords, promotional text, what is new and screenshots per language (at most 12), with
  each store's lengths; icon and feature graphic for Google Play. A push writes every language in one go (Google Play in one edit) and
  replaces only the pictures that changed.
- **Listing files** (`POST apps/{id}/store/assets-sync`): Integrations reads the repository through the organization's GitHub
  connection (fastlane's `metadata/<locale>/` and `screenshots/<locale>/`, or `metadata/android/<locale>/` for Google Play) and
  writes them to the store.
- **App Review** (`POST/GET apps/{id}/store/review`, iOS, `tech_store_reviews`): a built production build is sent with its version;
  Integrations makes or finds the version, attaches the build once Apple has processed it (else the answer is `waiting`), writes the
  review contact and submits. Every step is kept as a log: `submitted`, `waiting` or `failed`.

MCP: `store_status`, `store_checklist`, `save_store_settings`, `push_store_countries` (confirmed), `save_store_listing`,
`push_store_listing`, `sync_store_files` and `send_to_app_review` (confirmed).

## Release notes

The notes of a release are written by hand, by the AI (prompts `tech.release-notes` and `tech.release-notes.system`) or,
when no AI answers, from how the commits begin (`feat:`, `fix:` …). Owners and admins send them to the people they choose;
with `auto` in Settings a production release reported with a key sends them once by itself.

## Portal modes

Platform admins close a portal (`maintenance` or `coming-soon`) with a message and hours (`tech_portal_modes`). Tech publishes
`tech.portal-modes.snapshot` (`{closed: [{portal, mode, message, endsAt}], at}`) on every change, when a time comes and
when a portal that starts asks for snapshots. The engine of each portal goes
by it ("Portals that are closed" in `core/platform/README.md`): everybody but platform admins gets the message.

## Errors and releases

`logs.error-reports.created` (one event per kind of error and batch, with a `fingerprint` and `count`) feeds
`error-groups`. A resolved error that comes again opens by itself and counts as a regression; an ignored one stays
ignored. "Create an issue" writes an issue here. "Create a bug" publishes `tech.bug-requests.created` with `title`,
`description`, `severity`, `reportedBy`, `app`, `page`, `component`, `environment`, `release`, `fingerprint` and
`error` (the group's id): the Tests portal can make its bug from it. dashapp's own `runtime-errors` stay apart. What goes wrong inside the portals
themselves is counted per day for the platform team (`tech_own_errors`, 30 days) and shown under Runtime health.

"Copy a fix prompt" gives a ready text about one error, or about the 20 most frequent open ones, to paste into a coding assistant
(`GET errors/fix-prompt?id=`). It holds what the error list holds and is sent nowhere.

A release also keeps how it was put online: when it started and finished, its smoke test, the parts it holds and a link to the run.
Whatever deploys an app tells this with a server key of the scope `releases`.

### Scheduled jobs (`jobs.rs`)

Under Runtime health the platform team also sees how the scheduled jobs of dashapp's own portals are doing
(`GET runtime/jobs?days=`, 1 to 30, platform admins only; MCP `tech_scheduled_jobs`, owners, admins and the operator, and
the person must be a platform admin). Two sources are read:

- Tech's own jobs have a row each in the engine's `_schedules` (runs, start and end of the last run, last error, next due
  time, lease). The job `tech.job-health` (every minute) remembers from those rows when a job last worked and how many
  runs failed in a row (`tech_jobs`). A job shows as running (it holds a lease), stalled (the lease ran out and the run never
  ended), overdue (due more than 5 minutes ago, no lease), failing (the last run failed), waiting (never ran) or working.
  The last run's length is its end minus its start; the last error is cleared of emails, quoted values and tokens.
- Every portal reports a failed run as the error `ScheduleError` with the job's name as the component
  (`<portal>.server-errors.created`). `own_errors.rs` now keeps that component, and the failures per job, the last failure
  and its message come from there.

A portal does not report a run that worked, so for the jobs of other portals only failures are known: no run count,
last good run, run length or streak (those show as a dash).

"Run now" makes a job due at once (`POST runtime/jobs {id}`, platform admins only, written into the history). A job of another
portal is told by `tech.job-runs.created`, which the engine of every portal hears for its own schedules (`schedule.rs`).

## Domains from the internet

Once a day (`tech.domains`), and on "Check now", each domain is asked for its website and certificate, and the public
registry service `rdap.org` for the end of its registration. Only the domain name is sent there.
The answer also says whether the domain is locked against a transfer, whether its owner's details are hidden, who the
registrar is and its name servers (`registry.rs`). "Renew by" is the registry's own last day; a registrar may ask earlier.

With the same schedule every DNS record is looked up at `dns.google` (DNS over HTTPS; only the host name is sent).
`tech_dns_checks` keeps the answer next to the record: as written, different, not there, behind a proxy or no answer.
The usual names of a domain can be looked up to write down the records nobody did. Nothing is changed at the provider.

## Slack messages about builds and releases

Settings, tab "Build messages" (owners and admins): the Slack channel is **picked from the organization's workspace**, which Integrations reads
(`slack.channels`); Tech holds no Slack key. Switches choose what is told: a build ready or failed, a release sent, rolling out,
live or stopped in a store, a version deployed or rolled back. A second channel can take only the problems. Each message goes out
as `tech.slack-messages.created` (Integrations sends it, retries, and writes its delivery row); what became of it is heard as
`integrations.deliveries.*` and listed under "Messages sent" (`tech_build_posts`, 90 days). A test message can be sent at any time.
Routes: `GET builds`, `GET builds/channels`, `POST builds/test`; MCP: `slack_channels`, `build_notifications`,
`set_build_notifications`, `test_build_notification`.

## Work through a connection

`connect.rs` asks Integrations for work done with the organization's own connection: it publishes
`tech.connection-requests.created` and hears `integrations.connection-answers.created` (`source` is
`tech.connection-requests:<id>`; kept a day in `tech_connection_requests`). The engine tells the asker what was answered even when
the answer is marked secret.

## Transcription (`speech.rs`, `web/src/speech`)

Recordings are written down by the speech service in Integrations: Tech holds no key. A recording (a sound or video
file up to 25 MB) is kept as an engine blob and shared for an hour at `/api/public/speech/media/{token}`; Tech asks
`stt.transcribe` through the connection line and keeps every line with its start, end and speaker in `_speech_jobs`.
A job is `queued`, `transcribing`, `completed`, `failed` or `cancelled`; one still being written after 15 minutes
shows as failed ("It took too long"). An answer for a job stopped meanwhile is dropped.

- **Transcription** page: send a recording with the language spoken (or "Find it out"), the list with counts by status
  (it looks again every 3 seconds while some are being written), and one recording: listen to it, stop it, try it
  again, delete it, correct its lines (from, to, speaker, words; checked here and by the server, errors under the field)
  and export it as text, text with times, SubRip, WebVTT or JSON.
- **Live transcription** page: the microphone is recorded in 10-second pieces, each a whole file sent with the same
  `session` and its `part`; the page puts the finished pieces' text together in order. A recording stops by itself
  after 5 minutes.

Routes (members): `GET|POST speech/jobs` (`?status=`, `?session=`; the body of a POST is the file itself, with
`?name=&language=&session=&part=`), `GET|DELETE speech/jobs/{id}`, `POST speech/jobs/{id}/retry`,
`POST speech/jobs/{id}/cancel`, `PUT speech/jobs/{id}/lines`, `GET speech/jobs/{id}/media`,
`GET speech/jobs/{id}/export/{txt|timestamped|srt|vtt|json}`. `GET|POST|PUT speech/jobs/{id}/review` (`speech_review.rs`): the pace, pauses, filler words and interruptions counted from the
lines; a review by AI (summary, promises, objections, next steps, a score for each criterion with a quote that is really in
the transcript); another score by an owner or admin, with the reason. MCP: `get_conversation_review`,
`review_conversation`, `list_transcriptions`, `get_transcription`,
`export_transcription`, `retry_transcription`, `cancel_transcription`, `edit_transcription`,
`delete_transcription` (retry, edit and delete are confirmed first).

## DNS records at the provider

The page "DNS records" can add, change and delete records **at the provider** (Cloudflare, GoDaddy, DigitalOcean) through the DNS
connection of Integrations (`dnsmanage.rs`; `dns.domains`, `dns.records`, `dns.save`, `dns.delete`). A change is previewed (a dry run at
the provider), then needs a confirmation and a reason of 3 to 500 characters; it is written to `tech_dns_changes` (who, when, why, before,
after, how it went), to the domain's trail and as `tech.dns-changes.created`, and the organization's `dns-records` list follows. A domain
can only be changed when it is on the organization's own list, the organization's connection reaches it and no other organization listed
it first. "Move to another provider" reads the records at one connection, shows what would be copied to another (the Cloudflare one, say),
copies them after a confirmation and tells the person to change the name servers at the registrar; name servers are shown when the
provider tells them. Routes: `GET dns/manage`, `GET dns/manage/{id}/records`, `POST dns/manage/{id}/preview`, `POST dns/manage/{id}/apply`,
`GET dns/manage/{id}/history`, `POST dns/move/{id}/plan`, `POST dns/move/{id}/apply` (owners and admins); MCP: `dns_connection_domains`,
`dns_provider_records`, `preview_dns_change`, `save_dns_record`, `delete_dns_record` (confirmed), `plan_dns_move`, `move_dns_records` (confirmed).
The daily look-up of every record stays as it was.

## Rate limits at work

A server asks `POST /api/tech/v1/limits/check` before it answers a request, and answers 429 itself when it hears
`allowed: false`. Only dashapp's platform team makes `limits` keys.

```json
{ "channel": "rest", "surface": "website", "app": "shop", "method": "POST", "path": "/login", "ip": "203.0.113.7", "userId": "…", "deviceId": "…", "roles": [] }
```

The answer is `{allowed, outcome, rule, message, retryAfter, headers}`: pass `headers` (`RateLimit-*`, `Retry-After`) and
`message` on. Outcomes are `passed`, `over` (a rule that only watches), `limited`, `blocked`, `allow-listed`,
`block-listed` and `off`. Counters live in the memory of this process, as the engine's own limiter does; a caller over a
limit becomes a record of `blocked-clients` until its cool-off or window ends, so a restart forgets nobody, and a block
written by hand counts too. Rules, settings and blocks are read again after 5 seconds, or at once when they change here.
A server that gets no answer should let the request through.

`tech.limits` runs every minute: it adds the counts to `tech_limit_hours` (kept 7 days), closes blocks whose time is up
and deletes old ones after `logDays`. A rule with "Notify the team" publishes `tech.rate-limit-alerts.created` once an
hour when it refused `alertAfter` requests; an alert rule in Logs sends that on.

DashApp's own portals ask nobody: with "These rules count for DashApp's own portals too" on (settings, rate limits), the
rules, settings and blocks go to every portal with `tech.traffic-rules.snapshot`, after each change and when a portal
starts, and each portal counts in its own memory ("Rate limits" in `core/platform/README.md`). What they refuse comes back
as `<portal>.blocked-requests.created` (a record of `blocked-clients` here, a blocked request in Logs) and
`<portal>.traffic.snapshot` (the counts of a minute).

## Lists that fill themselves

`tech.upkeep` runs daily. It opens every host with a certificate record (wildcards are kept by hand) and writes down the
issuer and dates it shows, and asks `registry.npmjs.org` and `crates.io` for the newest version of every package (only the
package names are sent; 300 a run, the ones asked longest ago first). A project's packages come from its
`package.json` or `Cargo.toml`. Key names come from an example `.env` (the browser sends the names alone) or from this
server's keys file.

## The server and its database

`tech.server` runs every five minutes and keeps processor, memory and load (from `/proc`, which in a container is the
machine's own) and disk (as MongoDB measures the disk it writes to) in `tech_server_samples` for 31 days. The advice on
the page comes from plain rules over these readings. The database page shows the databases this portal's sign-in may
see, with sizes and counts only.

Analytics draws the platform team's dashboards from readings this portal tells with `tech.readings.snapshot`
(`{what, rows: [{at, v: {numbers}, parts: [{name, v}]}]}`, organization `platform`): `server` every five minutes; `portals`
every 15 minutes (`tech.portal-answers` asks each portal's `/health` at its public address and tells the milliseconds and
whether it was well); `database` (size, records, ping) every hour with `tech.readings`, which also tells `env-keys`: how many
keys of the list are set and missing per service and environment, under the organization whose list it is, never a name or
a value. When Analytics starts (`platform.snapshot.requested`) it hears the kept month of the server and how things are now.

## API keys

`dtk_…` keys, made by owners and admins, stored hashed and shown once. A key opens one thing:

| Route | Use | Does |
| --- | --- | --- |
| `POST /api/tech/v1/flags` | `flags` | `{email?, environment?}` → `{flags: {key: true or false}}`. |
| `POST /api/tech/v1/releases` | `releases` | `{release, environment?, status?, name?, notes?, commits?, releaseDate?}`: makes or updates that release; `commits` (a list) make the notes when there are none. |
| `POST /api/tech/v1/builds` | `releases` | `{platform, app, version, number, environment?, status?, identifier?, commit?, url?, signingExpires?, notes?}`: adds a build of an app in a store. |
| `POST /api/tech/v1/apps/check-in` | `installs` | `{platform, app, version, device, os?}` → `{latest, minimum, update, storeUrl, notice}`; `update` is `none`, `available` or `required`. |
| `POST /api/tech/v1/sign-ins` | `sign-ins` | `{email, outcome, method?, name?, app?, ip?, location?, latitude?, longitude?, accuracy?, device?, locationError?, exceptionReason?, attemptedAt?}` → `{id, allowed, exception, validUntil?, note?}`. |
| `POST /api/tech/v1/sign-ins/check` | `sign-ins` | `{email}` → whether an exception lets this person in now. |
| `POST /api/tech/v1/sign-ins/{id}/exception` | `sign-ins` | `{reason}`: the person asks for an exception after a failed sign-in. |
| `POST /api/tech/v1/limits/check` | `limits` | One request in, whether it may pass out ("Rate limits at work"). |

Send it as `Authorization: Bearer dtk_…`. Keep it on a server, not in a page; only an `installs` key may sit inside an app,
because it opens nothing but the check-in.

Without a key: `POST /api/tech/status/{token}/screenshots` takes one picture of a visitor of the status page as the whole
body (10 a minute per visitor) and answers the id the report names in `screenshots`.

## Extension API (`/api/o/{org}/tech/...`)

| Route | Does |
| --- | --- |
| `GET/POST flags`, `PUT/DELETE flags/{id}`, `POST flags/{id}/toggle` | Flags with their effective state; key rules, one-level groups, a group with children cannot be deleted. |
| `GET flags/export`, `POST flags/import`, `POST flags/evaluate` | JSON file matched on keys (`?preview=true` only says what would change); what one person gets and why (exclusions, targeting, stable rollout bucket). A `protected` flag is changed by owners and admins only. |
| `GET status`, `POST/DELETE status/link` | The status page as visitors see it, its address and the open incidents; publishing and taking it offline (owners and admins). |
| `GET status/subscribers`, `DELETE status/subscribers/{id}`, `GET status/mails/{incident}` | Who gets emails about incidents, taking one off, and the emails of one incident (owners and admins). |
| `GET monitors`, `GET monitors/{id}`, `POST monitors/{id}/check` | State, uptime and 90 days per monitor; one with its last checks and incidents; a check now (20 a minute). |
| `GET/POST incidents/{id}/updates`, `PUT/DELETE incidents/{id}/updates/{update}` | The updates of an incident; posting one also moves the incident. |
| `GET errors/summary`, `GET/PUT errors/{id}`, `POST errors/{id}/issue`, `POST errors/{id}/bug` | Errors per day and what is new; one error with its days; assigning, resolving, ignoring; an issue or a bug from it. |
| `GET/POST meetings` | The team's meetings a note taker joined (`?about=incidents:{id}` for those about one record) with the note takers asked for and their answers; asking for one (`title`, `meetUrl`, `consent`, optional `scheduledAt`, `language`, `use`, `about: {module, id}` for an incident, release or issue). Any member; 409 for the same meeting and time twice. |
| `GET meetings/{id}`, `POST meetings/{id}/actions/{index}`, `POST meetings/{id}/actions/{index}/issue` | One meeting with its notes; ticking an action item (`done`; 409 when the notes changed); making an issue of one (once). |
| `GET releases/compare` | Errors three days before and after each release, and which errors began with it. |
| `GET releases/{id}/notes`, `POST releases/{id}/notes/draft`, `POST releases/{id}/notes/send` | The notes of a release and who got them; a draft from commits (10 a minute); sending them (owners and admins). |
| `GET/POST apps`, `GET/PUT/DELETE apps/{id}`, `POST apps/{id}/builds` | Apps in stores with their installs; one with its builds, releases and history; adding a build (any member). |
| `GET stores/status`, `GET/PUT apps/{id}/store`, `POST apps/{id}/store/availability`, `PUT/DELETE apps/{id}/store/listings/{locale}`, `POST apps/{id}/store/listings/push`, `POST apps/{id}/store/assets-sync`, `GET/POST apps/{id}/store/review` | Apps in the stores: status, checklist, settings, countries, listing, listing files and App Review (changes by owners and admins). |
| `POST apps/{id}/check`, `POST apps/{id}/releases`, `PUT apps/{id}/releases/{release}` | The checks of a build; a release (testers: any member; everyone: owners and admins, with the version typed again); where it stands. |
| `GET portal-modes`, `PUT portal-modes/{portal}` | Platform admins: which portals are closed, with message and hours. |
| `POST domains/check` | Looks every domain up now (once a minute). |
| `GET/POST dns/live` | Every DNS record with what the internet answered last; asks again now (4 a minute). |
| `GET dns/found?domain=`, `POST dns/found` | The records of a domain nobody wrote down; writes the chosen ones down. |
| `GET reports/summary`, `GET/PUT reports/{id}`, `POST reports/{id}/incident`, `POST reports/{id}/issue` | Figures of the problem reports; one with its history and like reports; moving it along; an incident or an issue from it. |
| `GET/POST keys`, `DELETE keys/{id}` | API keys (owners and admins make and revoke them). |
| `GET portals` | Platform admins: every portal's `/health` with its database, events and cache. |
| `GET it/desk`, `GET it/person?email=`, `GET it/people` | The IT desk; everything of one person; the people to choose from. |
| `POST it/give`, `POST it/holdings/{id}/end`, `GET it/items/{module}/{id}` | Hands something over, takes it back, and one item with everybody who had it. |
| `POST it/requests/{module}/{id}` | `{to, note, version}`: the next step of a request. |
| `POST it/joiners`, `POST it/leavers` | Owners and admins: `{email}`: approved requests for all a new person misses; ends all seats and access of a leaver. |
| `GET expiry` | What the last look-up found, and days left and level for domains (30/90 days) and certificates (14/30 days); warns when auto-renew is off. |
| `GET dns/staging?domain=`, `POST dns/staging/sync`, `POST dns/staging/sync-all` | Production/staging host pairs; makes one host's, or every host's, staging records equal production's. |
| `POST certificates/check` | Opens the listed hosts now; with `find`, also the hosts of DNS records nobody listed. |
| `GET dns/routes` | Hosts with a proxy target, as host, location, address and port. |
| `POST rate-limits/rules`, `PUT/DELETE rate-limits/rules/{id}`, `POST rate-limits/rules/{id}/switch` | The rule editor's checks; deleting a rule; on or off. |
| `GET rate-limits/stats` | The last 24 hours: requests and refusals per hour, per rule, and the busiest callers. |
| `POST rate-limits/test`, `POST rate-limits/simulate`, `GET rate-limits/systems`, `POST blocked/{id}/lift`, `POST blocked/lift-all` | Which rules count a request; a rule played against request times (fixed window, sliding window, token bucket, cool-off); systems with their requests; lifting a block, or all. |
| `GET settings`, `PUT settings/{rate-limits,authentication,deletions,sign-ins,backups,installers,note-taker,status-page,releases,it}` | Organization settings (owners and admins change them). `backups`, `installers` and `note-taker` are one for the whole server, for platform admins, with a history of what changed. |
| `GET/POST deletions`, `GET deletions/{id}`, `POST deletions/{id}/{complete,reject,cancel}`, `PUT deletions/{id}/schedule`, `POST deletions/{id}/places` | Requests scheduled by the retention days, with days remaining; one with its places, traces and history; closing, moving and ticking (owners and admins; anyone records and cancels). |
| `GET/POST/DELETE deletions/page` | The address of the page where customers ask themselves; owners and admins put it online and take it offline. |
| `GET sign-ins`, `GET sign-ins/{id}`, `GET sign-ins/seen` | Owners and admins: the sign-in log with search and figures, one sign-in with its whole address, and who looked. |
| `GET backups/summary`, `POST backups/prune` | Last and next scheduled run at the organization's UTC offset, whether one is owed; expiring old scheduled backups. |
| `GET runtime?hours=` | Totals, per app, failing routes and operations, hourly or daily trend and releases in the window (1 to 720 hours). `GET runtime/failures?page=` or `?operation=` opens one failing route. `GET runtime/own?days=` (1 to 30): errors inside dashapp's own portals. |
| `GET packages`, `POST packages/refresh`, `POST packages/import`, `POST packages/check` | Grades (major, minor, patch, up to date, internal, unknown) and packages projects declare differently; asking the registries; a project's manifest `{project, text}`. |
| `GET verifications`, `POST verifications/{id}/decide` | Exception requests (members: their own); decided once, never by the person who asked. |
| `GET environments`, `POST environments/names`, `POST environments/server` | Keys by service and environment: set, missing or not used; adding names; comparing with this server's keys file. |
| `GET server?days=`, `GET database?name=` | The machine now and over 1, 7 or 30 days, with advice; health, sizes and collections of the database. |
| `GET server/traffic?days=` | Requests, errors of the server and answer times of all portals together, over time and by portal. Every portal tells its sums every five minutes (`<portal>.pace.snapshot`); what never reached a portal is not in it. |
| `GET server-tools`, `GET/POST server-tools/{path}`, `GET server-tools-file/{id}`, `POST server-tools-piece/{id}?at=` | Platform admins: the [server tools](#server-tools). |
| `GET note-taker` | Platform admins: the [note taker](#note-taker) of every organization. |
| `GET/POST/DELETE table-token`, `GET /api/tech/table/{org}/{module}?token=` | A personal token (stored hashed, shown once) that reads a module's records as its owner. |
| `GET secrets`, `POST secrets/{id}/reveal` | The server's keys (Server keys page): name, service, file, fingerprint; the value only on reveal. Platform admins only. |
| `GET/POST secrets/unlock`, `POST secrets/unlock/code` | Whether a key needs a code first, and until when it is open for you; a code by email; opening, or switching the lock. |

Settings live in `tech_settings` (one document per organization) and tokens in `tech_table_tokens`.

## MCP tools

Besides the engine's record tools: `tech_scheduled_jobs` (platform admins), `status_page`, `publish_status_page` (confirmed), `monitors_now`,
`check_monitor`, `post_incident_update`, `errors_summary`, `error_details`, `triage_error`,
`create_issue_from_error`, `create_bug_from_error`, `releases_compared`, `domains_expiry`,
`check_domains`, `check_flags`, `deletion_requests`, `deletion_request`, `record_deletion_request`,
`cancel_deletion_request`, `reject_deletion_request`, `move_deletion_request`, `tick_deletion_place`,
`complete_deletion_request` (confirmed), `sign_in_log`, `sign_in_details`, `sign_in_exceptions`,
`decide_sign_in_exception` (confirmed), `problem_reports_summary`, `problem_report`, `move_problem_report`,
`create_incident_from_report`, `create_issue_from_report`, `dns_seen`, `check_dns`, `find_dns_records`,
`write_down_dns_records`, `status_subscribers`, `remove_status_subscriber`, `deletion_page`,
`publish_deletion_page`, `apps_in_stores`, `app_in_stores`, `add_app_build`, `check_app_release`,
`record_app_release`, `move_app_release`, `draft_release_notes`, `email_release_notes` (those that change something are confirmed), `api_keys`, `create_api_key` and `revoke_api_key` (both
confirmed). `list_tech_meetings`, `get_tech_meeting`, `send_tech_note_taker` (confirmed), `tick_tech_meeting_action` and `make_issue_from_meeting_action` are for every member. Each asks for the same rights as its page.

## Meetings (`meetings.rs`, `meetings_api.rs`, `web/src/Meetings.tsx`)

The Note Taker is the AI portal's. This portal asks it to join a Google Meet (`tech.meeting-requests.created`: `title`, `meetUrl`, `scheduledAt`, `language`, `use`, `consent`, `requestedBy`, `link` `{portal, module, id, label}`) and keeps its own copy of what the AI portal says back (`tech_meetings`, `tech_meeting_requests`) from `ai.meetings.created|updated|deleted`, `ai.meeting-notes.created` and `ai.meeting-requests.answered`; it never reads the AI portal's data. Only meetings linked to this portal are kept (an incident, a release, an issue, or itself: module `meetings`). A link opens the whole meeting at `{ai url}/o/{org}/notetaker?meeting={id}`.

Every member of the portal reads every one of them. The Incidents page has a "Post-mortem notes" card, a release has "Meeting notes" in its drawer, and the Meetings page lists all. Any member ticks an action item (a tick stays through a new version of the notes) or makes an issue (a to-do task reported by that member) of one, once.

## Server tools

Backups, Containers, Commands, Data clone, App downloads and Server activity (group Server, platform admins). Tech does none of it itself: the
worker [`server-tools`](../../workers/server-tools/README.md) does, the only program of the platform that may speak to Docker.
`servertools.rs` passes a request on to `SERVER_TOOLS_URL` with `SERVER_TOOLS_TOKEN` and the admin's address, and only from a
list of its own paths. Changing something, and downloading a backup, needs the same email code as Server keys when that lock is on; every change
needs a reason. The worker writes each action into a file before and after it; Tech also says `tech.server-actions.created`, which Logs keeps.

- **Backups**: made by the schedule in Settings (off at first), by hand, or sent as a file from another server; downloaded, deleted,
  and put back database by database after typing what is replaced. A restore first makes a backup of how things are and closes the
  portals of those databases while it works. Backups are kept on the same server, so download one now and then.
- **Containers**: state, use, log (secrets are hidden), start, stop, restart. The databases, RabbitMQ, the website server, Tech and the tools themselves can be restarted, not stopped.
  How much each one used is kept per hour for 31 days (`tech.container-usage`, `GET container-usage?days=&service=`).
- **Commands**: ready-made ones only. Free typing was left out on purpose: whoever can type in a terminal here owns the server.
- **Data clone**: copies production to staging with personal details made unreadable. It works only when the server says which database is staging.
- **App downloads**: the files of every app to download (all phone apps, the Client app, the Time Tracker), a build of one Android app
  or all of them on this server, their older versions, and how many versions keep their files. A download asks for no code and is written down.
  iPhone files need a Mac: the Mobile Apps portal has them made.

The schedule `tech.server-tools` (every 5 minutes) makes the backup that is due, removes old scheduled ones and old installers; a failed
backup is tried again after an hour and shows as a failed job. A server without the worker shows the old hand-written list of backups. MCP: `server_backups`.

## Note taker

The Note Taker is the AI portal's; `notetaker.rs` is how dashapp runs it for every organization (page Note taker, platform admins).

- **Rules** (`tech.notetaker.snapshot`): the switch for everybody, a switch and a name per portal that asks for it, the most any
  organization gets (minutes, waiting meetings, how long recordings and words are kept), how many meetings at once in all, and what counts where an
  organization chose nothing (language, words in the chat, length of a part, when to leave). 0 or empty sets nothing. It is told on every
  change and when a portal starts and asks.
- **Pause**: `tech.note-taker` looks at the machine every minute. When memory or disk pass their limit, or the processor does twice in a row,
  no new meeting is joined and the reason goes along; running ones go on. It ends 5 points under the limit.
- **Health** (`ai.notetaker-health.snapshot`): the recording service, meetings by state, the last 24 hours with failures by reason and
  what the notes cost. Numbers only. Older than three minutes, the page says so.

## Server keys

Every password, key and token `deploy.sh` generated (database and RabbitMQ passwords, MCP tokens, `INTEGRATIONS_KEY`, `PAYMENTS_KEY`,
`HR_SEAL_KEY`, `FINANCE_SEAL_KEY`, `BANK_TRANSIT_KEY`, the sign-in signing key) for dashapp's platform admins. The keys belong to the whole server, so
organization owners and admins get 403. `deploy.sh` rewrites them on every deploy into `platform/tech-secrets.list`
(mode 400, owned by the container's user), mounted read-only at `TECH_SECRETS_FILE`. Values are read from that file
only when revealed and are never stored in the database; each reveal is logged in `_secret_reveals` and shown on the
page. Fingerprints (the first 12 hex characters of the value's SHA-256) let you match a key against a backup.

"A code before every key" (off at first) asks for a code from an email before a reveal and then stays open for that admin
for 15 minutes. Switching it on or off needs a code too, so it cannot be on while the emails do not arrive.

## Payments

The Razorpay account clients pay their invoices with in the Client portal, set by dashapp's platform admins only
(`GET/PUT /api/o/{org}/tech/payments`, module `payment-gateways`). The key secret and webhook secret are sealed with
`PAYMENTS_KEY` (AES-256-GCM) before they are saved, so the record, its events and the audit log hold only ciphertext,
and the page only says whether each is set. `deploy.sh` creates the key in `platform/tech.env` and copies the same line
into `platform/client.env`; the Client portal opens the secrets from the `tech.payment-gateways.*` events. In Razorpay,
add the webhook `https://client.dashapp.cloud/api/client/razorpay/webhook` with the event `payment_link.paid`.

## Tests

- `server/src/*.rs`: unit tests for every calculation; `server/src/*tests.rs`: the API end to end (needs `TEST_MONGODB_URI`).
- `web/src/*.test.tsx`: the custom pages (`npx vitest run --root portals/tech/web` from `core/platform`).
