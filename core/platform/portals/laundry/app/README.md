# Laundry apps (Android and iOS)

One codebase, three apps for the laundry portal (`laundry.dashapp.cloud`):

| App | For | Signs in with | Tabs (server screens) |
| --- | --- | --- | --- |
| **Laundry** (`customer`) | Customers of a laundry | A 6-digit code sent to their phone (WhatsApp) or email | `home` (orders, package, points), `pickup`, `profile`; `order/<id>` opens from home |
| **Laundry Worker** (`worker`) | Workers at a counter or plant | Their DashApp account (email and password) | `home` (shift, queues), `scan`, `earnings` |
| **Laundry Rider** (`rider`) | Delivery partners | Their DashApp account (email and password) | `home` (shift), `trip` (today's stops), `earnings` |

Kotlin Multiplatform with Compose Multiplatform. The apps have almost no screens of their own: every page is an SDUI
screen of the laundry server (`../server/src/screens.rs`), drawn by the shared renderer in
`core/platform/sdui/kotlin/sdui-compose` (included in `settings.gradle.kts` exactly as the DashApp Client app includes
it). A change to a screen reaches all three apps without a release. Buttons in the screens call the server's routes
themselves (scan, duty, trip stops, pickups, profile), with field errors under the fields.

## Layout

| Path | What it is |
| --- | --- |
| `composeApp/src/commonMain` | `Config.kt` (flavours, tabs, URLs, the secure store), `Api.kt` (HTTP client and its auth headers), `CustomerSignIn.kt` (the customer's code steps), `AppModel.kt` (state of all three apps), `App.kt` (shell: top bar, organization switcher, account menu, tabs, `ScreenHost`), `SignInScreens.kt` (staff and customer sign-in) |
| `composeApp/src/androidMain` | `MainActivity`, the Keystore-encrypted store; the flavour from `BuildConfig.FLAVOR` |
| `composeApp/src/iosMain` | `MainViewController`, the Keychain store; the flavour from `Info.plist` |
| `composeApp/src/commonTest`, `jvmTest` | Unit tests (API client against Ktor's `MockEngine`, sign-in steps, model) and Compose UI tests on the JVM |
| `iosApp/` | The Xcode project (SwiftUI host); `Configuration/Config.xcconfig` picks the app |

## Sign-in

**Customers** (no DashApp account), against `https://laundry.dashapp.cloud/api/public/laundry/<org>/…`:

1. A build made for one laundry knows its organization slug (`LAUNDRY_ORG`, below). A build without one asks for the
   laundry's code (the slug), and remembers the last one.
2. `POST code {contact}` sends a code by WhatsApp (phone) or email (5 an hour per contact).
3. `POST verify {contact, code}` answers `{session}`. A phone the laundry does not know yet gets a 422 on `name`: the
   app asks the customer's name and verifies again with it. The server counts a checked code as used, so when that
   second call is refused on `code` the app sends a new code by itself and keeps the name for it. An email cannot
   sign a new customer up (422 on `contact`): the app goes back to the first step.
4. The session key is stored (Android Keystore / iOS Keychain) and sent as `x-laundry-session`. Screens:
   `GET me/screens/{home|order/<id>|pickup|profile}`. **Sign out** calls `POST me/logout`, then forgets the key (it
   is forgotten even offline); the laundry stays filled in.

**Workers and riders** sign in like the DashApp Client app: email and password of the account DashApp made for them
(`POST https://app.dashapp.cloud/api/auth/token`), then `GET /api/session` lists their organizations with the laundry
portal. The token goes as `Authorization: Bearer`; screens are `GET /api/o/<org>/laundry/screens/{home|scan|trip|earnings}`.
More than one laundry: tap its name in the header to switch; the choice is remembered. An account in no laundry is
told to ask their manager (the manager adds them under Workers and riders).

For everyone: writes carry `x-portal-request: 1` (the portal's write guard); a 401 signs out with "Your sign-in has
ended"; the token or session is sent to the laundry portal only, never to another host a screen links to. A tab
replaces the route stack, other routes are pushed; back (system back on Android, the arrow in the header) pops them,
and on the customer's code and name steps goes back to the first step. **↻** in the header reloads the screen (the
laundry portal has no live signal feed).

## Build each app

Requirements: JDK 17 or 21, the Android SDK, and Xcode on a Mac for iOS.

```sh
cd core/platform/portals/laundry/app
./gradlew :composeApp:installCustomerDebug   # Laundry           cloud.dashapp.laundry.customer
./gradlew :composeApp:installWorkerDebug     # Laundry Worker    cloud.dashapp.laundry.worker
./gradlew :composeApp:installRiderDebug      # Laundry Rider     cloud.dashapp.laundry.rider
./gradlew :composeApp:assembleDebug          # all three APKs
./gradlew :composeApp:installCustomerDebug -PLAUNDRY_ORG=fresh   # a customer app made for one laundry
```

iOS: `open iosApp/iosApp.xcodeproj` and run the `iosApp` scheme (it builds the Kotlin framework itself). It builds the
customer app by default; `Config.xcconfig` holds the defaults. The other apps (or a customer app for one laundry)
are the same project with other build settings:

```sh
xcodebuild -project iosApp/iosApp.xcodeproj -scheme iosApp -configuration Release \
  LAUNDRY_FLAVOUR=worker LAUNDRY_DISPLAY_NAME="Laundry Worker" PRODUCT_BUNDLE_IDENTIFIER=cloud.dashapp.laundry.worker
xcodebuild ... LAUNDRY_FLAVOUR=rider LAUNDRY_DISPLAY_NAME="Laundry Rider" PRODUCT_BUNDLE_IDENTIFIER=cloud.dashapp.laundry.rider
xcodebuild ... LAUNDRY_ORG=fresh      # customer app for one laundry
```

The apps talk to `https://laundry.dashapp.cloud` (`Config.BASE_URL`). For a local portal from the Android emulator,
change it to `http://10.0.2.2:<port>`; cleartext is allowed for that address only.

## Release

- **Version**: `APP_VERSION_NAME` in `gradle.properties` (and `MARKETING_VERSION` for iOS); the build number comes
  from `-PAPP_BUILD_NUMBER=<n>` (iOS: `CURRENT_PROJECT_VERSION`).
- **Android**: `./gradlew :composeApp:bundleCustomerRelease :composeApp:bundleWorkerRelease :composeApp:bundleRiderRelease -PAPP_BUILD_NUMBER=<n>`
  with `ANDROID_KEYSTORE_PATH`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD` set
  (without them the release build is unsigned). Each flavour is its own Play listing (its own application id).
- **iOS**: archive once per app with the settings above plus `DEVELOPMENT_TEAM`, then upload each to its own App
  Store Connect app (`cloud.dashapp.laundry.customer`, `.worker`, `.rider`).
- No release workflow exists yet; CI (`laundry-app` in `.github/workflows/dashapp-deploy.yml`) runs the tests, the
  coverage gate and the Android debug build whenever this folder or `core/platform/sdui` changes.

## Tests

```sh
./gradlew :composeApp:jvmTest              # unit and Compose UI tests on the JVM
./gradlew :composeApp:koverVerifyJvm       # coverage gate (85 % of lines outside composables)
./gradlew :composeApp:detekt               # detekt 1.23 needs JDK 17 or 21 to run Gradle
./gradlew :composeApp:assembleDebug
```

- `ApiTest.kt`: URLs, which header each app sends (and never to another host), the write guard, password sign-in,
  the session, the customer's code, verify and logout calls, the server's problems with their field.
- `CustomerSignInTest.kt`: every customer step, including the new-phone path with a second code and the email that
  cannot sign up.
- `AppModelTest.kt`: flavours and tabs, staff sign-in and session failures, organization switching, routes and back,
  theme, sign-out for both kinds, a 401 signing out.
- `AppUiTest.kt`: a worker signing in and working through tabs, refresh, switch and sign-out; a new customer signing
  up and following an order; a single-laundry build; the error and retry pages.

iOS sources compile only on macOS (`./gradlew :composeApp:linkDebugFrameworkIosSimulatorArm64`).
