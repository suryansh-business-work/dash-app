# The phone apps of DashApp's businesses (Android and iOS)

One codebase, many apps. A build says which app it makes: its kind, name, ids, icon, colour and organization. The Mobile
Apps portal (`mobile.dashapp.cloud`, [`portals/mobile`](../portals/mobile/README.md)) keeps those values for every
business and starts the builds; nothing about a single business is in this folder.

| Kind | For | Portal | Signs in with |
| --- | --- | --- | --- |
| `salon`, `food`, `laundry`, `realestate`, `shop`, `bookings` | Customers | Salon, Dine, Laundry, Realstate, Ecomm, Bookings | A 6-digit code on their phone number (Customers portal) |
| `salon-team`, `food-team`, `laundry-team` | The team | Salon, Dine, Laundry | Their DashApp account |
| `rider` | Delivery partners | Fleet | Their DashApp account |
| `employee` | Employees | Employee | Their DashApp account |
| `crm` | The sales team | CRM; the note taker from AI | Their DashApp account |

Kotlin Multiplatform with Compose Multiplatform. The apps have almost no screens of their own: every page is an SDUI
screen of a portal's server, drawn by the shared renderer in `core/platform/sdui/kotlin/sdui-compose`. A change to a
screen reaches all phones without a release.

## Which screens a server gives

- Team: `GET /api/o/{org}/{segment}/screens/{route}` with `Authorization: Bearer`.
- Customers: `GET /api/public/{segment}/{org}/me/screens/{route}` with `x-customer-session`.

Every kind starts at `home`; `Kind` in `Config.kt` has each kind's tabs, which are routes too. Other routes a screen
links to are pushed. A link to a file (`/api/….pdf`) is fetched with the sign-in and opened in the phone's app for it; when
there is none, as often with `.md` or `.csv`, Android offers its share sheet. iOS always shows the share sheet. Full `https`
links open in the browser.

A path belongs to the app's own portal, except these. `Endpoints` in `Api.kt` decides by the path alone, for screens,
lists, writes, uploads and files:

| Kinds | Route or path | Portal | Asked at |
| --- | --- | --- | --- |
| Customers' | `profile`, `profile/…` | Customers | `/api/public/customers/{org}/me/screens/profile…` |
| Customers' | `/api/public/customers/…` | Customers | the same path |
| `crm` | `notetaker`, `notetaker/{route}` | AI | `/api/o/{org}/notetaker/screens/home`, `…/screens/{route}` |
| `crm` | `/api/o/{org}/notetaker/…`, `/api/o/{org}/assistant/…` | AI | the same path |

`/api/o/{org}/ai/…` stays with the app's own portal: every portal has it, for its own prompts. The token or session goes
only to the app's portal and the other one of its kind in this table, never to another host, also not after a redirect.

## Layout

| Path | What it is |
| --- | --- |
| `composeApp/src/commonMain` | `Config.kt` (kinds, tabs, URLs, the secure store), `Platform.kt` (what a phone gives the app), `Api.kt` (HTTP client and its headers), `CustomerSignIn.kt` (the customer's code steps), `AppModel.kt` (state of every app), `Riding.kt` (a rider's place and what waits for a network), `App.kt` (which page is shown, in the chosen theme), `Shell.kt` (the one shell of all kinds: top bar, organization switcher, tabs, `ScreenHost`), `SettingsScreen.kt`, `SignInScreens.kt` |
| `composeApp/src/androidMain` | `MainActivity`, the Keystore-encrypted store; the brand from `BuildConfig` |
| `composeApp/src/rider` | The manifest of rider apps: only they ask where the phone is |
| `composeApp/src/iosMain` | `MainViewController`, the Keychain store; the brand from `Info.plist` |
| `composeApp/src/commonTest`, `jvmTest` | Unit tests (Ktor's `MockEngine`) and Compose UI tests on the JVM |
| `iosApp/` | The Xcode project; `Configuration/Config.xcconfig` holds the defaults |
| `scripts/brand.py`, `scripts/lanes.sh` | Used by the build workflow: the app's values and icon, and the fastlane lanes |

## Sign-in

**Customers**, against `https://customers.dashapp.cloud/api/public/customers/{org}`: `POST code {phone}` sends a code;
`POST verify {phone, code}` answers `{session}`. A new customer gets a 422 on `name`: the app asks for the name and
verifies again. The session is kept in the Android Keystore or iOS Keychain. A build made for one business knows its
organization (`APP_ORG`); one without it asks for the business's code.

**Teams, riders, employees**: email and password at `https://app.dashapp.cloud/api/auth/token`, then `GET /api/session`
lists the organizations with that portal. More than one: tap the name in the header.

A 401 signs out with "Your sign-in has ended".

## Settings and themes

The account menu opens **Settings**, the only signed-in page the app draws itself: light, dark or as the phone is; the
theme; the version; Sign out. The themes are `Look` in `sdui-compose`'s `Theme.kt`: DashApp's own look, and the same look
in Ocean, Forest, Violet, Amber or Graphite. An app with a colour (`APP_COLOR`) has the business's colour too, and
starts with it. The choice stays on the phone, also after signing out.

## Riders

While on duty and open, the app sends the phone's place every 30 seconds. What a rider does at a stop without a network is
kept on the phone, in order, and sent once there is one; the server's answer decides, so a stop is never done twice.

## Updates

At the start the app tells the Mobile Apps portal its version (`hello`). The portal answers with the latest and the
oldest allowed version: older than the oldest, the app asks for the update and does nothing else; older than the latest,
it shows a notice that can be closed.

## Build it yourself

JDK 17 or 21, the Android SDK, and Xcode on a Mac for iOS.

```sh
cd core/platform/mobile
bash gradlew :composeApp:installDebug -PAPP_KIND=food -PAPP_ORG=acme -PAPP_NAME="Acme Kitchen" -PAPP_ID=cloud.acme.food
xcodebuild -project iosApp/iosApp.xcodeproj -scheme iosApp \
  APP_KIND=food APP_ORG=acme APP_NAME="Acme Kitchen" PRODUCT_BUNDLE_IDENTIFIER=cloud.acme.food
```

The values may be environment variables too: `APP_KIND`, `APP_ID`, `APP_NAME`, `APP_ORG`, `APP_CODE` (which app of the
portal it is), `APP_COLOR`, `APP_VERSION_NAME`, `APP_BUILD_NUMBER`.

## Builds and releases

[`.github/workflows/mobile-app.yml`](../../../.github/workflows/mobile-app.yml) checks a change to this folder, and does
the work the Mobile Apps portal starts: build an app and hand the APK, AAB or IPA back, send it to Google Play or App
Store Connect, change how many phones get it, or halt it. Its head says which store keys it needs and where they go. Without
the Android key an app is still made, signed for trying it on a phone.

## Tests

```sh
bash gradlew :composeApp:jvmTest              # unit and Compose UI tests on the JVM
bash gradlew :composeApp:koverVerifyJvm       # coverage gate (85 % of lines outside composables)
bash gradlew :composeApp:detekt
```
