# Time Tracker app (Android and iOS)

The phone app of the Time Tracker portal (`tracker.dashapp.cloud`). It speaks the portal's device API
([../DEVICE_API.md](../DEVICE_API.md)) exactly as the desktop app does, so the same person, settings, consent, sessions,
screenshots, claims and messages show on the same pages of the portal. Kotlin Multiplatform with Compose Multiplatform, in the
DashApp theme of `core/platform/sdui/kotlin/sdui-compose` (included in `settings.gradle.kts` the way the Client and Laundry apps
include it).

## What a phone records, and what it cannot

| | Android | iPhone |
| --- | --- | --- |
| Time worked, active or idle | yes: screen on and unlocked is "in use" | only while the app is open; leaving it is idle |
| Goes on with the app closed | yes: a foreground service with an ongoing notification | no: iOS stops apps that are not in front |
| Idle pause after `idle.pauseMinutes` | yes | yes |
| Screenshots | yes, after Android's screen-capture prompt, asked at the start of every session | no: iOS lets no app capture the screen |
| Camera picture in the screenshot's corner | yes, after the camera permission | no |
| Key presses, taps, which app is in front | never | never |

These are the systems' rules, not choices. The app says so on the consent screen and in Settings ("What this phone records",
`PhoneRecords` in `Forms.kt`), next to the organization's own facts. When the organization takes screenshots and the person
declines Android's capture prompt, tracking does not start and the app says why; when the share is stopped from the system,
recording pauses. Every screenshot shows a notification, with a sound unless the organization or this phone muted it.

## Screens

| Tab | What |
| --- | --- |
| Sign-in | The organization's link (optional); the browser opens the organization's login page, the phone shows the code, the app polls for its token (device flow with PKCE, section 3). The phone never sees a password |
| Consent | The organization's text, every fact, "What this phone records", the name when required; accept, decline, sign out |
| Today | Recording state, project and task, start / stop / resume, presence (lunch, break, meeting, away pause recording), attendance when the organization asks for it, today's hours, notices |
| Records | The sessions and screenshots of the day, delete while the organization allows it, the person's page in the portal |
| Report | The days of a month against their target, the month's totals and earnings (when the organization uses rates) |
| Messages | The conversation with managers, notices, off-computer time (claims with day, time, minutes, reason and note; withdraw while pending) |
| Settings | What this phone records, time zone, theme, the phone's own capture-sound mute, updates, withdraw consent, sign out |

Every form checks its fields first (`Forms.kt`, the same rules as the server) and shows the problem under the field; the
server's own `fields` answer is shown the same way.

## Layout

| Path | What it is |
| --- | --- |
| `composeApp/src/commonMain` | `Api.kt` (the device API with its headers), `Models.kt`, `Crypto.kt` (SHA-256, PKCE, ids), `Recorder.kt` (sessions, intervals, idle, screenshot moments, the queue kept in the store), `AppModel.kt` (every rule of the app), `Forms.kt` (field checks, dates, "What this phone records"), `App.kt` and `Tabs.kt` (Compose screens) |
| `composeApp/src/androidMain` | `MainActivity` (system prompts, one model per process), the Keystore store, `KeepAliveService` (foreground service, notifications), `ScreenCapture` (MediaProjection), `FrontCamera` (Camera2 still), `Pictures` (size, blur, corner, JPEG) |
| `composeApp/src/iosMain` | `MainViewController`, the Keychain store; no capture, no background |
| `composeApp/src/commonTest`, `jvmTest` | Unit tests against Ktor's `MockEngine` (sign-in, consent, recording, heartbeat, every tab) and Compose UI tests on the JVM; Kover gate 85 % |
| `iosApp/` | The Xcode project (SwiftUI host) |

## Build and test

Requirements: JDK 17 or 21, the Android SDK, and Xcode on a Mac for iOS.

```sh
cd core/platform/portals/tracker/app
./gradlew :composeApp:jvmTest :composeApp:koverVerifyJvm   # tests and the coverage gate
./gradlew :composeApp:assembleDebug                         # Android APK
./gradlew :composeApp:linkDebugFrameworkIosSimulatorArm64   # the iOS framework (macOS only)
```

CI (`.github/workflows/dashapp-deploy.yml`) runs the tests, the gate and the Android build on Linux, and builds the iOS
framework and runs the shared tests on the iOS simulator on a macOS runner. iOS cannot be built on Windows.

iOS: `open iosApp/iosApp.xcodeproj` and run the `iosApp` scheme (it builds the Kotlin framework itself);
`Configuration/Config.xcconfig` holds the bundle id and versions.

The app talks to `https://tracker.dashapp.cloud` (`Config.BASE_URL`). For a local portal from the Android emulator, change
it to `http://10.0.2.2:9126`; cleartext is allowed for that address only.
