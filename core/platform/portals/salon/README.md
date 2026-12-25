# Salon portal

`salon.dashapp.cloud`: salons and spas with one or many branches. A diary where one visit holds several services by
several people; prices by staff level; bills with packages, memberships, tips and discounts; every client's history; and
commission worked out from what was really paid.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `branches`, `levels`, `staff`, `time-off` | API | Setup: opening hours and days off; staff levels with a price and commission percentage; who works where, when and at what; time away |
| `services`, `rates` | API | Services with price, minutes and clean-up time; a price and time of its own per staff level |
| `clients`, `packages`, `memberships`, `commission-rules` | API | Clients with preferences and allergies; what is sold ahead; who earns what |
| `appointments`, `visits`, `payments`, `client-packages`, `client-memberships`, `commissions`, `notices` | extension | Only this portal's routes change them. A `visits` record is one service of an appointment |

The option list `service-categories` is each organization's own. It links services to skills, packages, memberships and
commission rules.

## Rules

- **Times** (`server/src/diary.rs`). Services follow each other, or run `together` when two people work on a client at
  once. Each needs a person of that branch who does the category, is at work, and is not busy or away; clean-up time
  may run past closing. With nobody named, whoever has the least to do that day gets it. Every booking runs under one
  lock per organization, so an hour is never given twice. A walk-in starts now, also outside working hours.
- **Prices** (`shop.rs`). A rate for the service and level wins; else the service's price changed by the level's percentage.
- **Status**. booked, confirmed, arrived, in-service, then done by the bill; or cancelled, or no-show (only once its time
  has come).
- **Bill** (`till.rs`). A package pays for the services it covers while sessions are left, the one that ends first goes
  first. Else the best membership percentage comes off. A discount (owners and admins) is shared over the services by
  price. Tips are shared among the services. What is not paid stays due and can be paid later.
- **Commission** (`shop.rs`, `commission.rs`). The most precise rule wins: person, then service, then category, then level;
  without one, the level's percentage. It counts what the service really brought: after discounts, and for a package the
  value of one session. Owners and admins work out a period (drafts) and approve it, never their own. A period that
  shares a day with an approved sheet leaves that person out.
- **Packages and memberships** (`plans.rs`) start today, are paid when sold, and end after their last day or session.
- Every 10 minutes: reminders of coming appointments (once each) and plans that ended.

## Team API (`/api/o/{org}/salon/…`, DashApp sign-in)

| Route | Who | |
| --- | --- | --- |
| `GET/PUT settings` | read: members; save: owners, admins | `slotMinutes`, `reminderHours` (0: none), `notifyClients` |
| `GET diary?day=&branch=` | members | `{ day, staff[{id,name,level,hours}], appointments[{…, lines[]}] }` |
| `POST slots` `{branch, day, services[{service, staff?, together?}]}` | members | `{ day, times[{startsAt, endsAt, total, staff[]}] }` |
| `POST appointments` `{client \| newClient, branch, startsAt, services[], walkIn?, notes?}` | members | The appointment page. A new client whose phone is known is found again |
| `GET appointments/{id}` | members | `{ appointment, lines, payments }` |
| `POST appointments/{id}/move` `{startsAt, staff{line: person}}` · `/status` `{status, reason}` | members | |
| `POST appointments/{id}/quote` · `/checkout` `{discount, tip, usePackages, payments[{amount, method}]}` | members (discount: owners, admins) | |
| `POST appointments/{id}/pay` `{amount, method}` | members | What was still due |
| `GET clients/{id}` | members (money spent: owners, admins) | Client, appointments, packages, memberships |
| `POST packages`, `POST memberships` `{client, plan, method}` · `POST …/{id}/cancel` | sell: members; cancel: owners, admins | |
| `POST commissions/run` `{from, until}` · `POST commissions/{id}/approve` | owners, admins | |

Times are RFC 3339, or `2026-12-23 09:30` in the organization's time zone.

## Phone apps

Server-driven screens (`sdui/README.md`): the server sends the page, the app draws it.

What both apps share, choosing branch, services and people, is `server/src/pick.rs`.

**Customers** (`server/src/mine.rs`, `/api/public/salon/{org}/me/…`). The Customers portal signs them in by phone; the app sends
its key in `x-customer-session` (without one: 401). They see and change only appointments of the client with their phone;
anybody else's is 404.

| Route | |
| --- | --- |
| `GET screens/home` · `screens/plans` | Coming appointments, their packages and memberships · what the salon sells |
| `GET screens/book[/{branch}[/{services}[/{day}[/{people}]]]]` | Branch (skipped when only one is open), service, then person, day and time. Several services and the person for each stand with commas between; `anyone` is whoever is free |
| `GET screens/book/{branch}/add/{services}/{people}` | One more service |
| `GET screens/visits` · `screens/visit/{id}` · `screens/visit/{id}/move[/{day}]` | Their appointments; one of them, with what their plans pay; another time for it. After a visit: book the same again, and a review, which the Customers portal keeps (`me/feedback`, `portal` salon, `about` the number) |
| `POST appointments` `{branch, services[{service, staff?}], startsAt, notes?}` | Books (one service by itself: `service`, `staff?`); at most five ahead (counted under the lock) and within 21 days, today included |
| `POST appointments/{id}/move` `{startsAt}` · `/cancel` | Within the same 21 days, while it is booked or confirmed and has not started |

**The team** (`server/src/app.rs`, `/api/o/{org}/salon/…`, DashApp sign-in, members). Somebody whose email is on the team list
sees their own appointments of the day; anybody else, such as the desk, sees everybody's.

| Route | |
| --- | --- |
| `GET screens/home` · `screens/day/{day}` | The day, with the next step of each appointment |
| `GET screens/visit/{id}[/tip/{tip}[/no-packages]]` | Services, notes, next step, the bill (from its day on: packages, membership, tip, how it is paid or pay later), cancel, did not come (once it started) |
| `POST app/visit/{id}/tip` `{tip, usePackages}` | Answers with the `route` of the bill with a tip that was typed |
| `GET screens/walk-in[/{client}[/{branch}[/{services}[/{people}]]]]` | Who came (`new`: name and phone), for what and with whom; `…/{branch}/add/{services}/{people}` for one more service |
| `POST app/walk-in` | Starts it and answers with the `route` of its visit |
| `GET screens/clients` · `app/clients?q=&to=&page=&pageSize=` | Search by name or phone; who came last comes first. A client leads to `{to}/{id}` |
| `GET screens/client/{id}` | Allergies, likes, plans and appointments; no money they spent |
| `GET screens/client/{id}/sell` | Selling them a package or membership |
| `GET screens/earnings` | Commission, tips and approved sheets of the signed-in person only |

## With other portals (events only)

| Event | Portal | Does |
| --- | --- | --- |
| `salon.notices.created` | Communications | Sends the WhatsApp message or email |
| `salon.payments.created` | Finance | A payment |
| `salon.commissions.updated` (approved) | Finance | A payout; Finance paying it marks the sheet paid |
| `salon.clients.created` | CRM | A contact |
| `salon.visits.*` | Bookings | Those hours are busy on the person's booking page |
| `bookings.bookings.*` (confirmed) | here (`online.rs`) | An appointment, when the booked service has the name of a service here (capitals do not matter) and the booking has a phone; the person is found by email, else whoever does it. Moved or cancelled there is moved or cancelled here |

## MCP tools

The `salon_*` tools in `server/src/tools.rs` do what the API does, with the same rights, plus the engine's record tools
for every module.

## Tests

`cargo test -p portal-salon` (needs MongoDB: `TEST_MONGODB_URI`); `node scripts/coverage.mjs salon` from `core/platform`
(web pages, 100 %).
