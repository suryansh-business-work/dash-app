# Time Tracker: device API (version 1)

The complete contract between the desktop app or the phone app ("the app") and the Time Tracker portal ("the server").
The phone app (`app/`, Android and iOS) speaks the same contract; [section 20](#20-phones) says what differs.
REST with JSON under `https://tracker.dashapp.cloud/api/device/…`. In development: `http://localhost:9126`.

Contents: [Rules](#1-rules-for-every-call) · [Look](#2-the-look-of-an-organization-before-sign-in) ·
[Sign-in](#3-sign-in) · [Heartbeat](#4-heartbeat) · [Consent](#5-consent) · [Sync](#6-sync-sessions-and-intervals) ·
[Screenshots](#7-screenshots) · [Projects](#8-projects-and-tasks) · [My time](#9-my-time) ·
[Off-computer time](#10-off-computer-time) · [Presence](#11-presence) · [Locations](#12-locations) ·
[Messages](#13-messages-and-notices) · [Updates](#14-updates) · [Sign out](#15-sign-out) ·
[Errors](#16-errors) · [Limits](#17-limits) · [Versions](#18-versions) · [What the app must do](#19-what-the-app-must-do)

## 1. Rules for every call

- Only `GET` and `POST`. Bodies and answers are JSON (`content-type: application/json`), UTF-8, at most **256 KB**. The one
  exception is the bytes of a screenshot piece (section 7).
- Call from the app's main process, never from a renderer or web page: the `authorization` header is not open to
  browsers on purpose.
- Every call, signed in or not, sends:

  | Header | Value |
  | --- | --- |
  | `x-device-api` | `1`, the version of this contract |
  | `x-tracker-version` | the app's own version, `1.4.0` |
  | `x-tracker-platform` | `win32`, `darwin`, `linux`, `android` or `ios` |

- Signed-in calls also send `authorization: Bearer <device token>`. A device token starts with `dtk_`.
- **Times** are whole numbers: milliseconds since 1970-01-01 UTC. **Days** are `YYYY-MM-DD` in the person's time zone, as the
  server says it (`person.timeZone`). **Durations** are whole milliseconds and end in `Ms`, unless the name says
  otherwise (`Seconds`, `Minutes`).
- **Ids** that the app makes (sessions, intervals, screenshots, locations, messages, claims) are lowercase UUIDs, made once
  and kept with the item. Sending the same id again is always safe: the first one counts, the server answers as if it was
  stored just now. So the app may send everything at least once.
- **Clock.** The app sends its own clock's times, uncorrected, and `clientNow` (its clock at the moment of sending) in every
  body that carries times. If the two clocks differ by more than 30 seconds the server moves all times of that body by the
  difference. `clockOffsetMs` in the answers is server minus app, for showing the right time of day. The app never has to
  correct anything itself.
- Unknown fields in answers must be ignored. Unknown fields in requests are refused with `invalid`.
- `429` may also come from the web server in front, without a JSON body. Any `429`, `5xx` or network error means "try
  again later" (section 16).

## 2. The look of an organization before sign-in

An organization may have its own login page at `https://app.dashapp.cloud/login/<link>`. People know this link; it is not
the organization's id. The app may ask for the link once ("Your organization's link, optional") and show that page's look.
The sign-in site already publishes it; there is nothing to sign in for:

`GET https://app.dashapp.cloud/api/login-pages/<link>`, with the link in lowercase, `^[a-z0-9-]{3,40}$`:

```json
{
  "name": "Acme",
  "heading": "Welcome back",
  "text": "Sign in to continue.",
  "imageUrl": "/api/login-pages/acme/image?v=12",
  "imageDarkUrl": null,
  "imageAlt": "Our office",
  "imageSide": "left",
  "panelTitle": "Track your day",
  "panelText": "",
  "brandColor": "#4a1fb8",
  "logoUrl": "/api/login-pages/acme/logo?v=12.3",
  "support": "help@acme.example",
  "showSignUp": true
}
```

Picture addresses are relative to `https://app.dashapp.cloud`. `imageDarkUrl` is for dark mode, else use `imageUrl`.
`imageSide` is `left` or `right`. `heading`, `text`, `panelTitle`, `panelText` and `imageAlt` may be empty: use the app's own words.
`support` is an email address, an `https://` address or empty. Make sure `brandColor` has enough contrast with the text on it.

`404` means that there is no such link, or that it is switched off; say "We could not find this link. You can still sign in."
and go on without one. At most 300 requests a minute per address; answers may be kept for a minute, pictures for an hour.

Without a link, `GET https://app.dashapp.cloud/api/login-page` gives the standard picture and words
(`imageUrl`, `imageDarkUrl`, `imageAlt`, `imageSide`, `panelTitle`, `panelText`).

## 3. Sign-in

The app never sees a password. It opens the organization's login page in the **system browser**, the person signs in there
and allows this computer, and the app gets a token of its own. This is the device flow of RFC 8628 with PKCE (S256).

```text
app                                   browser                                portal
 | POST /api/device/pair  ------------------------------------------------->  |
 | <- pairId, userCode, verifyUrl                                             |
 | opens verifyUrl ------------------> sign in -> "Allow this computer?" --->  |
 | POST /api/device/token (every few seconds)  ---------------------------->  |
 | <- pending … pending … connected + token                                   |
```

### `POST /api/device/pair` (no token)

```json
{
  "codeChallenge": "<base64url(sha256(codeVerifier)), 43 characters>",
  "codeChallengeMethod": "S256",
  "login": "acme",
  "device": { "…": "the facts of section 3.1" }
}
```

`codeVerifier` is 43 to 128 characters of `A-Z a-z 0-9 - . _ ~`, random, made for this attempt and kept in memory only.
`login` is the link of section 2, or left out. `201`:

```json
{
  "pairId": "p4VQ…",
  "userCode": "BCDF-2345",
  "verifyUrl": "https://app.dashapp.cloud/login/acme?next=%2Fsso%3Freturn%3D…",
  "portalUrl": "https://tracker.dashapp.cloud/connect",
  "expiresAt": 1790000600000,
  "expiresInSeconds": 600,
  "pollSeconds": 3
}
```

The app shows `userCode` in large letters and opens `verifyUrl`. The page in the browser shows the same code and the name of
the computer, and tells the person to allow it only when both match. If the browser does not open, the person goes to
`portalUrl` by hand and types the code. A link that does not exist is not an error: the standard sign-in page opens.

`426 update-required` when this version of the app is older than the oldest one allowed (section 14).

### `POST /api/device/token` (no token)

```json
{ "pairId": "p4VQ…", "codeVerifier": "…" }
```

| Answer | Meaning |
| --- | --- |
| `200 {"status":"pending","pollSeconds":3}` | nobody answered yet: ask again after `pollSeconds` |
| `200 {"status":"connected", …}` | allowed; the token is in this answer and nowhere else |
| `403 denied` | the person said no: go back to the start |
| `410 expired` | ten minutes are over, or the token was already handed out: start again |
| `400 bad-verifier` | the verifier does not fit; after five of these the attempt is gone |

```json
{
  "status": "connected",
  "token": "dtk_…",
  "device": { "id": "9f0c…", "name": "DESK-17" },
  "person": { "email": "ana@acme.example", "name": "Ana Silva", "timeZone": "Europe/Lisbon" },
  "org": { "slug": "acme", "name": "Acme", "login": "acme" },
  "portalUrl": "https://tracker.dashapp.cloud/o/acme"
}
```

`org.login` is the link of the organization's own login page (section 2), set by its administrators; empty when it has none. Keep
it and send it as `login` at the next sign-in, so that the organization's page opens again.

Keep the token in the system's key store (`safeStorage`). The server keeps only its SHA-256. If this answer is lost, start
again: a token is never shown twice. Then ask for the first heartbeat.

The person can only allow a computer for an organization they are an active member of, that uses the Time Tracker, and in
which somebody gave them tracking access. The page in the browser says what is missing; the app keeps polling until `expired`.

### 3.1 Device facts

Sent with `pair`, and again in a heartbeat when one of them changed. All are text of at most 200 characters unless noted; leave
out what is not known.

| Field | Example |
| --- | --- |
| `name` (required) | `DESK-17`, the computer's name |
| `platform` (required) | `win32`, `darwin`, `linux`, `android`, `ios` |
| `appVersion` (required) | `1.4.0` |
| `machineId` | a random UUID the app made at its first start and keeps. Never a hardware serial number |
| `osName`, `osVersion`, `arch` | `Windows 11 Pro`, `10.0.26100`, `x64` |
| `cpuModel`, `cpuCores` (number) | `AMD Ryzen 7`, `8` |
| `memoryMb` (number) | `16384` |
| `locale`, `timeZone` | `pt-PT`, `Europe/Lisbon` (IANA name) |
| `screens` (number), `resolution` | `2`, `2560x1440` |

A second sign-in of the same person in the same organization with the same `machineId` replaces the first: the old token stops
working.

### 3.2 How long a token works

Until the person signs out, somebody removes the device, or nobody used it for **90 days**. On **every** call the server
checks again that the organization is active, the person is still a member, may open this portal and still has tracking
access. The first call after one of these ended is answered with `401` and the reason (section 16).

## 4. Heartbeat

### `POST /api/device/heartbeat`

Every **60 seconds** while the app runs (recording or not), and at once after sign-in, after waking up, and when the network
comes back.

```json
{
  "clientNow": 1790000000000,
  "state": "recording",
  "sessionId": "0d4e…",
  "waiting": { "intervals": 3, "screenshots": 1 },
  "device": { "…": "only when a fact changed" }
}
```

`state`: `recording`, `paused`, `idle` or `stopped`. `sessionId` only with the first three. `waiting` is what the app still
has to send. `200`:

```json
{
  "serverNow": 1790000000120,
  "clockOffsetMs": 120,
  "person": { "email": "ana@acme.example", "name": "Ana Silva", "timeZone": "Europe/Lisbon" },
  "org": { "slug": "acme", "name": "Acme", "login": "acme" },
  "mayRecord": { "ok": true, "code": null, "message": null },
  "consent": { "version": "c_5b1f…", "accepted": true, "acceptedAt": 1789900000000 },
  "settings": {
    "version": 7,
    "intervalMinutes": 10,
    "syncMinutes": 5,
    "screenshots": { "perInterval": 1, "random": true, "blur": false, "maxWidth": 1280, "quality": 80, "sound": true, "inApp": true },
    "windowTitles": true,
    "webcam": { "enabled": false, "corner": "bottom-right" },
    "idle": { "afterSeconds": 300, "pauseMinutes": 15 },
    "schedule": { "enabled": false, "days": ["mon", "tue", "wed", "thu", "fri"], "start": "09:00", "stop": "18:00" },
    "location": { "enabled": false, "everyMinutes": 15, "minMeters": 200 },
    "offComputer": { "enabled": true, "maxDaysBack": 30, "reasons": [{ "value": "meeting", "label": "Meeting" }] },
    "deleteScreenshots": { "allowed": true, "withinMinutes": 60 },
    "askAttendance": false,
    "consentName": false
  },
  "today": {
    "day": "2026-09-21",
    "endsAt": 1790031600000,
    "targetMs": 28800000,
    "activeMs": 7200000,
    "idleMs": 600000,
    "offComputerMs": 0,
    "present": true,
    "dayOff": null
  },
  "presence": { "state": "working", "note": "", "since": 1789990000000 },
  "session": { "id": "0d4e…", "endedAt": null, "endReason": null },
  "projectsVersion": "p_19",
  "notices": [{ "id": "…", "title": "Server maintenance", "text": "Tonight at 20:00.", "from": "Lee Wong", "at": 1789999000000 }],
  "unreadMessages": 1,
  "update": { "available": false, "required": false, "version": "1.4.0" }
}
```

- **`mayRecord`** decides. When `ok` is false the app stops or does not start recording and shows `message`. Codes: `consent`
  (ask, section 5), `update-required` (section 14), `day-off` (a free day, and the organization does not record on those;
  it ends with the day, `today.endsAt`) and `attendance` (the person has to mark their attendance first, section 11a). New codes may come: show `message` for one you do not know.
- `settings`: apply at once, from the next interval on. `screenshots.perInterval: 0` means no screenshots at all.
- `schedule`: times of day in `person.timeZone`. A `stop` that is not after `start` means the next day.
- `today.dayOff`: `null` or `{ "kind": "weekly" | "holiday" | "leave", "name": "New Year" }`. The app may record while `mayRecord.ok`; `targetMs`
  is 0, or half of the usual on half a day of leave.
- `session` is the server's view of `sessionId`, or `null` if it does not know it yet. `endedAt` set means that the server
  ended it: `endReason` is `other-device` (the person started on another computer: stop, and say so), `access`, `consent` or
  `lost` (not heard of for a day).
- `projectsVersion`: ask for the list again (section 8) when it changes.
- `notices` stay in the answer until the app says that they were shown (section 13).

## 5. Consent

Nothing is recorded before the person accepted the current text, and a changed text asks again. The text has two parts: the
organization's own words and **facts** that the server writes from the settings in force. An administrator cannot remove or
reword the facts. Changing a setting that a fact mentions makes a new version.

### `GET /api/device/consent`

```json
{
  "version": "c_5b1f…",
  "title": "Before you track time with Acme",
  "text": "We use tracked time to bill projects.\n\nAsk Lee if something is unclear.",
  "facts": [
    { "key": "counts", "text": "The number of keys and clicks is counted. What you type is never recorded." },
    { "key": "screenshots", "text": "1 screenshot is taken at a random moment every 10 minutes while you track. …" }
  ],
  "accepted": false,
  "acceptedAt": null,
  "nameRequired": false
}
```

`text` is plain text (empty when the organization wrote nothing); blank lines part paragraphs. With a policy of the organization it
holds the whole wording of that too, so `text` and the facts are all the app has to show. `own` and `policy`
(`{ "id", "title", "revision", "content" }` or `null`, `content` may be HTML) are its two parts, for the portal. Show **all** facts, in this
order, as they are, without a way to skip them.

### `POST /api/device/consent`

`{ "version": "c_5b1f…", "answer": "accept", "name": "Ana Silva" }`, with `accept`, `decline` or `withdraw`. `200`:
`{ "accepted": true, "acceptedAt": 1790000000000 }`.

`name` is the person's full name as they typed it, at most 120 characters; it is kept with the consent. It is optional unless
`nameRequired` (the same as `settings.consentName`; always with a policy): then `422 invalid` with `fields.name` without it. Somebody who accepted the text in
force before the organization asked for names is not asked again.

`409 consent-changed`: the text changed while the person read it; get it again and show the new one. `decline` and `withdraw` end
an open session at once. People can also withdraw on their own page in the portal; the next heartbeat says so.

Work recorded while an accepted version was in force stays valid, also when it arrives later. Intervals, screenshots and
locations from any other moment are refused with `consent`.

## 6. Sync: sessions and intervals

A **session** is one stretch of recording on one project and task. An **interval** is a closed piece of a session, with counts.
Choosing another project or task ends the session and starts a new one. A person records on **one device at a time**: a
session that starts ends the one open on another device.

### `POST /api/device/sync`

When recording starts and stops, at the end of an interval if `syncMinutes` have passed, and when the network comes back.
Everything may be collected while offline.

```json
{
  "clientNow": 1790000000000,
  "sessions": [
    { "id": "0d4e…", "startedAt": 1789999000000, "endedAt": null, "endReason": null, "project": "665f…", "task": null, "note": "Homepage" }
  ],
  "intervals": [
    {
      "id": "7a11…",
      "session": "0d4e…",
      "startedAt": 1789999000000,
      "endedAt": 1789999600000,
      "activeMs": 540000,
      "idleMs": 60000,
      "keys": 812,
      "clicks": 164,
      "apps": [{ "name": "Visual Studio Code", "title": "index.ts", "ms": 480000 }, { "name": "Other", "ms": 60000 }]
    }
  ]
}
```

Sessions:

- Send a session when it starts (`endedAt: null`) and again when it ends. An end that is known stays; a later `project`, `task` or
  `note` of the same id is ignored.
- `endReason`: `stopped`, `switched`, `idle`, `schedule`, `quit`, `sleep`, `other`.
- `project` and `task` are ids of section 8, or `null`. If one was closed or removed in the meantime the time is still kept, with no
  project.

Intervals:

- Every `intervalMinutes`, at the end of a session, and at the end of the person's day (`today.endsAt`). At most 60 minutes long. The day of
  its start counts.
- `activeMs + idleMs` is at most the length. Time without a key, click or movement is active until `idle.afterSeconds` have
  passed; then the **whole** quiet stretch, from its beginning, is idle.
- `keys` and `clicks` are **counts**, whole numbers. There is no field for what was typed, and there will not be one. A body with
  a field that looks like typed content (`text`, `typed`, `input`, `keystrokes`, `clipboard`, `password` and the like), or with anything but a
  whole number in `keys` or `clicks`, is refused as a whole with `422 typed-content` and nothing of it is stored.
- `apps`: time in the foreground per app, longest first, at most 40, the rest added up as `Other`. `name` at most 100 characters.
  `title` (at most 300) only while `settings.windowTitles` is true; the server drops it otherwise.

`200`, also when some items were refused:

```json
{
  "clockOffsetMs": 120,
  "sessions": [{ "id": "0d4e…", "status": "stored" }],
  "intervals": [{ "id": "7a11…", "status": "refused", "code": "overlap", "message": "This time was already recorded on another computer." }],
  "today": { "…": "as in the heartbeat" }
}
```

`status`: `stored`, `duplicate` (known already) or `refused`. All three are **final**: take the item out of the queue. Codes
of refused items:

| Code | Why |
| --- | --- |
| `consent` | no accepted consent at that moment |
| `no-session` | the session is not known; send sessions in the same or an earlier call |
| `outside-session` | the interval lies outside its session |
| `overlap` | this time was already recorded, on this or another device (30 seconds of overlap are fine) |
| `bad-time` | the end is not after the start, longer than 60 minutes, or the parts are longer than the whole |
| `future` | more than 2 minutes in the future, after the clock was put right |
| `too-old` | more than 31 days ago |
| `bad-count` | more keys or clicks than a person can make (2,000 keys, 1,000 clicks a minute) |

## 7. Screenshots

`settings.screenshots` says how many per interval, at random or even moments, how wide at most (`maxWidth`, keep the proportions)
and the JPEG or WebP `quality` (1 to 100). With `blur` the app blurs **before** sending, so that text cannot be read, and sets
`blurred: true`. Take one picture per screen that is on. Tell the person every time (a system notification, with a sound when
`sound` is true). Never take one while paused, idle, stopped or locked.

With `webcam.enabled` the app puts a small webcam photo into the given corner of the first screen's picture and sets
`webcam: true`. The corner: `top-left`, `top-right`, `bottom-left`, `bottom-right`. Without it never open the camera.

An image goes in two steps, in pieces that fit the limit of every body.

### `POST /api/device/screenshots`

```json
{
  "clientNow": 1790000000000,
  "id": "c3d0…",
  "session": "0d4e…",
  "takenAt": 1789999300000,
  "screen": 1,
  "width": 1280,
  "height": 720,
  "size": 243112,
  "sha256": "<hex of the whole image>",
  "blurred": false,
  "webcam": false,
  "thumb": "<base64, optional>"
}
```

`thumb`: a small version of the same picture (blurred like it), at most 64 KB and 640 pixels a side, JPEG, PNG or WebP. The server makes none
itself: send one, so that lists load quickly. A wrong one is refused with `bad-image`, and nothing of the screenshot is kept.

`200 { "id": "c3d0…", "partBytes": 204800, "missing": [0, 1], "done": false }`: which pieces are still missing. Ask again after an
interruption: only the missing pieces have to be sent. `done: true` when it is already there.

### `POST /api/device/screenshots/<id>/parts/<n>`

`content-type: application/octet-stream`, the raw bytes: piece `n` (from 0) holds `partBytes` bytes, the last one the rest. Answers like
above. With the last piece the server checks size, `sha256` and that it is a JPEG, PNG or WebP image.

Refused for good (`4xx`, drop it): `off` (screenshots or webcam are switched off, or a picture that
is not blurred while `blur` is on), `consent`, `no-session`, `outside-session`, `future`,
`too-old`, `too-large` (10 MB), `bad-image` (not an image, or not the announced size or hash; pieces are gone, it may be sent again
**once**). Pieces of an image that is not finished after 24 hours are deleted.

### `GET /api/device/screenshots/<id>`, with `?size=thumb` for the small picture

The bytes of one of the person's **own** screenshots, with its `content-type` and `cache-control: no-store`. The list of a day, with the activity of
each, is in `GET /api/device/day` (section 9). `size=thumb` answers with the whole picture when the app sent no `thumb`. At most 300 a
minute. Looking at one's own pictures is not written down.

`403 off`: `settings.screenshots.inApp` is false, so the app shows no pictures (the person still sees them on their page in the portal).
`404 not-found`: deleted, not whole yet, or not theirs. Keep the bytes in memory only.

### `POST /api/device/screenshots/<id>/delete`

Deletes one of the person's own screenshots while `settings.deleteScreenshots` allows it: `200 { "deleted": true }`, also when it is gone
already. `403 not-allowed` when the organization does not allow it or the time is over. The recorded time stays.

## 8. Projects and tasks

### `GET /api/device/projects`

```json
{
  "version": "p_19",
  "projects": [
    { "id": "665f…", "name": "Website", "code": "WEB", "client": "Globex", "color": "#1565c0", "tasks": [{ "id": "6660…", "title": "Homepage", "mine": true }] }
  ],
  "defaultProject": null
}
```

Open projects this person may pick (those without a list of people are for everyone) with their open tasks. Keep the order: the
person's own tasks (`mine`) come first in their project, and projects with one come before the others.

`defaultProject` is the id of the project that gets time sent without one, also when the chosen one was closed meanwhile; `null`: such
time has no project. Send `project: null` all the same when the person chose none.

## 9. My time

### `GET /api/device/days?from=2026-09-01&to=2026-09-30`

At most 62 days. What the person's own page shows:

```json
{
  "days": [
    {
      "day": "2026-09-21", "status": "short", "targetMs": 28800000, "activeMs": 7200000, "offComputerMs": 0, "workedMs": 7200000,
      "idleMs": 600000, "activity": 92, "name": null,
      "breaks": { "lunch": 1800000, "break": 0, "meeting": 0, "away": 0 }
    }
  ],
  "total": { "targetMs": 0, "activeMs": 0, "offComputerMs": 0, "workedMs": 0, "idleMs": 0, "missingMs": 0, "overMs": 0, "activity": null,
             "breaks": { "lunch": 0, "break": 0, "meeting": 0, "away": 0 } }
}
```

`status`: `done` (target reached), `short`, `today` (still running), `leave`, `holiday`, `weekly` (day off), `none` (a working day without
any time), `future`. `name` is the name of a holiday or leave. `workedMs` is active plus approved off-computer time; idle time never
counts. `activity` is active time as a share of active and idle time, 0 to 100, or `null`.

### `GET /api/device/day?day=2026-09-21`

```json
{
  "day": { "…": "as above" },
  "sessions": [
    { "id": "0d4e…", "startedAt": 0, "endedAt": 0, "project": "Website", "task": "Homepage", "note": "", "activeMs": 0, "idleMs": 0, "keys": 0, "clicks": 0 }
  ],
  "apps": [{ "name": "Visual Studio Code", "ms": 480000 }],
  "screenshots": [{ "id": "c3d0…", "takenAt": 0, "screen": 1, "blurred": false, "webcam": false, "activity": 90, "deletableUntil": 1790003000000 }],
  "attendance": { "at": 1789990000000, "status": "remote", "label": "Working remotely", "note": "" }
}
```

`screenshots[].activity`: active time as a share of the interval in which it was taken, 0 to 100; `null` when the interval did not arrive yet
or was deleted. `attendance`: what the person marked (section 11a), or `null`.

Everything else (reports, the list of who looked at them) is on the person's page:
`https://tracker.dashapp.cloud/o/<org>/my-time`; open it in the system browser.

### `GET /api/device/earnings`

`{ "currency": "EUR", "rate": 20, "today": { "workedMs": 3600000, "amount": 20 }, "month": { "workedMs": 36000000, "amount": 200 } }`: worked
hours times what the organization pays the person an hour. `rate` is `null` (and the amounts 0) when it does not use this: show nothing then.

### `POST /api/device/time-zone`

`{ "timeZone": "Europe/Lisbon" }`, or `""` to follow the computer again. `200 { "timeZone": "Europe/Lisbon" }`. `422 invalid` for a name
that does not exist. From then on new time counts on the days of that zone; days already counted stay.

## 10. Off-computer time

Time away from the computer (a meeting, a visit) that counts once somebody approves it.

- `GET /api/device/claims` → `{ "claims": [{ "id", "day", "from", "minutes", "reason", "project", "projectName", "task", "taskTitle", "note", "status", "decidedBy", "decisionNote" }] }`,
  the newest 100. `status`: `pending`, `approved`, `rejected`, `withdrawn`. `from` is a time of day (`"14:30"`) or empty.
- `POST /api/device/claims`
  `{ "id": "…", "day": "2026-09-21", "from": "14:30", "minutes": 45, "reason": "meeting", "project": null, "task": null, "note": "Visit at Globex" }` →
  `200 { "claim": { … } }`. 1 minute to 16 hours, not in the future, at most `offComputer.maxDaysBack` days ago, `reason` one of
  `offComputer.reasons`, `note` 3 to 500 characters. All claims of a day together at most 16 hours.
- `POST /api/device/claims/<id>/withdraw` while it is `pending`, else `409 decided`.

`403 off` when the organization does not use it.

## 11. Presence

`POST /api/device/presence` `{ "state": "lunch", "note": "Back at 14:00" }` → `200 { "presence": { "state", "note", "since" } }`. States: `working`, `lunch`,
`break`, `meeting`, `away`. `note` at most 140 characters. Any state but `working` pauses recording in the app; going back to `working`
resumes it. An organization may keep how long each state took (the consent text says so): send the change at once, and `working` when the
person is back. A state nobody ended on its day is not counted.

## 11a. Attendance

Only when the organization asks people to mark their attendance (`settings.askAttendance`). Until the person did, or a session of today arrived,
the heartbeat says `mayRecord: { "ok": false, "code": "attendance" }`. Work recorded without a network before that is taken all the same.

### `GET /api/device/attendance`

```json
{
  "asked": true,
  "day": "2026-09-21",
  "marked": true,
  "mark": { "at": 1789990000000, "status": "remote", "label": "Working remotely", "note": "Back at noon" },
  "statuses": [{ "value": "present", "label": "Present" }, { "value": "remote", "label": "Working remotely" }],
  "place": false
}
```

`statuses` are the organization's own (their **Lists** page). `mark` is `null` until the person marked the day; `marked` is also true when their first
session made the attendance. `place`: may the app offer to add the place?

### `POST /api/device/attendance`

`{ "status": "remote", "note": "Back at noon", "place": { "latitude": 38.72, "longitude": -9.14, "accuracy": 40 } }`, always for today in the
person's time zone. `note` (at most 500 characters) and `place` are optional; ask the person before adding the place. `200` with the same as
above. Marking again changes the mark and the note and keeps the time of the first. Send a heartbeat after it: `mayRecord` follows.

`403 off` (nobody asks for it, or a place while places are off), `403 consent`, `403 day-off`, `422 invalid` with `fields`.

Other portals hear of the day, the time and the mark. The note and the place stay here.

## 12. Locations

Only while `settings.location.enabled`, and only while recording: when recording starts, then at most every `everyMinutes` and only when the
person moved at least `minMeters`.

`POST /api/device/locations`
`{ "clientNow": 0, "items": [{ "id": "…", "at": 0, "latitude": 38.72, "longitude": -9.14, "accuracy": 40 }] }`, at most 100 →
`200 { "items": [{ "id", "status", "code"? }] }`, like section 6. `403 off` when it is switched off: delete what is waiting.

`GET /api/device/locations?day=2026-09-21` (today without `day`) →
`200 { "day": "2026-09-21", "places": [{ "id", "day", "at", "latitude", "longitude", "accuracy", "kind": "track" | "attendance" }] }`, oldest first:
what is stored about the person, also after places were switched off.

## 13. Messages and notices

A conversation between the person and the people who manage their time.

- `GET /api/device/messages?after=<at>` → `{ "messages": [{ "id", "at", "from": "me" | "manager", "name", "text" }], "unread": 1 }`, oldest first, at
  most 200; without `after` the newest 200.
- `POST /api/device/messages` `{ "id": "…", "text": "…" }` → `200 { "message": { … } }`. 1 to 2,000 characters.
- `POST /api/device/messages/read` `{ "upTo": <at> }` → `200 { "unread": 0 }`.
- `GET /api/device/notices?before=<at>` → `{ "notices": [{ "id", "title", "text", "from", "at", "seen": true }] }`: every notice to the person, newest
  first, 50 at a time; `before` is the `at` of the last one of the page before.
- `POST /api/device/notices/<id>/seen` → `200 {}`: the notice was shown; it leaves the heartbeat.

Texts are plain text. Never show them as HTML.

## 14. Updates

### `GET /api/device/update?platform=win32&arch=x64&version=1.4.0` (no token)

```json
{
  "available": true,
  "required": false,
  "version": "1.5.0",
  "minimumVersion": "1.2.0",
  "notes": "Faster start.",
  "publishedAt": 1789000000000,
  "file": { "name": "DashApp-Tracker-1.5.0-x64.exe", "url": "https://…", "size": 88123456, "sha256": "…", "arch": "x64" },
  "downloadsUrl": "https://tracker.dashapp.cloud/downloads"
}
```

Ask at the start and every 6 hours. `version`, `file`, `notes`, `publishedAt` are `null` when there is no release for this platform.
`file` fits the `arch` (or works on every one). Check `sha256` when it is not empty before installing anything.

`required`: this version is older than `minimumVersion`. The app does not record any more and offers the update, but it still sends
what is waiting: sync, screenshots and sign-out work with every version.

## 15. Sign out

`POST /api/device/sign-out` `{}` → `200 {}`. Ends the open session and the token. Send what is waiting first. Forget the token even when the call
fails.

## 16. Errors

```json
{ "error": "A sentence for the person, in English.", "code": "consent", "fields": { "note": "Write at least 3 characters." } }
```

`code` is for the app; `fields` only with `invalid`. The app can show its own words for a code.

| Status | Codes | What the app does |
| --- | --- | --- |
| `400` | `bad-request`, `api-version`, `bad-verifier` | a bug in the app: drop the item, write a log line |
| `401` | `signed-out` (unknown token, or not used for 90 days), `revoked` (device removed), `no-access` (tracking access ended), `not-member`, `org-closed` | delete the token, stop recording, show the sign-in page with the reason. Keep what is waiting for 7 days: it can be sent after the same person signs in to the same organization again |
| `403` | `consent`, `off`, `not-allowed`, `denied` | stop that kind of recording; drop the item |
| `404` | `not-found` | drop the item |
| `409` | `consent-changed`, `decided` | load again and show |
| `410` | `expired` | start the sign-in again |
| `413` | `too-large` | send fewer items in one call |
| `422` | `invalid`, `typed-content`, `bad-image` and the codes of section 6 | drop the item, write a log line |
| `426` | `update-required` | section 14 |
| `429` | `slow-down`, or no JSON | wait at least 60 seconds, then twice as long each time, up to 15 minutes |
| `5xx`, no network | `server-error` or none | keep the item, try again: 5 s, 15 s, 60 s, then every 5 minutes with some randomness |

## 17. Limits

| What | Limit |
| --- | --- |
| Calls of one device | 120 a minute; pieces of screenshots 300 a minute; pictures 300 a minute |
| `pair` | 30 a minute per address |
| `token` | once every `pollSeconds`; 60 a minute per attempt |
| All calls of one address | 20 a second on average, 60 at once (web server) |
| Body | 256 KB; screenshot piece 200 KB |
| One `sync` | 50 sessions, 200 intervals; split what is larger than 256 KB |
| One image | 10 MB, 16,384 pixels a side |
| Waiting on the computer | the app keeps up to 31 days; older time is refused anyway |

## 18. Versions

- This is version 1 (`x-device-api: 1`). The server sends the same header back. A version it does not know is answered with
  `400 api-version`.
- Version 1 only grows: new fields in answers, new optional fields in requests, new endpoints, new codes. A code the app does not know is
  handled by its status. Nothing is renamed or removed without a version 2, and version 1 then stays for at least 12 months.
- Which app versions may record is decided by the release record (`minimumVersion`), not by this number.

## 19. What the app must do

The server enforces what it can see. The rest is the app's promise to the person:

1. Record nothing before consent, while paused, on a locked screen, or when `mayRecord.ok` is false.
2. Count keys and clicks in memory; never read, keep or log which key it was. No clipboard, no microphone.
3. Show at all times whether it records (tray icon and window), and tell about every screenshot.
4. Stop and say so when a heartbeat answers `401`, `mayRecord.ok: false`, or a session that ended.
5. Without a network keep recording with the last settings for at most 24 hours since the last heartbeat that allowed it, then pause.
6. Keep the queue in the app's own folder, take items out only after a final answer, and delete images once they are sent.
7. Pause after `idle.pauseMinutes` of idle time (0: never) and when the computer sleeps; ask before it goes on.
8. Log no tokens, no window titles and no texts of messages.

## 20. Phones

The phone app (`app/`) is the same client on Android and iOS, with `platform` `android` or `ios`. What the phone's system does
not allow is never sent, so the server needs no rule of its own for it:

- `keys` and `clicks` are always `0` and `apps` is left out: no phone lets an app count key presses or taps, and the app does not
  read which other app is in front. A phone is "in use" while its screen is on and unlocked (Android) or the app is in front (iOS);
  the rest is idle by the rule of section 6.
- Screenshots (Android only) come after the person allowed Android's screen-capture prompt, again at the start of every session.
  Declined, recording does not start; stopped from the system, it pauses. Each one shows a notification. The camera picture needs
  the camera permission. iOS lets no app capture the screen or use the camera in the background: an iPhone sends no screenshots,
  and counts time only while the app is open.
- Updates: `GET /api/device/update?platform=android&arch=universal&version=…`; a release file for `android` is an `.apk`, one for
  `ios` a link to the store or TestFlight.
