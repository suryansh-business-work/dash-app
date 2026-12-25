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
| Customers' | `inbox`, `inbox/{id}` | Customers | `/api/public/customers/{org}/me/screens/inbox…` |
| Customers' | `/api/public/customers/…` | Customers | the same path |
| Customers' | `help`, `help/…` | Support | `/api/public/support/{org}/me/screens/help…` |
| Customers' | `/api/public/support/…` | Support | the same path |
| `crm` | `notetaker`, `notetaker/{route}` | AI | `/api/o/{org}/notetaker/screens/home`, `…/screens/{route}` |
| `crm` | `/api/o/{org}/notetaker/…`, `/api/o/{org}/assistant/…` | AI | the same path |

`/api/o/{org}/ai/…` stays with the app's own portal: every portal has it, for its own prompts. The token or session goes
only to the app's portal and the others of its kind in this table, never to another host, also not after a redirect.

A customer's top bar has a bell with the number of new messages (`GET /api/public/customers/{org}/me/inbox/count`, asked at
every page, every minute, and when a screen emits `inbox.read`) that opens `inbox`; the account menu has "Help".

## What the app does around the screens

- **Links** (`Links.kt`). `<APP_SCHEME>://order/o1` opens the page `order/o1`, and with `APP_LINK_HOST` so does
  `https://<host>/app/order/o1`. A link only names a page: words, numbers and ids with a `/` between them, never the app's own
  pages; what is behind `?` is dropped. Signed out, the page waits for the sign-in. The files the address must have are in
  [`portals/mobile`](../portals/mobile/README.md). A rider's Android app has only its scheme: a build takes one manifest more.
- **Languages** (`Words.kt`, `Speech.kt`). Every word of the app itself, and what the renderer adds to a screen, is one table in
  English and Hindi; a test fails when a word lacks one. The app speaks the phone's language until the person chooses one, in the
  settings or on the first page of the tour. Every request says it (`Accept-Language`; a phone in another language says that one,
  and the app itself speaks English). A customer's choice is kept at their account too (`GET/PUT …/customers/{org}/me/language`):
  who never chose on a phone gets it from there. What a screen says is up to its server. The two permission questions of an iPhone
  (`Info.plist`) are in English.
- **Tour** (`Tour.kt`). The first start shows three pages before the sign-in (four for riders), once; "Skip" closes them. An app
  somebody is signed in to already never shows it.
- **Share** (`share` of a screen). Opens the phone's share sheet with the text and the full address: a path is completed with the
  portal's address.
- **Offline** (`Offline.kt`). When a request gets no answer a bar says so, until one does. Customers' apps keep the last 12
  screens (`GET …/screens/…` only, at most 60,000 letters each) and show them then. All of it is forgotten at sign-out, when the
  session ends and at every sign-in. The team's apps keep nothing.
- **Screens that keep up** (`Fresh.kt`). A screen without `refresh` of its own loads itself again every 30 seconds, without
  a spinner, but never one with a field, a choice, a chat or the camera. A `list` in it keeps its rows: it loads again when its
  own node changes or on `refreshOn`.
- **Pop-ups** (`Popups.kt`). A customer's app shows the pop-up of the Marketing portal once it opens. Closed on one phone, it
  stays closed on all: the Customers portal gives the customer one name for this (`GET …/me/visitor`), which leads to nobody.
  A button to a link of the app opens the page here. Messages for an audience are not asked for.
- **Report this problem** (`Troubles.kt`). When the server breaks down on a step (500 and up), the message has this button. It
  tells the Mobile Apps portal the method, the path without ids, the status and the screen, like a crash.

## Layout

| Path | What it is |
| --- | --- |
| `composeApp/src/commonMain` | `Config.kt` (kinds, tabs, URLs, the secure store), `Platform.kt` (what a phone gives the app), `Api.kt` (HTTP client and its headers), `CustomerSignIn.kt` (the customer's code steps), `Market.kt` and `MarketScreen.kt` (the restaurants of many businesses), `AppModel.kt` (state of every app), `Crashes.kt` (what broke, until it is sent), `Riding.kt` (a rider's place and what waits for a network), `Links.kt`, `Offline.kt`, `Fresh.kt`, `Popups.kt`, `Troubles.kt`, `Words.kt`, `Speech.kt`, `Tour.kt` (above), `App.kt` (which page is shown, in the chosen theme), `Shell.kt` (the one shell of all kinds: top bar, organization switcher, tabs, `ScreenHost`), `Bell.kt` (new messages of a customer), `SettingsScreen.kt`, `SignInScreens.kt` |
| `composeApp/src/androidMain` | `MainActivity`, the Keystore-encrypted store, `LastWords.kt` (hears a crash); the brand from `BuildConfig` |
| `composeApp/src/rider` | The manifest of rider apps: only they ask where the phone is |
| `composeApp/src/links` | The manifest of apps with an address for links (`APP_LINK_HOST`) |
| `composeApp/src/iosMain` | `MainViewController`, the Keychain store, `LastWords.kt` (hears a crash); the brand from `Info.plist` |
| `composeApp/src/commonTest`, `jvmTest` | Unit tests (Ktor's `MockEngine`) and Compose UI tests on the JVM |
| `iosApp/` | The Xcode project; `Configuration/Config.xcconfig` holds the defaults |
| `scripts/brand.py`, `scripts/lanes.sh` | Used by the build workflow: the app's values and icon, and the fastlane lanes |

## Sign-in

**Customers**, against `https://customers.dashapp.cloud/api/public/customers/{org}`: `POST code {phone}` sends a code;
`POST verify {phone, code}` answers `{session}`. A new customer gets a 422 on `name`: the app asks for the name and
verifies again. The session is kept in the Android Keystore or iOS Keychain. A build made for one business knows its
organization (`APP_ORG`); one without it asks for the business's code.

**The food app of many businesses**: a build of kind `food` without `APP_ORG` starts with a page of restaurants instead
(`Market.kt`, `MarketScreen.kt`; Dine's `GET /api/public/dine-market`), and tells the server that it is `food-market`. A guest
is a customer of each business they order from, so the phone keeps a session for each and going back to one asks nobody.
The first time at another business `POST {org}/hop {from}` makes the session from one they have; where they are a customer
already the server wants a code of that business, which the app asks for by itself. "Other restaurants" in the account menu goes
back to the page; signing out ends every session. The business's code still works, by a link under the list.

**Teams, riders, employees**: email and password at `https://app.dashapp.cloud/api/auth/token`, then `GET /api/session`
lists the organizations with that portal. More than one: tap the name in the header.

A 401 signs out with "Your sign-in has ended".

## Settings and themes

The account menu opens **Settings**, the only signed-in page the app draws itself: the language; light, dark or as the phone is; the
theme; the version; Sign out. The themes are `Look` in `sdui-compose`'s `Theme.kt`: DashApp's own look, and the same look
in Ocean, Forest, Violet, Amber or Graphite. An app with a colour (`APP_COLOR`) has the business's colour too, and
starts with it. The choice stays on the phone, also after signing out.

## Riders

While on duty and open, the app sends the phone's place every 30 seconds. What a rider does at a stop without a network is
kept on the phone, in order, and sent once there is one; the server's answer decides, so a stop is never done twice.

## Push notifications

Not there yet: the apps ask for no permission and have no library for it. An Android app needs Firebase's library and a
`google-services` file for each app, an iPhone app the push capability of its Apple account, and a sender both keys. The other
end is ready: the Customers portal keeps the token a phone hands over (`PUT …/customers/{org}/me/push`) for as long as its sign-in
lasts.

## Updates

At the start the app tells the Mobile Apps portal its version (`hello`). The portal answers with the latest and the
oldest allowed version: older than the oldest, the app asks for the update and does nothing else; older than the latest,
it shows a notice that can be closed.

## Crashes

An error nobody caught, and a screen the server could not make or the app could not read, stay on the phone until the next
start; then the app tells the Mobile Apps portal (`crashes`), and platform admins see them in the Logs portal under
DashApp's own errors. A report has the app's version, organization, the phone's model and system, the kind of error, the
places in the code and the screen's route without ids or what was looked for. Tokens, phone numbers and typed text stay
out: `Clean` in `Crashes.kt` takes out quoted words, addresses, tokens and numbers, and leaves out the whole message of an
error that may repeat what was typed. At most 5 different errors are kept. A crash inside a system library of an iPhone
(a signal, not a Kotlin error) is not caught; Apple's own reports have those.

## Build it yourself

JDK 17 or 21, the Android SDK, and Xcode on a Mac for iOS.

```sh
cd core/platform/mobile
bash gradlew :composeApp:installDebug -PAPP_KIND=food -PAPP_ORG=acme -PAPP_NAME="Acme Kitchen" -PAPP_ID=cloud.acme.food
xcodebuild -project iosApp/iosApp.xcodeproj -scheme iosApp \
  APP_KIND=food APP_ORG=acme APP_NAME="Acme Kitchen" PRODUCT_BUNDLE_IDENTIFIER=cloud.acme.food
```

The values may be environment variables too: `APP_KIND`, `APP_ID`, `APP_NAME`, `APP_ORG`, `APP_CODE` (which app of the
portal it is), `APP_COLOR`, `APP_VERSION_NAME`, `APP_BUILD_NUMBER`, and for links `APP_SCHEME` and `APP_LINK_HOST`. On an iPhone
an address needs `CODE_SIGN_ENTITLEMENTS=Configuration/Links.entitlements` too.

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
