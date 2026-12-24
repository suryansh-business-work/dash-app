# Meeting capture worker

The service the AI portal's Meeting Note Taker talks to. When a person books a Google Meet, the portal asks this worker to
join it as a guest. The worker opens the meeting in a real browser, asks to be let in, tells the people that the meeting is
recorded for notes, records the call's sound in parts, turns each part into text, and sends the words back to the portal.
The portal writes the notes. The worker never keeps the words.

```
 AI portal ──signed HTTP──▶  meeting-capture  ──▶ Chromium (Xvfb) ──▶ PulseAudio sink ──▶ ffmpeg ──▶ parts (WAV)
     ▲                            │                                                                     │
     └───── signed callbacks ◀────┴──── speech engine (whisper sidecar or an OpenAI-compatible service) ◀┘
```

The contract is written from the portal's side in `core/platform/portals/ai/README.md` (Meeting Note Taker, "The capture
worker") and implemented there in `server/src/notetaker/worker.rs` and `callback.rs`. This service is the other half.

## What is in this folder

| Path | What |
| --- | --- |
| `src/` | The worker: Node 22 + TypeScript, Playwright (Chromium), no web framework. |
| `test/` | vitest suites with a fake browser, fake ffmpeg and PulseAudio, fake speech engine. No Chromium needed. |
| `whisper-sidecar/` | A small speech to text server (faster-whisper, OpenAI-compatible) with its own Dockerfile. |
| `Dockerfile`, `docker-entrypoint.sh` | The worker's image (Chromium, Xvfb, PulseAudio, ffmpeg). |
| `docker-compose.example.yml` | A worker and a whisper sidecar side by side, to copy from. |

## The API (portal to worker)

Every request except `GET /health` must be signed (see below). Answers are JSON. A refusal is
`{"error": {"code": "...", "message": "..."}}`.

| Route | What it does |
| --- | --- |
| `POST /sessions` | Starts a session. Body: `{id, org, meetingUrl, displayName, language, maxMinutes, segmentSeconds, aloneMinutes, consentMessage, audioRetentionHours, callback}`. Answers `201` with the session. The same request again (same id, organization and meeting) answers `200` with the session it started, so a portal that never heard the first answer is not told "duplicate". |
| `GET /sessions/{id}` | Where the session stands. `404` when the worker does not know it (it was removed, or the worker restarted). |
| `POST /sessions/{id}/leave` | Leaves the meeting, waits until the last part is written, answers the final session. |
| `DELETE /sessions/{id}` | Leaves if needed, cancels work in progress, deletes the session and every file it holds. |
| `DELETE /sessions/{id}/segments/{index}` | Deletes the audio of one part. Deleting audio that is already gone is fine (`200`). `409 NOT_READY` for the part still being recorded, `404` for a part that never existed. |
| `GET /health` | Open. `{ok, active, max}`; for the container's health check. |

A session is answered as `{state, reasonCode, reason, participants, startedAt, admittedAt, endedAt, recordedSeconds, segmentsTotal}`.
`state` is `LAUNCHING`, `JOINING`, `WAITING_ADMISSION`, `IN_MEETING`, `LEFT` or `FAILED`; it only moves forward.
`segmentsTotal` counts the parts that are complete (all of them once the session is over).

Refusals the portal reacts to: `AT_CAPACITY` (`429`, also `503` while the worker stops) and `DISK_FULL` (`507`) make the
meeting wait and try again; anything else fails it with the message. Others: `DUPLICATE` (`409`), `INVALID_REQUEST` (`400`,
with the wrong `fields` and never their values), `INVALID_JSON`, `BODY_TOO_LARGE` (`413`), `INVALID_SEGMENT`, `NOT_FOUND`,
`UNAUTHORIZED` (`401`), `INTERNAL` (`500`, no detail).

### The signature

Both directions carry `x-dashapp-timestamp` (seconds) and `x-dashapp-signature: sha256=<hex>`, the HMAC-SHA256, under the
shared secret, of `<timestamp>.<METHOD>.<path>.<body>`: `<path>` has no query, `<body>` is the exact body text (empty for
`GET` and `DELETE`). A request older or newer than 300 seconds, or signed with a secret shorter than 24 bytes, is refused with
`401` before anything is read. `test/signing.test.ts` pins the format against signatures made with OpenSSL for the
requests used in the portal's own Rust tests.

## Callbacks (worker to portal)

The worker posts to the `callback` address of the session, `<PUBLIC_ORIGIN>/api/notetaker/worker/{org}/events`, with the
same signature (over the path of that address).

- `{event: "status", session, state, reasonCode, reason, participants, admittedAt, endedAt, recordedSeconds, segmentsTotal}`
  on every change of state, once the session is over with the final count of parts.
- `{event: "segment", session, index, startMs, seconds, audioKept, status?: "failed", error?, lines: [{startMs, endMs, speaker, text}]}`
  for each recorded part, in order. Times are milliseconds from the start of the recording, so a line's time is already the
  time in the meeting. `speaker` is empty (the engines do not tell speakers apart). A part that could not be turned into text
  is sent with `status: "failed"` and a plain `error`. A silent part is sent with no lines and is not sent to the speech engine.

An event the portal does not take (`5xx`, `408`, `425`, `429`, no answer) is sent again after 1, 2, 4, 8 … seconds (up to 30),
`CALLBACK_ATTEMPTS` times. An event that still did not go through is kept in memory and tried again every minute until it is
`CALLBACK_GIVE_UP_MINUTES` old, then dropped with a log line. A refusal such as `401` or `404` is not repeated. Events of one
session are sent one after the other. The portal answers `{ok: true, ignored: true}` for a session that is no longer the
meeting's; that is logged and nothing more is done.

### Why a session ends

`LEFT` with `reasonCode`: `LEAVE_REQUESTED`, `MAX_MINUTES`, `ALONE` (nobody else for `aloneMinutes`), `MEETING_ENDED`, `REMOVED`.
`FAILED` with `reasonCode`: `INVALID_LINK`, `SIGN_IN_REQUIRED` (the meeting does not let guests in), `DENIED`, `REMOVED`,
`ADMISSION_TIMEOUT` (`ADMISSION_TIMEOUT_SECONDS`, default 10 minutes), `MEETING_ENDED` (before it was let in),
`VERIFICATION_REQUIRED` (Google asked for a human check; the worker never tries to pass it), `BROWSER_CRASHED` (after two
rejoins), `CAPTURE_FAILED`, `DISK_FULL` (the disk went below `HARD_FREE_MB` during the call), `INTERNAL`. What was recorded
before a failure is still sent; the portal turns it into notes.

## The join

A headful Chromium (inside Xvfb; Meet turns many headless browsers away) opens the link in a context that grants no permission,
so the camera and microphone stay off. It dismisses the "use your microphone" prompt, types the display name, presses "Ask to join"
(or "Join now"), and waits to be let in. After it is let in it writes the consent message in the call's chat (if the chat cannot
be reached the call goes on, and it is logged). Recording starts only after admission. Its own sound never reaches the
recording: every session has its own PulseAudio null sink and ffmpeg records only that sink.

The worker does not hide that it is automated and does not answer a verification page. The page is read from landmarks
(the "Leave call" button) and text outside the call; text inside the call is the chat, which anyone can write, and is never used.
Google changes Meet's screens from time to time: `src/meet/classify.ts` (what the page shows) and `src/meet/chromium.ts`
(selectors) are the two files to adjust.

## Speech to text

`STT_ENGINE` picks one; both speak the OpenAI audio API (`POST <STT_URL>/audio/transcriptions`, `response_format=verbose_json`).

- `whisper` (default): the `whisper-sidecar/` server, or any server that answers the same way. No key.
- `openai`: any OpenAI-compatible endpoint, with `STT_API_KEY`. The default address is OpenAI's. That service accepts files up to
  25 MB; a part is about 1.9 MB per minute, so keep `segmentSeconds` at 600 or less (`STT_MAX_UPLOAD_MB` stops a larger part from
  being sent and the part is reported as failed).

`language` from the portal: `auto` and `mixed` let the engine detect it; `hi`, `en` and other codes are passed on. A failure that
may pass (no answer, `5xx`, `429`) is tried again up to `STT_ATTEMPTS` times; a refusal (wrong key, bad file) is not.

Provider keys live in the worker's environment only (they are not an organization's secret and are never sent to the portal).

## Settings

| Variable | Default | Meaning |
| --- | --- | --- |
| `MEETING_WORKER_SECRET` | none, required | Shared with the portal; 24 characters or more. |
| `PORT` | `2070` | Listening port. |
| `WORK_DIR` | `/work` | Where sessions are recorded. Wiped at start. |
| `MAX_SESSIONS` | `1` | Meetings at the same time (1 to 16). More: `AT_CAPACITY`. |
| `MIN_FREE_MB` | `2048` | A new session is refused (`DISK_FULL`) below this much free disk. |
| `HARD_FREE_MB` | `MIN_FREE_MB / 4` | A running call stops, keeping what it has, below this. |
| `SESSION_TTL_HOURS` | `6` | A finished session nobody removed is deleted after this (or after its audio hours, if longer). |
| `MAX_AUDIO_RETENTION_HOURS` | `720` | The most the worker keeps audio, whatever the portal asks. |
| `ADMISSION_TIMEOUT_SECONDS` | `600` | How long to wait to be let in. |
| `CALLBACK_ALLOWED_HOSTS` | empty (any) | Comma list of hosts a callback may point at, for example `ai.example.com`. Set it. |
| `CALLBACK_ATTEMPTS`, `CALLBACK_GIVE_UP_MINUTES` | `6`, `60` | See Callbacks. |
| `SHUTDOWN_GRACE_SECONDS` | `45` | See Shutdown. |
| `STT_ENGINE` | `whisper` | `whisper` or `openai`. |
| `STT_URL` | `http://whisper:8000/v1` (`https://api.openai.com/v1` for `openai`) | Base address of the speech API. |
| `STT_API_KEY` | none (required for `openai`) | Sent as `Authorization: Bearer`. |
| `STT_MODEL` | `whisper` (`whisper-1` for `openai`) | Model name in the request. |
| `STT_TIMEOUT_SECONDS`, `STT_ATTEMPTS`, `STT_MAX_UPLOAD_MB`, `STT_PROMPT` | `600`, `3`, `200` (`24` for `openai`), none | Request limits; `STT_PROMPT` is words that help with names and terms. |
| `CHROMIUM_PATH` | Playwright's Chromium | Use another browser. |
| `CHROMIUM_SANDBOX` | `true` (`false` in the image) | The image turns it off: a default container cannot give the browser the kernel features it needs. |
| `FFMPEG_PATH`, `PACTL_PATH` | `ffmpeg`, `pactl` | Tools. |

The sidecar has its own: `WHISPER_MODEL` (`small`), `WHISPER_DEVICE` (`auto`), `WHISPER_COMPUTE_TYPE` (`int8`), `WHISPER_VAD`,
`WHISPER_CONCURRENCY`, `WHISPER_MAX_UPLOAD_MB`, `WHISPER_API_KEY` (optional), `WHISPER_PRELOAD`.

## Pointing the AI portal at it

In the AI portal's environment (the platform's, not an organization's):

```
MEETING_WORKER_URL=http://meeting-capture:2070        # an address the portal can reach; no trailing path
MEETING_WORKER_SECRET=<the same secret, 24+ characters>
PUBLIC_ORIGIN=https://ai.example.com                  # the portal's public address; the worker posts back to it
```

and in the worker `MEETING_WORKER_SECRET` (the same) and `CALLBACK_ALLOWED_HOSTS=ai.example.com`. `PUBLIC_ORIGIN` must not carry a
path. The worker must be able to reach that address (it posts to it from inside its own network). Without `MEETING_WORKER_URL`
and the secret the portal keeps meetings queued and says so; words given by hand still work. The worker should not be exposed
to the internet: only the portal calls it, and only the signature protects it.

## Sizing

- One meeting at a time takes about 1 CPU core and 1.5 to 2 GB of memory for the headful browser (video is decoded even though
  nobody looks at it), plus a little for ffmpeg. Give the container `shm_size: 1gb`. Plan for `MAX_SESSIONS` meetings at that
  rate, with a core of headroom.
- Disk: 16 kHz mono sound is about 1.9 MB a minute (115 MB an hour). With no retention only the part being recorded and the
  parts waiting for the speech engine are on disk, a few tens of megabytes. With `audioRetentionHours` it is 115 MB per meeting
  hour for as long as it is kept; size `WORK_DIR` for that and watch `MIN_FREE_MB`.
- Speech engine: `small` with `int8` on a CPU keeps up with a live meeting on about 4 cores; `large-v3` is for a GPU
  (`WHISPER_DEVICE=cuda`, and a CUDA build of the sidecar). Parts are done in order, one at a time per session, so a slow engine
  delays the notes, not the recording. The portal waits 30 minutes after a meeting ends for the last parts, so the engine
must finish a meeting's parts within that. Measure with your own meetings.
- The whisper sidecar downloads its model once into `/models` (a volume): about 0.5 GB for `small`, 3 GB for `large-v3`.

## Privacy

- The worker joins as a guest with a visible name and tells the call in chat that it records for notes. The portal requires the
  person who books a meeting to say that everyone was told; the consent text is the organization's.
- Audio is deleted as soon as a part has been turned into text, unless the organization chose to keep it for some hours
  (`audioRetentionHours`, never more than `MAX_AUDIO_RETENTION_HOURS`); the portal also asks for deletion, and the worker's own
  janitor deletes kept audio when its hours pass.
- The words are never written to disk and never logged: they go to the speech engine, then to the portal. Callbacks that could
  not be delivered wait in memory only. Logs are one JSON line each with ids, codes and counts, never a transcript, a chat
  message, an address with a query, a key or the secret.
- The speech engine sees the audio. The `whisper` sidecar runs on your network; with `openai` the audio goes to that provider.
- A restart wipes `WORK_DIR`. A meeting that was running is lost from the worker's side: the portal asks, gets `404`, and
  turns what it already has into notes.

## Shutdown

On `SIGTERM` the worker stops taking sessions (`AT_CAPACITY`, so the portal waits), leaves every call, lets recorded parts reach
the speech engine and the portal for up to `SHUTDOWN_GRACE_SECONDS`, and exits. Give the container a `stop_grace_period` longer than
that (the example uses 60 s).

## Running the tests

```
npm install            # PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 skips the browser download; the tests do not need it
npm run typecheck
npm test               # or: npm run test:coverage
```

`whisper-sidecar/test_server.py` runs with `python -m unittest` in that folder (standard library and a fake model only).

## Not covered here

- The real Google Meet pages and the real Chromium, ffmpeg, PulseAudio and faster-whisper are not run by the tests; they are
  behind interfaces and replaced by fakes. Try one real meeting after every change of image, and after Google changes Meet.
- Telling speakers apart (the portal shows lines without a name).
- Joining meetings of a calendar by itself, and Microsoft Teams or Zoom links.
