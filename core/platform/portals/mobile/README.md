# Mobile Apps portal

`mobile.dashapp.cloud`: the phone apps of a business under its own name and icon. It makes them, sends them to the stores
and knows which phone has which version. Every app is the same code ([`core/platform/mobile`](../../mobile)); a build brings
the name, the icon, the colour, the ids, the organization and the kind (salon, food, laundry, rider…). Pages are screens the
portals' servers send, so most changes need no new build.

The Tech portal keeps apps an organization writes itself (stores, listings, crashes). This portal makes DashApp's own.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `apps` | API, owners and admins | Name, kind, icon, colour, ids of the stores, oldest version that still works. The code phones say hello with, and the number of phones, are kept by the portal |
| `builds`, `releases`, `devices` | extension | Only this portal's routes change them |

## Rules

- **Builds** (`server/src/builds.rs`): one per phone system, numbered per app, one at a time. `queued`, `running`, `built`;
  or `failed`, `cancelled`. The newest ten of an app keep their files. A link to a file works for a week. A build the machine
  never spoke of again fails after four hours.
- **Releases** (`releases.rs`): to testers at once; to everyone only after an owner or admin says yes. On Google Play it goes to
  a part of the people first, then to more, and can be halted. Apple allows that only in App Store Connect. Once everyone can
  have a version it becomes the newest one of the app.
- **Updates**: an app says hello when it starts. Below the oldest version that works it must update; below the newest it may.
  Phones are known by a fingerprint only, and forgotten after 90 days.

**Get the app** (`web/src/GetApp.tsx`) is for everybody who works here, also somebody who may only read: the newest Android
build of each app, as a link and a code to scan, and the app's places in the stores. The team's own apps come first.

## Team API (`/api/o/{org}/mobile/…`, DashApp sign-in)

| Route | Who |
| --- | --- |
| `GET studio` · `POST builds/{id}/link/{apk, aab, ipa}` · `POST releases` | members |
| `POST builds` `{app, platform?, version?}` · `POST builds/{id}/cancel` | owners, admins |
| `POST releases/{id}/decide` `{yes, why}` · `POST releases/{id}/percent` `{percent}` (0 halts) | owners, admins |

## Without a sign-in (`/api/public/mobile/…`)

| Route | Who |
| --- | --- |
| `POST {org}/apps/{code}/hello` `{device, platform, version, language}` | the app |
| `POST {org}/apps/{code}/crashes` `{device, platform, version, model, os, errors: [{name, message, stack, screen, fatal, times}]}` | the app, at the start after something broke |
| `GET {org}/apps/{code}/assetlinks.json`, `…/apple-app-site-association` | the business's own address, for Android and Apple; 404 until the app has all it needs |
| `GET files/{token}` | whoever has the link |
| `GET {org}/work/{builds, releases}/{id}`, `…/icon`, `…/file` · `POST` the same `{status, log, error, runUrl, signed}` · `PUT {org}/work/builds/{id}/files/{kind}` | the machine, header `x-build-key` |

**Crashes.** What ended an app, and screens that did not open, go to the Logs portal as `mobile.screen-errors.created` (`{errors, person,
platform}`, in the organization `platform`) and show there under DashApp's own errors, for platform admins, with the app, its
organization, version, phone and system. A step that failed at the server and that somebody reported ("Report this problem")
comes the same way, as `ActionFailed` with the method and the path without ids. `server/src/crashes.rs` keeps the kind of the error, places in the code and a message
without quoted text, addresses and numbers; a route keeps its words and loses its ids. At most 5 errors a call, 64 KB, 5 calls a
minute from one address and 60 for one organization.

### Links that open an app

Every build has links of its own, `dashapp-<org>-<code>://orders/…`: they open that app and no other. A business with a website
can have `https://` links too, which open the app, or the website on a phone without it. In the app's record it fills in the
address (`linkHost`, such as `shop.acme.in`), the SHA-256 fingerprint of the Android key (`androidCert`) and Apple's team ID
(`iosTeam`), and makes a new build. The address itself must answer, without a redirect and as `application/json`:

| At the business's address | With what |
| --- | --- |
| `/.well-known/assetlinks.json` | `https://mobile.dashapp.cloud/api/public/mobile/{org}/apps/{code}/assetlinks.json` |
| `/.well-known/apple-app-site-association` | `https://mobile.dashapp.cloud/api/public/mobile/{org}/apps/{code}/apple-app-site-association` |

Passed on by its web server, or as a copy. Only links under `/app/` open the app: `https://shop.acme.in/app/orders`. The iPhone
app's ID and profile need Apple's capability "Associated Domains". A rider's Android app opens only links of its own scheme. A
link names a page and nothing else: it never signs anybody in, and the server decides who may see the page.

## The machine

`.github/workflows/mobile-app.yml`, started through the GitHub connection of DashApp's own organization in Integrations. Each
work has a key of its own that ends with it. Server settings:

| Setting | What |
| --- | --- |
| `MOBILE_BUILD_ORG` | The organization whose GitHub connection starts the workflow |
| `MOBILE_BUILD_REPO` | `owner/name` of the repository with the workflow |
| `MOBILE_BUILD_REF` | The branch that is built; `main` when unset |

Without the first two the portal says that making apps is not switched on. The keys of the stores are secrets of the GitHub
environment `mobile` (DashApp's store accounts), or `mobile-<org>` for a business with its own: see the head of the workflow.
