# Fleet portal

`fleet.dashapp.cloud`: deliveries for every other portal, for the team and for apps outside. Jobs have a pickup and one drop
or more; the nearest free rider is asked; customers follow the rider on a page of their own; riders are settled with.

## Modules (`portal.json`)

| Module | Written by | What |
| --- | --- | --- |
| `riders`, `zones`, `fees` | API | The setup. Duty, place, cash and stars of a rider are kept by the portal |
| `jobs`, `stops`, `offers`, `earnings`, `settlements`, `notices` | extension | Only this portal's routes and events change them |

## Rules

- **Jobs** (`server/src/jobs.rs`): `new`, `offered`, `assigned`, `picked-up`, `delivered`; or `failed`, `cancelled`. Another
  portal's record gets one job, however often it asks. A job that failed can go out again.
- **Fee** (`price.rs`): the zone of the last drop (PIN code, also inside the address, or a circle), kilometres by road (1.3
  times the straight line), and the fee rule that fits best. A place outside every zone is refused, except for Dine.
- **Dispatch** (`dispatch.rs`): one offer at a time to the nearest rider who is on duty, was seen in the last 15 minutes, has
  room and drives what the job needs. No answer in time, or no: the next one. A round runs every ten seconds.
- **Riders** (`ride.rs`): pickups before drops, exact cash, and proof: the customer's code (five tries), a photo, a signature or
  nothing. Without a phone number a photo stands in for the code. Doing a finished stop again is fine, so an app can send what
  happened offline. The code is never part of a rider's data. Settling makes a payout in Finance.

## Team API (`/api/o/{org}/fleet/…`, DashApp sign-in)

| Route | Who |
| --- | --- |
| `GET/PUT settings` | read: members; save: owners, admins |
| `GET board` · `GET map` · `POST quote` · `POST jobs` · `GET jobs/{id}` (codes: owners, admins) | members |
| `POST jobs/{id}/{assign, offer, again}` · `POST stops/{id}` | members |
| `POST jobs/{id}/cancel` | members; once the rider has the goods: owners, admins |
| `POST riders/{id}/settle` `{cashIn}` | owners, admins |
| `GET ride` · `POST ride/{duty, place}` · `POST ride/offers/{id}` `{yes}` · `POST ride/stops/{id}` · `…/arrive` | the rider with the signed-in email |

## Riders' phone app (`server/src/screens.rs`)

Server-driven screens (`sdui/README.md`), `GET /api/o/{org}/fleet/screens/{route}`, in Hindi for a phone set to Hindi, refusals
included. The rider is found by the signed-in email; a member who is no rider is told to ask their manager. The buttons call `ride/…` above.

| Route | Shows |
| --- | --- |
| `home` | Duty on or off, earned today, cash in hand, offers, the job going on |
| `jobs` | The rider's own open jobs with their stops |
| `stop/{id}` | Address, map, call, cash to collect and the proof asked for; only while the job is theirs (else 403) |
| `earnings` | What this rider earned and was paid |

## Customers' page (no sign-in)

`/t/{org}/{code}` in the web app reads `GET /api/public/fleet/{org}/track/{code}` and sends `POST …/rate`. It shows no address,
no phone of a customer and no code.

## Events

- Hears `dine.branches.*` (where to pick up) and `dine.orders.*`: an accepted delivery becomes a job (`portal` `dine`, `record`
  the order); cancelled, packed and paid orders are followed.
- Hears `developers.incoming-events.created`, so that an app outside asks with the Developers API: type `delivery.requested`
  with a `reference` and, in `data`, the same body as `POST jobs`; `delivery.cancelled` with the same `reference`. What is
  wrong comes back as a `failed` job with the reason. Webhooks for `fleet.jobs.created` and `fleet.jobs.updated` tell the rest.
- Communications sends `fleet.notices.created`; Finance pays `fleet.settlements.created`; Dine and Customers follow `fleet.jobs.*`.

MCP tools: `fleet_*` (`server/src/tools.rs`), with the same rules.
