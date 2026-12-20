# DashApp Time Tracker, the desktop app

Records working time on Windows, macOS and Linux, for any organization on DashApp, with the person's consent.

It is a client only. The server is the Rust service of the portal (`core/platform/portals/tracker/server`), and the app talks to it
through one contract: [`DEVICE_API.md`](../platform/portals/tracker/DEVICE_API.md). Every rule about work comes from there: who may record,
targets, days off, what counts, approvals, what hours are worth, how long a screenshot can be deleted. The app opens no port and has no
database. It keeps only what waits to be sent (a queue of small files), the sign-in (sealed by the system) and the person's own choices.

## What it does

- Sign in through the system browser (a code to compare, PKCE). The app never sees a password.
- Asks for consent with the organization's own text, and for the person's full name where the organization wants it. Before "I agree"
  nothing is recorded, and consent can be withdrawn. Who does not agree is signed out.
- Offers the person's own tasks first, and says which project gets the time of who chose none.
- Records sessions in pieces of time: active and idle time, the number of keys and clicks, the app in front, and, when the organization
  switched it on, window titles, screenshots, a small camera photo in a corner of a screenshot, and the place.
- Pauses by itself when nobody is there, the screen is locked, the computer sleeps, the person is at lunch, or the server was not reached
  for 24 hours.
- Works offline: what could not be sent stays in the queue and is sent later, also after a crash or a restart.
- Shows today, own days with a calendar, chart and file export, earnings, off-computer time, messages, notices
  and settings.

## What it never does

- Read, keep or log which key was pressed. The callback of the counter gets an event and adds one.
- Use the clipboard or the microphone.
- Record before consent, while paused, on a locked screen, or when the server says no.
- Take a screenshot in secret: each one comes with a notification, and the tray icon always shows the state.
- Keep a picture after it was sent. The last one can be looked at from memory until the session ends.
- Load anything from the network into a window. Pages come from the app itself, under a strict content security policy.

`src/main/privacy.test.ts` holds these promises as tests.

## Run and test

Node 24 is needed. Install scripts of packages stay off; only Electron's own download is started by hand.

```sh
npm ci --ignore-scripts
node node_modules/electron/install.js    # once, for dev and smoke

npm run dev          # with reload; talks to http://localhost:9126 (the tracker portal of core/platform)
npm run lint
npm run typecheck
npm run coverage     # all tests; below 100% it fails
npm run build && npm run smoke
```

A development run takes other servers from `TRACKER_API_URL` and `TRACKER_SIGN_IN_URL`. An installed app ignores both and always uses
`https://tracker.dashapp.cloud` and `https://app.dashapp.cloud`.

A development run records the real computer as soon as you sign in, agree and press Start. The smoke test does not: it starts the built app
against a small stand-in of the API (`smoke/server.mjs`) with a fake screen, keyboard and app in front (`smoke/fake.cjs`).

| Folder | What is in it |
| --- | --- |
| `src/main` | Everything that records, stores and sends. `tracker.ts` joins it, `record/` is the engine and the queue, `api/` the calls, `system/` the parts that touch Electron and the computer |
| `src/preload` | The bridge: two functions, nothing else |
| `src/renderer` | The window (React, MUI). It shows the state it is sent and asks for commands |
| `src/shared` | Types of the API, the commands with their schemas, and every text (`texts.ts`) |
| `packaging`, `resources` | Icons, made from DashApp's logo by `npm run icons` |

Each command of a window is checked against its schema in the main process. A translation is a second object with the keys of `texts.ts`.

## Build the installers

```sh
npm run package                     # for the system it runs on, into release/
npm run package -- --win nsis:x64   # only one of them
```

| System | Files |
| --- | --- |
| Windows | `nsis` installer for x64 and arm64, per person, no administrator needed |
| macOS | `dmg` for Intel and Apple silicon; needs a Mac |
| Linux | `AppImage` and `deb` for x64 and arm64 |

`scripts/native.mjs` checks the sha256 of the native part that reads the app in front before it is packed.

On GitHub: Actions, "tracker app", "Run workflow", with a version like `1.2.0`. The run checks everything, builds on the three systems and
keeps the installers with their sha256 for 30 days. It publishes nothing.

## Signing

Without certificates the installers are not signed. Windows then shows a SmartScreen warning, and macOS refuses a downloaded app. The names
below are read from the environment; no file of this repository holds a certificate or a password.

| System | Names |
| --- | --- |
| Windows | `WIN_CSC_LINK` (the certificate, a file or base64), `WIN_CSC_KEY_PASSWORD` |
| macOS, signing | `CSC_LINK` (Developer ID Application), `CSC_KEY_PASSWORD` |
| macOS, notarization | `APPLE_API_KEY`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` |

To sign on GitHub, add them as secrets to the `npm run package` step of `.github/workflows/tracker-app.yml` and remove
`CSC_IDENTITY_AUTO_DISCOVERY` there.

## From a build to the download page

1. Run the workflow with the new version and download its files.
2. Install each one and try it. Sign-in, a short recording and a screenshot are enough.
3. Put the files where everybody can fetch them over https.
4. Add the release in the tracker portal for each system and processor: version, notes, address, size, and the sha256 from the workflow. The
   portal's download page and the update check of installed apps both read that record.
5. Set the minimum version only when older apps must stop recording. They still send what is waiting.

An installed app asks for updates at its start and every 6 hours. It downloads a file only when the record has a sha256, and opens it only when
the sum fits; without one it sends the person to the download page.

## Limits that are known

- Windows on arm64: the app in front stays empty, get-windows has no build for it.
- Linux under Wayland: the app in front stays empty, the system may ask for each screenshot, and keys may not be counted.
- Linux: a see-through window is not offered, Electron cannot do it there.
