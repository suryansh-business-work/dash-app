# Bookings portal

`bookings.dashapp.cloud`: classes, events and appointments for any business that gives people a time or a place: a gym,
a clinic, a studio, a school, a consultant, a venue. The team works in the portal; visitors book on the organization's
own page at `/p/<organization>` without an account.

The server is Rust on `portal-engine` (`server/`), the pages are React (`web/`). What people may choose from (categories,
reasons, payment methods) are option lists each organization changes under Lists.

## Pages

| Section | What |
| --- | --- |
| Today | Who comes, what waits for an answer or a payment, money to give back, events with too few people (how many are missing, the money paid for them that would go back, and how much of their costs the bookings do not pay for), how full the week is |
| Calendar | Appointments, events and days off by day, week and month, for everybody or one person, room or place |
| Bookings | The list, booking for somebody, and one booking: people and tickets, messages, money, history; move, cancel, change |
| Events | The list, the form, and one event: who booked, who waits, opening, changing, copying, closing, calling off, one message to everybody who booked |
| Repeating events | One plan and one rule; dates are added ahead, all of them can be changed or ended together |
| Check-in | A ticket is typed, or read by the camera. Browsers with `BarcodeDetector` (Chrome, Edge, Android) read it themselves; the others (iPhone, Firefox) load a small reader first (`web/src/qrReader.ts`, the package `qr`) |
| Note taker | The online meetings of bookings the note taker joined, with its notes; the same on each booking, where it is sent |
| Services, Team and rooms, Places | The records, who and what a service needs, and opening hours with days that are different |
| Results | What was decided after a meeting: yes or no, by whom and why |
| Booking page and rules | Look, texts, payment, reminders, waiting list, time zone, booking by other systems |
| Waiting list, Interested people, Payments and refunds, Messages, Holidays, Price rules, Cancellation rules, Coupons | Lists of the engine |

The visitor's page (`web/src/public`): services and events, free times, booking with a code sent by email, the waiting
list, news of events, and `/my#<key>` with tickets, paying, moving, cancelling and writing to the team.

## Rules

- **Nothing is given twice.** A booking writes in one MongoDB transaction: it first raises a counter on each person, room
  and event it needs, in a fixed order, and then looks whether they are free. Two people who want the same place meet at
  the counter, and the second one sees what the first one took. Tests send many requests at once to prove it.
- **Times** are kept in UTC and reckoned in the time zone of the place, so 18:00 stays 18:00 when the clocks change. A
  free time is inside the hours of the place and the person (their own, else those of the place, else the common ones),
  not on a holiday, not next to another booking closer than the service wants, and within its first and last moment to book.
- **Prices**: the price of a service, changed by the first price rule that fits (weekday, hours, dates), times people when
  it is per person, minus a coupon, plus the cleaning fee of the service. The fee is added once for a booking, no coupon takes it
  off, and it counts in the total, in what is paid before and in refunds. A booking keeps the price, the fee and the
  cancellation rules it was made with.
- **Costs** of an event are for the team only. The booking page, the phone app and events to other portals never say them.
- **Facilities** of a place (parking, step-free access …) are an option list; the booking page shows them with the place.
- **Payment** is none, at the visit, or before. A place that must be paid before is kept for some minutes and then free again.
- **Kinds of tickets** (`server/src/types.rs`): an event may have up to 20, each with a name, what is in it, a price, a number
  and a switch. One booking has one kind for all its people. The places of the event stay the limit for all kinds together,
  and how many of each are booked is counted on the event (`detail.sold`) under the same guard as `booked`, so the last one
  is never sold twice. The waiting list has one line for each kind. The team may also give away a kind that is off, never
  more than its number. A kind somebody has or waits for cannot be taken away, only switched off. A booking that moves gets
  the same kind at the other event (by id, name, then price); a visitor only when it costs the same. The price of the event is then the lowest of
  the kinds on sale. An event without kinds has one price, as ever.
- **Booked by the hour** (`server/src/lengths.rs`): with `hourly` on, a service has a price for an hour, and visitors choose how
  long, from `leastMinutes` to `mostMinutes` in steps of `stepMinutes`. A booking has the place to itself for that time; the
  places of the service only say how many people fit in. The price is that of the hours (price rules included), times people when it is per
  person. A booking keeps its length when it moves. A WhatsApp flow books the shortest.
- **Closing an event for a while**: "Stop booking" keeps the page and the bookings, refuses new ones and the waiting list, and
  offers no places. The team can still book, and an offer that was made is still good. Opening it offers free places at once.
- **Unlisted events** are in no list, no news and no other dates; their link opens them, in the app too. Any single event may have its own name in
  the link (`/e/launch-party`); links by id keep working, a copy has none, and dates that repeat get theirs one by one.
- **Paying online** (`server/src/online.rs`, the setting `payOnline`, on by default) opens a page of the payment gateway that
  is connected in Integrations. Only what Integrations says counts, never the browser: once the money is there the booking is
  confirmed. The gateway never sees the private key: the visitor comes back to `/my?paid=1`, and the tab they left from
  knows the booking. When no gateway answers, or online payment is off, the organization's own link to pay is left.
- **Money back by itself**: a cancelled booking that was paid there gets what the rules give back through the gateway, no
  matter who cancelled it. So does money the booking does not need: it came after the hold ran out, or it was paid twice. The gateway is asked up to 3
  times, 10 and 20 minutes apart; after that the team gets a message and gives it back another way. While money is on its
  way nobody can give the same money back by hand. A refund made in Finance or at the gateway itself is counted too.
- **Cancelling** by the visitor gives back what the rules say; by the team everything, unless an owner or admin chooses
  another amount. When the team moves a booking, the visitor may leave with all their money.
- **Events** with a least number of people are called off when booking closes with fewer. A place that gets free is
  offered to the first who waits, for some hours, then to the next. Visits are closed two hours after they end.
- **Opening a called-off event again** tells the people its call-off cancelled that it takes place after all, with a link to book again (once; people who cancelled by themselves before are left out). Their old bookings stay cancelled, so they book again.
- **Results**: after a visit an owner, an admin or the person who held it writes down approved or denied with a note. A second
  look changes it, and other portals hear of both.
- **Rules to accept** are read to their end first: the box can be ticked once the text was scrolled through, by mouse, finger
  or keyboard, or after "I have read it to the end" for a screen reader.
- **Link to join**: a booking has its own link, else the one of its service or event. Only who booked and the team see it.
- **Who may what**: members work with bookings and events. A member who wants to give money back asks: the request waits in
  Admin under Approvals, and after a yes the member can give back up to that sum. Giving money back without asking, choosing another refund, calling events off
  and the settings are for owners and admins. The server checks it for each route and each tool.

## What visitors can and cannot learn

The page answers only when an owner opened it. It tells how many places are left, never who booked. An email address is
shown to be somebody's with a code (6 digits, few tries, ten minutes). A booking opens only with the private key in its
message; the database has a hash of it, and the page sends it in the header `x-booking-key`, so it is in no address and no
log. Every public route has a limit per address and per organization (`server/src/public.rs`).

## Routes

For the team, under `/api/o/{org}/bookings`:

| Route | What |
| --- | --- |
| `GET today`, `GET calendar?from&until&resource&place` | The day; up to 62 days |
| `GET, PUT settings` | The booking page and rules (`version` guards against two people saving) |
| `GET, PUT hours/{owner}` | Opening hours of a place, person or room, or `common` |
| `GET, PUT services/{id}/crew`, `GET services/{id}/slots`, `GET services/{id}/lengths` | Who does it; free times (`minutes` for a length); the lengths to choose from, none for a fixed one |
| `POST quote`, `POST book` | The price; a booking for somebody. `ticketType` is the id of a kind of ticket, `minutes` the length of a service booked by the hour |
| `GET, PUT bookings/{id}`, `GET bookings/{id}/tickets` | One booking; its tickets as PDF |
| `POST bookings/{id}/{step}` | `cancel`, `move`, `confirm`, `pay`, `refund`, `say`, `came`, `finish`, `resend`, `ask-refund`, `unask`, `decide` |
| `POST events`, `GET, PUT events/{id}`, `POST events/{id}/{step}` | `publish`, `close-booking`, `open-booking`, `cancel`, `complete`, `copy`, `say` (one message, `text`, to every booking that is not cancelled; the same words again within ten minutes are refused) |
| `POST series`, `GET, PUT series/{id}`, `POST series/{id}/stop` | Repeating events |
| `POST waitlist/{id}/leave`, `POST check-in` | Taking somebody off the list; letting a ticket in |
| `GET, POST bookings/{id}/meetings` | The meetings of a booking with the note taker; sending it (`use`, `language`, `consent`) |
| `GET meetings`, `GET meetings/{id}`, `POST meetings/{id}/actions/{index}` | All of them; one with its notes; ticking an action item (`text`, `done`) |

For visitors, under `/api/public/bookings/{org}`: the page itself, `logo`, `pictures/{id}`, `slots`, `events`,
`events/{id or name in the link}`, `code`, `verify`, `quote`, `book`, `wait`, `follow`, `unfollow`, `offer`, and with the private key `my`,
`my/cancel`, `my/move`, `my/pay` (asks for a page to pay on; `payPage` in the answer has its `status` and `url`), `my/say`, `my/names`, `my/tickets` (PDF), `my/calendar` (ICS). `book` with `news: true` (the tick on the
form of an event) also puts the visitor on the list of people who hear about new events. `quote`, `book` and `wait` take `ticketType`; `slots`, `quote` and `book` take `minutes`; a service lists its `lengths`, an event its `types` with what is `left` of each.

For other systems, under `/api/v1`, with an API key of the Developers portal in `x-api-key` (or as a bearer token):

| Route | Scope | What |
| --- | --- | --- |
| `GET services` | `read` | The services on the booking page, with price, fee, questions, people and rules |
| `GET services/{id}/times?from&days&guests&with` | `read` | Free times, up to 42 days |
| `POST bookings` | `write` | Books: `service`, `start`, `name`, `email`, `accepted: true`, and `guests`, `names`, `phone`, `note`, `answers`, `with`, `minutes` (a service booked by the hour). Needs an `Idempotency-Key` header of 8 to 100 characters; the same key with the same body answers the same booking, with another body 409 |
| `GET bookings/{id}` | `read` | A booking this key made |
| `POST bookings/{id}/cancel` | `write` | Cancels it by the visitor's rules; `note` if there is one |

- It is off until an owner or admin switches it on under Booking page and rules. The booking page itself may stay closed.
- `server/src/partner.rs` asks `GET /api/v1/whoami` of the Developers portal at every call, inside the network
  (`PRIVATE_URL_PATTERN`, else `http://portal-{id}:8080`). So keys are hashed, logged, limited and revoked there, and
  no key is kept here. When it does not answer, the call gets 503.
- A key opens only bookings it made itself. A rotated key is a new key, so it does not see those of the old one.
- The visitor gets the usual messages with the private link; the caller never sees that link or the ticket codes.
- Limits: 300 calls a minute from one address, 30 bookings and cancellations a minute for a key, besides the key's own.

For the phone app, under `/api/public/bookings/{org}/me`, with the header `x-customer-session` (signed in at the Customers
portal). A booking is the customer's when its phone number is the one they proved there, whoever made it:

| Route | What |
| --- | --- |
| `GET me` | Who is signed in, and their bookings |
| `POST me/book` | Books a service (`service`, `start`, `with`, `minutes`) or an event (`event`, `ticketType`) with `guests`, `email`, `note`, `answers`, `accepted`, `attempt`; the answer has the `route` of the booking's screen. The phone is the proven one; the email is only where the confirmation goes |
| `GET me/bookings/{id}`, `GET me/bookings/{id}/tickets.pdf`, `GET me/bookings/{id}/calendar.ics` | One booking; its tickets; the visit for the phone's calendar |
| `POST me/bookings/{id}/cancel`, `POST me/bookings/{id}/move` | By the same rules as on the page |
| `POST me/bookings/{id}/pay` | Asks for a page of the payment gateway; the answer has its `status`, `url` and the `route` of the screen that shows it |
| `POST me/code` | `what` (`wait` or `follow`), `event`, `email`: sends a code to the address and answers the `route` where it is entered. A sign-in proves a phone number only, and the waiting list and news go by email, so the address is proven first, as on the page |
| `POST me/wait`, `POST me/follow` | `event`, `ticket`, `code` (and for the list `guests`, `name`, `ticketType`): puts them on the waiting list with their proven phone number, or sends them news of the event |
| `POST me/wait/{id}/leave` | Takes them off a waiting list. A place that is kept for them is booked with `me/book`, without the link from the email |
| `GET me/screens/{home\|mine\|service/{id}[/{day}]\|hours/{service}/{minutes}[/{day}]\|book/{service}/{start}[/{minutes}]\|event/{id}\|wait/{event}[/{ticket}]\|follow/{event}[/{ticket}]\|booking/{id}\|pay/{booking}\|move/{id}[/{day}]}` | The screens of the app as server-driven UI (`server/src/screens.rs`); `{start}` is in milliseconds. The profile is a screen of the Customers portal |

## Events

Every record tells the other portals when it changes (`bookings.<module>.created`, `.updated`, `.deleted`), as in each portal.

| Event | For |
| --- | --- |
| `bookings.notices.created` (status queued) | Communications sends it by email or WhatsApp. Kinds: `code`, `booked`, `pending`, `moved`, `cancelled`, `payment`, `reminder`, `waitlist`, `interest`, `message` hold a code or a private link and must go out as `secret`; `team` does not. The text of a secret one is in the event only, the record says that it is not kept. |
| `bookings.approval-requests.asked`, `.closed` | Admin: a refund a member asks for, or that needs no answer any more |
| `bookings.outcomes.created`, `.updated` | Whoever works on with the person: the booking, approved or denied |
| `bookings.payment-requests.created` | Integrations: `checkout`, a page to pay a booking on, or `refund`, money back from a payment that was made on such a page |
| `bookings.payments.created` | Finance: `kind` payment or refund, amount, method, reference and whose booking |
| `bookings.booking-answers.created` | AI: the answer to a WhatsApp flow's ask (`ask`, `run`, `kind`): the free times (`slots` with `start` and a `label` like "Mon 4 Jan, 09:30"), or the booking it made (`booking`, `when`, `status`), or `error` |
| `bookings.meeting-requests.created` | AI: send the note taker to a booking's Google Meet |

Private fields (the team's note, the link to join, the costs of an event) are left out of these events.

To send bookings events to a webhook, use Webhooks in the Developers portal; for a message with own words on Slack, by email,
WhatsApp or SMS, use the alert rules of the Support portal. Bookings has neither of its own.

It hears `ai.booking-asks.created` (`server/src/chat.rs`): a WhatsApp flow asks for the free times of a service, named by
its id or its name in any letter case, and then books the one the contact picked. Only an active service on the booking page,
the times the page offers (the next 1 to 30 days, at most 9), and a booking made by the same rules as on the page, booked by
"AI assistant" with the contact's name, number and email. The email gets the usual confirmation with the private link,
which never goes back to the chat. The contact proved their number by writing from it; the email is not proven with a code.

It hears what came of the note taker (`server/src/meetings.rs`): `ai.meeting-requests.answered`, `ai.meetings.created`,
`.updated`, `.deleted` and `ai.meeting-notes.created`. It keeps its own copy, for the whole team and never for visitors. The link,
the time and the name come from the booking. Everybody at one event sits in one meeting, so its notes show on each of its
bookings. The note taker joins only Google Meet. When a booking is moved, the old request stays in the Note Taker: cancel it
there and send it again.

It also hears `integrations.checkouts.updated` (the page to pay on), `integrations.payments.updated` (a payment whose reference is a booking number pays that booking),
`integrations.refunds.updated` (money that went back, or did not),
`admin.approvals.updated` (the answer to a refund somebody asked for),
`communications.messages.updated` (what became of a message), `marketing.coupons.*` and `hr.holidays.*`.

Every five minutes the clock ends holds that ran out, asks again for refunds the gateway did not make, sends reminders, offers free places, calls off events with too few
people, closes visits and events that are over, and adds dates to repeating events.

## MCP tools

Besides the engine's tools for records:

- Read: `bookings_today`, `bookings_calendar`, `find_bookings`, `get_booking`, `free_times`, `quote_booking`, `get_event`,
  `booking_meetings`, `get_booking_meeting`,
  `get_repeating_event`, `get_opening_hours`, `get_service_crew`, `get_booking_settings`.
- Write: `book_for`, `move_booking`, `confirm_booking`, `record_booking_payment`, `message_visitor`, `edit_booking`,
  `finish_booking`, `resend_booking`, `check_in_ticket`, `create_event`, `publish_event`, `close_event_booking`, `complete_event`,
  `copy_event`, `repeat_event`, `stop_repeating_event`, `leave_waitlist`, `set_opening_hours`, `set_service_crew`,
  `ask_booking_refund`, `withdraw_refund_request`, `tick_booking_meeting_action`.
- Write after a confirmation: `cancel_booking`, `record_booking_refund`, `change_event`, `cancel_event`, `message_event`,
  `change_repeating_event`, `save_booking_settings`, `decide_booking_result`, `send_booking_note_taker`.

## Tests

`cargo test -p portal-bookings` needs a MongoDB replica set (`TEST_MONGODB_URI`) and the portal's line in
`catalog/apps.json`. `npx vitest run --coverage` in `web/` covers every page and state.
