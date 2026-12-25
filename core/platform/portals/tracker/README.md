# Time Tracker portal

`tracker.dashapp.cloud`: work time from a desktop or phone app, per organization. The app counts activity and takes screenshots,
people claim time away from the computer, managers see hours against what is expected, and owners turn hours into money.
The desktop app is a separate program; the phone app for Android and iOS is [app/](app/README.md) (Kotlin Multiplatform). Both
speak the same device API, and everything they may do is in [DEVICE_API.md](DEVICE_API.md).

The server is Rust on `portal-engine`: the portal's API, the API for the app, jobs, PDF, Excel and MCP. There is no other server.

## Privacy

These rules are in the server, not only on the pages.

- Nothing is recorded before the person accepted the consent text in force. A new text (the organization's words or the
  facts made from its settings) asks everybody again, and recording stops until they answer.
- Keys and clicks are numbers per piece of time. A call with anything that looks like typed content is refused.
- A person sees everything that is kept about them. Managers see the people they manage, owners and admins everybody.
- Every look at somebody's screenshots or places is written down, and the person sees who looked and when.
- Screenshots are in a bucket of their own (`_shot_images`), not in the engine's file storage, because that one tells the
  other portals about each file. They are never in events, MCP, reports or other portals.
- Camera pictures, window titles, places and the length of breaks are off until an organization turns them on.
- After the days an organization chose, a sweep deletes screenshots, counts, apps and places. The hours of a day stay.

## Every organization configures its own

The page Settings has all of it: pieces and screenshots, consent text, idle time and automatic start, working days and
target, recording on days off, attendance (by the first session, or marked by the person before the app records, with the
organization's own marks), a policy of Legal and a typed full name with the consent, how long breaks take, the project of time without one, own pictures in the app, off-computer time, places, emails, currency, how long things are kept, and the login page of the app.
Rates and budgets are on Billing, projects, tasks and reasons on their own pages. A new organization starts with one
screenshot in ten minutes, no camera, no places and no window titles; the Overview leads its owner through the first
steps (settings, consent text, people, app) until they are done or hidden.

The app signs in through the browser: the organization's own login page (`Sign-in of the app` in the settings) opens,
then `/connect` asks the person to check the computer and the code. The app gets a token for one person, one
organization and one computer; only its hash is kept, and it is checked again on every call.

## Breaks, meetings, time away

People say what they are doing (`working`, `lunch`, `break`, `meeting`, `away`) in the app, on My time or by MCP. Managers see
it on Live. How long it took is kept only after the organization turned it on in Settings, which adds a fact to the consent
text, and only for who accepted that text (`server/src/breaks.rs`). My time, Reports, the PDF and the CSV and Excel files show
it on its own; it is never work. A state that nobody ended on its own day is dropped. It is deleted with the other details.

## Consent text

An organization writes its own words with an editor (lists, links, bold). The portal shows them formatted; the apps get the same
words as plain text. Changing only the formatting does not ask anybody again.

## A policy of Legal as the consent text

Settings offers the published policies Legal told of (`server/src/policies.rs`). The chosen one is read after the
organization's own words: formatted in the portal, as plain text in the app. It is always signed with the full name. Another
wording is another text and asks everybody again; a policy that is taken back leaves the organization's own words. Each yes is
kept here with the hash of the wording and told to Legal.

## Tasks and the default project

A task can name whose it is: that person gets it first, in the app and in claims, and the others can still choose it. The app
hears only which ones are its person's own. The default project of the Settings gets the time nobody chose an open project for,
if the person may work on it.

## Pages

| Section | Who | What |
| --- | --- | --- |
| Overview | everybody | My day; for managers the team now and this month; for owners the first steps |
| My time | people with access | Months, days, screenshots, places, earnings, consent, who looked, computers |
| Off-computer time | people with access | Claims and their answers |
| Messages | everybody | Conversations with managers; notices to the team |
| Get the app | everybody | Files per system (Windows, macOS, Linux, Android, iPhone), install guide and what each system lets the app record, what is missing before the first session |
| Live, Activity, Approvals, Reports, Attendance | managers | Their people only; owners and admins everybody |
| Billing, Invoice drafts | owners and admins | Rates, budgets, what to bill, drafts for Finance |
| Board | everybody | The tasks of a project they may choose, in columns the owners name; each task has a key and an address (`/board/WEB-14`) with comments, files, sharing and its change log |
| Sprints | everybody | Sprints (one active per project) and how far milestones are; owners and admins start and complete them |
| Project health | owners and admins | Running projects, the one in most trouble first, with the reasons (`server/src/health.rs`) |
| Projects, Tasks, Milestones, Comments, Holidays, Leave | by role | Lists of the organization; holidays and leave also come from HR. A holiday of some countries, regions or cities is free only for the people HR says work there |
| People, Devices, Settings, Emails sent, Lists | managers read, owners and admins change | Access, computers, rules |
| App releases | platform team | Versions of the desktop and phone apps for every organization |

The installers need nobody to add them: the build leaves them in `/builds` (`TRACKER_BUILDS_DIR`; on the server a read-only mount of
`/srv/dashapp-builds/tracker`), one folder per version, and `server/src/builds.rs` reads them. A release written under *App releases* for the
same version takes the folder's place. See [the app's README](../../../tracker-app/README.md), "From a build to the download page".

Two pages stand outside the portal (`web/src/main.tsx`): `/connect` for the sign-in of the app, and `/downloads` with the
app's files, without signing in.

## Events

| Event | When | Holds |
| --- | --- | --- |
| `tracker.attendance.created`, `.updated` | first session of a day or the person's own mark, if the organization wants it | employee, day, time, mark (no note, no place) |
| `tracker.daily-totals.*` | a day changed | employee, day, hours, target, status; no details |
| `tracker.pay-rates.updated` | what an hour earns somebody changed, and all of them when the Employee portal starts | employee, rate, currency, for Employee, which shows it to that person only |
| `tracker.notices.created` | an email is due (access, claim, report, task) | recipient and text, for Communications |
| `tracker.invoice-requests.created` | an owner asks for a draft invoice | client, project, days, hours, amount, currency, for Finance |
| `tracker.policy-acceptances.created` | somebody accepted the policy in the consent text | employee, policy, revision, contentHash, signedName, acceptedAt, for Legal |

It listens to `hr.holidays.*`, `hr.leave.*`, `communications.messages.updated`, and to:

- `tests.ticket-requests.created`: a ticket of the type Bug on the board of the open project with the name of the bug's project
  (made when there is none), one per bug. The bug's assignee gets it when the project is for them.
- `finance.invoices.*` whose `source` is `tracker.invoice-requests:<id>`: Invoice drafts shows the state, the number and a link
  (`/o/<org>/invoices?invoice=<id>` in Finance). What is older than the last word is skipped. A cancelled or deleted invoice
  lets the same days be asked for again (`server/src/invoices.rs`).
- `legal.policies.*`: the published ones are copied.
- `hr.work-arrangements.updated`: HR decides each person's hours a day and own work days. The newest word is kept for everybody (`_arrangements`) and put on the person's access, so their expected hours follow it; whoever is given access later starts from it unless the manager chooses hours or days while giving it. A change a manager makes later stays until HR says something new about that person (`server/src/arrangements.rs`).

- `hr.people-details.updated`: the country, region and city of a person, so that a holiday counts only where it is kept (`server/src/workplaces.rs`).
- its own `tracker.tasks.*` and `tracker.comments.created`: who a task is assigned to, who asked for it and who wrote before get an email, sent as a `tracker.notices.created` of the kind `task`; once a day also for tasks that are due (`server/src/tickets.rs`).

## AI apps (MCP)

People read their own hours and projects, set their status and make or withdraw claims; managers read and decide for the people they
manage. `list_tracked_devices` lists the computers and phones (filter `platform`: `win32`, `darwin`, `linux`, `android`, `ios`)
of the people a manager manages. No tool gives screenshots, or the window titles or places of somebody else.

## Development

```sh
cargo run -p portal-tracker                    # API on 9126
npm run dev -w portals/tracker/web             # pages on 10126
cargo test -p portal-tracker                   # needs the test MongoDB
node scripts/coverage.mjs tracker              # web tests, 100%
```

The phone app: `cd app && ./gradlew :composeApp:jvmTest :composeApp:koverVerifyJvm :composeApp:assembleDebug` (see
[app/README.md](app/README.md)).
