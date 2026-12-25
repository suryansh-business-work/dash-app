# Admin portal

`admin.dashapp.cloud`: the people of an organization and its settings. Who is a member, with which role and portals, is
owned by the super-admin: Admin asks for a change, keeps the request, the reason and the history, and marks it done when
the super-admin's event says it is applied. The person's details and custom roles live here.

## Sections

| Group | Section | Kind | What it does |
| --- | --- | --- | --- |
| People | Members | custom (`member-profiles`) | Everyone with role, portals, details, what is missing and what waits; `/members/<email>` is the person's page (details, access, the days they were here in the last year, the health of the account, what they paid, badges, history). Plain members see a short list and can ask for portals. |
| People | Access changes | custom (`member-changes`) | Invites, access changes, suspensions, removals; waiting ones can be taken back. |
| People | Member history | custom (`member-history`) | What changed, who did it and why. Private values only say that they changed. |
| People | Members dashboard | custom | A dot map of the cities (places of Locations with a latitude and a longitude), counts by role, portal and department, and who needs attention. For owners and admins also who joined, left and was active in 7, 30, 90 or 365 days next to the period before, against the targets of the app settings, and the cities. |
| People | Live board | custom | How many people are on now, today and in the last hours and days, by portal and by city; numbers only, never who. For owners and admins, with a TV view and links (`core/platform/README.md`, "Boards"). They can also look at one city or at an earlier day. |
| People | Team chat | custom | Channels and direct messages between the people of the organization, live ("Team chat and calls"). |
| People | Team calls | custom | The audio and video calls one was in, and calling again; a call rings everyone of a conversation. |
| People | Roles and permissions | custom (`roles`) | Roles with a level per portal (none, view, edit, manage), copies of a role, who has it and what changed about it. |
| People | Role history | custom (`role-history`) | Every role that was made, changed or deleted: who, when, why, and what it was before. |
| People | Approvals | custom (`approvals`) | Requests from every portal; anyone can ask and take an own waiting request back; approve or deny (a denial needs a reason). Approving a request for portals also asks for that access. A request from another portal links to its page there. One that names a change of access (HR) makes that change once it is approved, on its day ("Access that another portal asks for"). |
| People | Identity documents | custom | What the organization asks of a person to know who they are, what they sent, the review by hand (approve, reject with a reason, ask again) and the log of every step and every look. Everyone sends their own there. The kinds of document, which are on and how many may be sent in a day are settings of the organization. |
| Organization | Departments, Locations, Policies, Partners | custom, over the module list | Plain records that owners and admins write and everyone reads. Locations nest (`parent`) and have a launch status. Partners have a tab with the people who work for each company, whether they sign in here, and an invitation for those who do not. |
| Organization | Partner onboarding | custom, with Partners | Who applied, sent documents or asked something in the Client portal: the list by kind and state, the review with checks, notes, questions and the decision, the figures, and the settings (the word for a partner, the form, documents, checks, waits). For owners and admins. |
| Organization | Launch waitlist | custom | Who waits for a place to open, per place and city, and one launch email to each of them. |
| Organization | Service areas | custom (`locations`) | The zones and PIN codes each location serves, zones the AI suggests, and a check of one PIN code. |
| Organization | Categories | custom (`categories`) | Three-level tree: super category, category, sub-category, with icons (also one for dark), an image, a gallery and a lock. |
| Membership | Plans, Benefits | custom | Plans and the benefits table that compares them (cells keyed by plan key). |
| Membership | Subscribers | custom (`membership-subscribers`) | Who wants to hear about which plan, and how many per plan. |
| Membership | Badges | custom (`badges`) | What members earn and the rule that gives each; give one by hand, or check the rules now. |
| Membership | Badges given | custom (`badge-awards`) | Who holds which badge and why; take one back with a reason. |
| Email | Email validations | custom | Check an address; dashboard and log of checks. |
| Settings | Branding, App settings | custom | One settings record per organization. Branding has ready themes, nine colours more for light and dark (`tokens`), and pictures for pages, emails and the mobile app. App settings also hold the targets of the members dashboard. |
| Settings | Upload settings | custom | Points to the Uploads portal, which owns and applies the rules. Values saved here before are shown read-only; nothing uses them. |

## API (`server/src/routes.rs`, under `/api/o/{org}/admin`)

Reads need a member of the organization; writes need an owner or admin (or a platform admin), except raising an
approval (and taking it back), asking for portals and changing their own contact details. Roles and their history, people,
approvals, categories, badges given, the three settings modules and email validations are `"writes": "extension"`: the generic
module API refuses to write them, so their rules cannot be skipped. For the other modules it refuses writes of plain members.

| Route | Does |
| --- | --- |
| `POST roles`, `PUT roles/{id}` | `{ values, version?, copy?, reason? }`: name, key, description, status. A new role has no permissions, or those of the role in `copy`; the key never changes and a system role keeps its name. |
| `PUT roles/{id}/permissions` | `{ permissions, version, reason? }`: levels per catalog portal; `none` is dropped; stores the JSON and the count. An admin cannot give more to a role they hold (403). |
| `DELETE roles/{id}?version=&reason=` | Deletes a role; system roles stay (403). Its history stays. |
| `GET roles/{id}/about` | Who has the role and what changed about it; owners and admins only. |
| `GET access?keys=a,b` | The strongest level per portal that these (non-archived) roles give. |
| `POST approvals` (any member) | `{ values }`: raises a request; it starts `pending`, asked by the caller, undecided. |
| `POST approvals/{id}/withdraw` | `{ version }`: takes back an own request that still waits. |
| `POST approvals/{id}/decide` | `{ decision: approve\|deny, notes, version }`. 409 once decided, 403 for your own request, and for one about your own access. |
| `POST approvals/{id}/cancel-access` | `{ reason }`: takes back a change of access that was approved for a later day. 409 once it has begun. |
| `GET/PUT settings/branding`, `GET/PUT settings/app` | The settings record, created on the first save; branding also answers `warnings` about colours that are hard to read; colours, links, formats, time zone, age, portals and targets are checked. |
| `PUT partners/{id}/people` | `{ people: [{ name, email, phone, role }], version }`: who works for a partner, up to 100. The generic module API leaves them as they are. |
| `GET/PUT partner-settings` | Owners and admins: how joining works, with `version`. Applications open only with a consent text. |
| `GET partner-cases?kind=&state=todo\|waiting\|done&q=&page=`, `GET partner-cases/{id}` | Owners and admins: the requests of partners and applicants. |
| `POST partner-cases/{id}` | `{ action: take\|check\|note\|ask\|reply\|close\|approve\|decline, text, key, done, partner, version }`. An application is approved once its required checks are done; it makes a partner, or adds the person to `partner`. Never about oneself or a partner one works for. 409 once decided. |
| `GET partner-cases/figures?days=&tz=` | Applications per day, kind and stage over 7 to 365 days, the median time to a decision, how many were approved, what is late, and today's meetings (`meetings`). The setting `meetings` is a word in the name of the bookings that count; empty counts all. |
| `GET identity/mine`, `POST identity/send`, `POST identity/files`, `POST identity/files/{file}/{n}` | Anyone: what is asked of them, and sending a number and files, in pieces. |
| `GET identity`, `POST identity/ask`, `GET/POST identity/documents/{id}` | Owners and admins: the list (numbers masked), asking people for documents, one document and the decision about it. |
| `POST identity/documents/{id}/number`, `GET identity/files/{file}` | The whole number, or a file. Each look is a line in the log. |
| `GET identity/log`, `GET/PUT identity/settings` | Owners and admins: the log (it and the list take `page`, `pageSize` 10 to 100, and several choices with commas between them); the kinds of document and the limit for a day. |
| `GET waitlist`, `GET waitlist/people?place=&city=&q=&page=`, `POST waitlist/launch`, `POST waitlist/remove` | Owners and admins: the counts, the people, the launch email (once per person and place, never after an unsubscribe) and taking somebody off. |
| `POST categories`, `PUT/DELETE categories/{id}` | Level rules for the parent, unique names among siblings, slug from the name; level and parent are fixed after creation; delete takes the branch. |
| `PUT categories/{id}/lock` | `{ locked, version }`, owners only: a locked category keeps its name and state and cannot be deleted. |
| `PUT locations/{id}/zones` | `{ zones: [{ name, pins }], version }`: a PIN code is in one zone of a location. |
| `POST suggest-zones` | `{ city, state?, country? }`: zones from the AI; saves nothing. |
| `GET service-area?pin=` (any member) | Whether a PIN code is served, and by which location and zone. |
| `GET plan-interest` | Subscribers per plan; each plan's line also has its `id`, how many were `told`, `notReached` and `toTell`. |
| `POST plan-interest/tell` | Owners and admins: `{ plan, subject, text }`: one marketing email to each who waits to hear about the plan and was not told yet (`{{name}}`, `{{plan}}`); once per person and plan, never after an unsubscribe. |
| `GET email-validations/statuses?emails=a,b` | Owners and admins: the status of the latest check of each address (up to 200), for the chip in tables. |
| `PUT members/{email}/places` | `{ places, reason }`: an owner limits an admin to some locations, or lifts the limit with an empty list. |
| `POST badge-awards`, `POST badge-awards/{id}/revoke`, `POST badge-awards/check` | `{ badge, email, reason }` gives one, `{ reason }` takes one back, the last gives what the rules say. |
| `GET badge-awards/progress?email=` | Each badge with whether the person holds it and how far they are; others only for owners and admins. |
| `POST email-validations`, `POST email-validations/{id}/revalidate` | Runs the checks (syntax, MX, SMTP RCPT, catch-all probe, throwaway and role addresses) and logs a record. |
| `GET email-validations/stats?days=` | Totals by verdict, unique addresses, per day, per portal, and failing tests over 7 to 365 days, with the totals of the period before. |
| `GET email-validations/log` | The log by verdict, mode, portal, days and text. |
| `GET members`, `GET members/{email}`, `GET members/{email}/history` | The people, one person and their history. Plain members get short lines about others, and no reasons about themselves. |
| `GET member-stats?days=` | Owners and admins: who joined, left and was active per day over 7 to 365 days, with the totals of the period before, the cities and the targets. Joins come from the "Joined on" date; `undated` says how many have none. |
| `GET members/{email}/activity` | The days of the last year a person was here; their own, or for owners and admins. |
| `GET members/{email}/health` | The health of an account: `{ base, sum, score, band, items }`. Everyone starts with 100. Their own, or for owners and admins. |
| `GET members/{email}/payments` | What the person paid, as Finance told it: `{ currency, paid, refunded, kept, items, total }`, `paid` and `refunded` with `count` and `total`, and a page (`page`, `pageSize`) of payments, the newest first. Their own, or for owners and admins. |
| `POST members/{email}/health`, `PUT members/{email}/health/{id}`, `POST members/{email}/health/{id}/remove` | Owners and admins, never for themselves: `{ points, reason }` gives (1 to 100) or takes (-1 to -100) points or corrects an entry, `{ reason }` takes one back. Nothing is deleted. |
| `GET boards/live` (under `/api/o/{org}`) | The live board. |
| `GET live-figures?city=&date=&tz=` | Owners and admins: the live board for one city (as people wrote it in their profile), an earlier day up to 399 days ago, or both. `{ kpis, charts }`. Hours and portals only for today and yesterday. |
| `PUT members/{email}/profile` | `{ values, version?, reason? }`: own contact details for everyone, work details for owners and admins. |
| `PUT members/{email}/roles` | `{ roles, reason }`: the custom roles someone holds. |
| `POST member-changes`, `POST member-changes/{id}/cancel` | `{ action: invite\|access\|suspend\|restore\|remove, email, name?, role?, portals?, reason }`: asks for a change, or takes one back. |
| `POST access-requests` | `{ portals, reason }`: a plain member asks; it lands in Approvals. |

Without signing in (`server/src/plans.rs`, `locations.rs`, under `/api/p/{org}`, limited per address):

| Route | Does |
| --- | --- |
| `GET plans` | The active plans and the benefits table. |
| `POST plan-subscribers` | `{ email, name?, plan?, channel? }`: waits to hear about a plan; the answer never tells whether the address was known. |
| `GET service-area?pin=` | Whether a PIN code is served. Locations that are only planned are left out. |
| `GET waitlist`, `POST waitlist` | The places one can wait for, and the form of `/waitlist/<organization>`. The answer never tells whether the address was known. |

Own pages, only for the person they are about (everybody else, owners too, gets 403), under `members/{email}` (`code_channels.rs`, `addresses.rs`, `export.rs`, `places.rs`):

| Route | Does |
| --- | --- |
| `GET code-channels`, `PUT code-channels` | Where sign-in codes go (email, WhatsApp, SMS): `{ channel, enabled }`. A number carries codes only after a code proved it, and not any more when it changes. Email is always possible, and the last way cannot be turned off. |
| `POST code-channels/verify` | `{ channel }`: asks Communications for a code to the number, so the person proves it is theirs. The code never passes through Admin; `check.page` is where it is typed. |
| `GET addresses`, `POST addresses`, `PUT addresses/{id}`, `DELETE addresses/{id}`, `POST addresses/{id}/default` | The address book (20 at most; the first is the default): label, receiver, phone, lines, landmark, city, state, postal code, country, pin (`lat`, `lng`) and `placeId`. |
| `GET export` | "Download my data": one JSON file with everything Admin holds about the person (details with the private values, history, access changes, badges, account health, payments, days here, identity documents masked, addresses, sign-in code choices, plans and places they wait for, their team chat messages), what is not included, and which other portals they open. |
| `POST /o/{org}/admin/places/search`, `POST /o/{org}/admin/places/details` | `{ q }` and `{ placeId }`: any member; the places provider is asked of Integrations (`places.search`, `places.details`), and only the fields of an address come back. |

Sign-up, without signing in (`server/src/signup.rs`, `contact.rs`, limited per address). An organization switches it on in its app settings (`openSignup`; `truecallerSignup` for Truecaller). A person ends with one token, once; the sign-in portal checks it against the hash it hears in `admin.contact-proofs.created`:

| Route | Does |
| --- | --- |
| `GET signup` | `{ org, open, whatsapp, truecaller }`: what the sign-up page may offer. |
| `GET signup/available?kind=email\|phone&value=` | `{ available }` and nothing else: never a name or a hint of who has it. |
| `POST signup/code` | `{ phone, website }` (`website` is a trap for bots): asks Communications for a WhatsApp code; the answer is `{ request, secret }`. |
| `POST signup/status`, `POST signup/claim` | `{ request, secret }`: how the code went; once the number is proven, the one token (`{ token, phone, via, name?, email?, minutes }`). A second claim is refused. |
| `POST signup/truecaller` | The data the Truecaller button gives (`platform`: android, ios or web, and what each needs). Integrations checks it (`truecaller.verify`); the answer is the same token. A signed iOS profile is used once. |
| `GET share/{kind}/{id}`, `GET share/{kind}/{id}/page` | The card of a link to a `plan` (by key), a `place` or a `badge`: `{ title, description, image, siteName, url, canonical }`, and a page with Open Graph and Twitter tags that sends a person on to the real page (a place that only opens soon goes to the waitlist). Unknown things get the organization's own card. Only the organization's logo is used as the picture. |

## Access rules (`access.rs`, `roles.rs`)

The pages and the MCP tools go through the same checks: nobody changes their own access, only an owner changes an owner or
makes one, an organization always keeps an owner (changes that wait count), one change per person waits at a time, and
every change needs a reason of 3 to 500 characters.

An admin cannot raise a role they hold (an owner has everything already). Every change of a role writes a line
in Role history, which nobody can edit.

## Admins limited to places (`place.rs`)

An owner may limit an admin to some locations (member page, Access tab, or `set_member_places`). The limit is kept on the profile
(`placeScope`). A limited admin sees and changes only people whose profile names one of those places or a city one is in (members
list and page, history, activity, health, roles, details, changes of access, identity documents and asking for them), reads the
waiting lists of those places and cities, and may look at the live board only for those cities. Whole-organization figures (members
dashboard) are refused to them. Owners and the DashApp team are never limited; nobody lifts their own limit. The limit is told as
`admin.member-places.snapshot` (`{ email, places, cities }`) for other portals; they do not enforce it yet.

## Identity documents (`identity.rs`, `identity/`)

Numbers and files are sealed with `ADMIN_SEAL_KEY` (32 random bytes in base64) in this portal's own collections, and are in no
record, event, list or tool. Without the key nothing can be sent, and the pages say so. No outside service checks them: a
person compares them by hand. Nobody decides about their own, unless nobody else could.

## Events

| Event | Use |
| --- | --- |
| `admin.mails.created` (sent) | An email Admin wants sent: a document is asked for or decided, a place opens. Communications delivers it; `communications.messages.*` (read) says what became of a launch email. |
| `admin.identity-documents.updated` (sent) | `{ person, kind, status }` of a document: never its number or files. |
| `bookings.bookings.*` (read) | When and what a booking is, for today's meetings. Kept until two days after it. |
| `admin.role-readers.snapshot` (sent) | Which members only read in which portal because their strongest role there is View, after a role or a profile's roles changed and to a portal that starts. The engine of every portal enforces it. `managers` names, in the same way, those whose strongest role there is Manage: HR and Legal (`"roleManagers": true` in their `portal.json`) let them run the portal like an owner or admin. Elsewhere Edit and Manage give no more than a member has already. |
| `admin.brand.snapshot` (sent) | The brand of one organization with its pictures, after a save and to a portal that starts. Every portal and the emails show it (`core/platform/README.md`, "An organization's brand"). |
| `admin.otp-requests.created` (sent) | `{ identifier, channel, purpose, returnUrl, userIp }`: asks Communications for a code to a number (a WhatsApp code at sign-up, or to prove a number for sign-in codes). `communications.otp-logs.*` (read, `source` `admin.otp-requests:<id>`) says what became of it. No code is ever kept or seen here. |
| `admin.contact-proofs.created` (sent) | `{ org, phone, via, tokenHash, expiresAt }` with no organization on the event: a number was proved and the person holds a token that opens it for 15 minutes. Only the hash of the token is told. |
| `admin.code-channels.snapshot` (sent) | `{ email, channels }`: the ways a person's sign-in codes may go (email, whatsapp, sms), after a change. |
| `admin.connection-requests.created` (sent), `integrations.connection-answers.created` (read) | What Admin asks of Integrations: `truecaller.verify`, `places.search`, `places.details`. No provider key is kept here. |
| `admin.member-places.snapshot` (sent) | `{ email, places, cities }`: the places an admin is limited to (empty: not limited). |
| `admin.member-changes.created` / `.updated` (sent) | A change of access that waits, or was taken back. |
| `admin.partner-forms.snapshot`, `admin.partner-accounts.snapshot` (sent) | `{ org, values }`, without an organization on the event, so that they stay out of audit logs: how joining works, and a partner with its people. After a change, and when the Client portal or the sign-in portal (`superadmin.partners.requested`) starts. |
| `admin.partner-answers.created` (sent) | `{ case, status, text, partner, by }`: a question, an answer or the decision, for the Client portal. |
| `admin.partner-applications.created` (sent) | `{ application, name, contactName, email, phone, kind, submittedAt }`: an application was sent (the first news of it from the Client portal, told once; documents, services and support requests do not count). Support's alert rule "An application is sent" listens. |
| `admin.partner-joined.created` (sent) | `{ partner, name, contactName, email, phone, kind, application, joinedAt }`: an application was approved. A CRM can mark the lead with that email as won. |
| `client.partner-cases.*` (read) | What came in. Admin keeps its own copy with the checks, notes and decision; from the Client portal only a withdrawal and new lines count. |
| `superadmin.member.upserted` / `.removed` (read) | The access someone really has: settles the waiting change and adds a history line. |
| `finance.payments.*` (read) | A payment that was made, changed, deleted or brought back. `payments.rs` keeps who, how much, how it stands and what went back in `_member_payments`, one line per payment; the latest `occurredAt` counts. Finance does not send old payments again, so the list starts with those made or changed since Admin listens. A refund counts as soon as it is asked for in Finance. |
| `superadmin.member.email-changed` (read) | `{ org, from, to }`: details, custom roles, badges, waiting requests, activity, payments, health points and the people they manage move to the new address; the old one is marked as left. |
| `superadmin.member.seen` (read) | `{ org, email, day }`: someone was here that day. Kept for 400 days in `member_days`, without time, place or device. |
| `<portal>.presence.snapshot` (read) | Who used a portal in the last half minute. Kept as who was where in which half hour, for two days (`presence`); only counts are shown. |
| `legal.appeals.*` (read) | An appeal by a person that quotes the number of a deduction (`P-…`) in its subject, account, remark or message shows with the points; once accepted, they no longer count. |
| `<portal>.approval-requests.asked` (read) | `{ ref, title, requestedBy, type?, summary?, details?, subjectName?, subjectEmail?, dueDate?, link?, access? }`: a request from another portal, once per `ref`. `link` is a path of that portal. `access` is `{ action, email, name?, role?, portals? }`, see below. |
| `<portal>.approval-requests.closed` (read) | `{ ref }`: the portal no longer needs the answer; the request counts as taken back. A change of access that was approved for a later day is dropped. |
| `admin.approvals.updated` (sent) | The decision. `source` is `<portal>:<ref>`, so the portal that asked finds its own request: Bookings (a refund a member may not give) and Support (a yes about a ticket) ask here and act on it. Sent again when its change of access moves on (`accessStatus`, `accessAnswer`). |
| `superadmin.member-change.updated` (read) | `{ id, status: "refused", response }`: the change was refused. |

## Access that another portal asks for

A request of the type `access` can carry `access: { action: invite|access|suspend|restore|remove, email, name, role, portals }`
and a `dueDate`. Once an owner or admin approves it, Admin asks for that change itself, under the name of who approved it and by
the same rules as on the Members page, at the start of that day in the organization's time zone (at once without a day, or when
it has passed). `accessStatus` goes `planned`, `asked`, then `done` or `refused` with the reason in `accessAnswer`; `cancelled` when it
was taken back before. Each step is an `admin.approvals.updated` for the portal that asked, and a line in the person's history.

- Only owners and admins who belong to the organization approve it: not the platform team, and not the operator's MCP key.
- Nobody decides about their own access, gives a role above their own, or touches the last owner.
- All of that holds again on the day. Whoever approved it must still be an owner or admin then.
- `access` that is not clear (an unknown action, no address, a day that is no date) makes an ordinary request: a yes changes nobody.

## Sign-in codes, addresses, sign-up and places

Collections: `_contact_proofs` (numbers proved, gone after a day), `_code_channels`, `_member_addresses`, `_asks` (what was asked of Integrations). The app settings carry the two switches `openSignup` and `truecallerSignup` (off). The "Sign-in codes", "Addresses" and "My data" tabs show on the person's own page only.

What is not built here, because it needs another part: Integrations must allow `admin` to ask `truecaller.verify`, `places.search` and `places.details` and do them; the sign-in portal must make the account from `admin.contact-proofs.created` and send codes by the ways of `admin.code-channels.snapshot`; the public sign-up page, a map for the pin and the data of the other portals in the download are for the UI and those portals.

## Schedule and AI

`admin.access-requests` makes the approved changes of access whose day has come, every ten minutes, and finishes those a restart
interrupted; each is made once.

`admin.badges` gives the badges whose rule is met, every six hours. The AI prompts `admin.zones.system` and
`admin.zones.suggest` can be edited in the AI portal.

## Team chat and calls (`chat.rs`, `calls.rs`)

The people of the organization (members of it; the DashApp team looks in but does not chat) talk under
`/api/o/{org}/admin/chat`:

- **Channels**: public ones everyone sees and joins by writing; private ones only their members see. Whoever is in a channel
  adds people; its maker, an owner or an admin renames it, changes its topic, archives it (nothing new is written then) or
  removes someone. Names are unique in the organization.
- **Direct conversations** between two people, made the first time one writes to the other.
- **Messages** of 1 to 4000 characters: answers to another message, `@email` or `@name-before-the-at` mentions (only of
  people who read the conversation), changes by the writer with every earlier wording kept, taking back by the writer or a
  manager (the place stays, the words, reactions and pin go), eight reactions that toggle, pins of the conversation,
  read marks with unread counts, search (2 characters or more, 100 results, only conversations one reads), and the whole
  conversation as a text file. Pages of 50, older ones with `before`.
- **Files** (`chat_files.rs`): photos, videos, PDFs, office documents, CSV and text, at most 25 MB each and 10 in a message; the
  type is read from the bytes. `POST threads/{id}/files` (multipart, part `file`) keeps one, `POST threads/{id}/messages`
  sends it (`files`: ids; the words may then be empty), `GET files/{id}` reads it and `DELETE files/{id}` takes off one that
  was not sent. The bytes are kept as blobs, not as files of records: only who reads the conversation opens one, and before
  it is sent only who added it. Taking the message back removes its files; the schedule `admin.chat-files` removes every hour
  what nobody sent for a day. Search finds file names, the text export names them.
- **Voice notes**: the browser records the microphone (5 minutes at most) and sends the sound like a file, with `?seconds=`
  and `?peaks=` (up to 100 numbers from 0 to 100) for its length and waveform. WebM, Ogg and MP4 sound are taken.
- **Several at once**: `POST messages/forward { messages, threads, people }` writes up to 50 messages again in up to 10
  conversations (a person: the direct one), with their files and `forwardedFrom`, who wrote them first; every place is
  checked before anything is written. `POST messages/take-back { messages }` takes them all back or, when one is not the
  caller's to take back, none.
- **Delivered and seen**: a page of the conversation carries `marks`, for each other person until when it reached them
  (`gotAt`) and until when they read it (`readAt`); the web shows it under one's own messages as sent, delivered or seen
  (in a channel: by how many). An open Team chat page says `POST received` when something new came; opening the
  conversation says `POST threads/{id}/read`. Both go live to the others as `mark`.
- **Live**: every change goes at once to the pages of the conversation's people as `admin.chat` on the engine's live
  stream, and who is writing (`POST threads/{id}/typing`). Who is here comes from the live board (seen in the last five
  minutes).
- **Status** (`chat_me.rs`): `PUT status { status }` chooses `available`, `busy`, `away` or `offline`; colleagues see it as a
  coloured dot with its word while the person is here. Someone who chose offline looks as if nobody was there, and the others
  are not told that they type; the pages hear that a status changed, not whose.
- **Places**: a message may carry `place { lat, lng, label }` (any point of the earth, a name of 200 characters at most), chosen
  by a search (`places/search`, asked of Integrations) or from where the browser says one is, only when asked for it. It is sent
  once, not followed; the others see its name with a link to a map. It is forwarded, exported and taken back with the message.
- **How chat works for a person** (`chat_me.rs`): `PUT settings { enterSends, textSize: small|normal|large, sounds }`, kept
  with the status and given back with the conversations. A reaction is any one emoji (`chat_emoji.rs`), twenty from one person
  on one message at most.
- **Words** (`web/src/chat/Words.tsx`): text between ``` lines is shown as code, text between ` within a line too, addresses
  as links. `GET link-card?url=` gives the title, description and site of the page behind a link, or `null`
  (`chat_links.rs`). The server reads the page itself: https on a public name whose every address is public
  (`portal_engine::net`), each redirect checked again, five seconds and 256 KB at most, 60 pages a minute per person. No
  picture of the page is loaded. Cards are kept a week, an empty answer an hour.
- **Calls** (`calls.rs`): `POST calls { thread, video }` rings the others (`admin.call` `ring`); calling a
  conversation that already has a call joins it. `join`, `decline`, `leave`; a call nobody takes within a minute is
  missed, declined when everyone it rang said no, ended when the last but one leaves. The browsers talk directly
  (WebRTC): whoever is in a call offers a connection to each one who joins, and `POST calls/{id}/signal { to, kind, data }`
  passes offers, answers and network candidates (64 KB at most) to that one person; sound and picture never pass through
  DashApp. `POST calls/{id}/screen { on }` says who shows their screen (`sharing`): one person at a time, 409 for a second one.
  The screen takes the place of the camera on the same connection, also in an audio call. Which microphone, camera
  and speaker are used is chosen and tried by each person and kept in their browser (`dashapp.call-devices`); a change during a
  call goes through at once. The page says how good the connection to each person is, from the browser's own figures. `CHAT_ICE_SERVERS` (a JSON list of RTCIceServer) names STUN and TURN servers of your own; without it a public
  STUN server is used, so two people behind strict firewalls may not reach each other. Calls are kept 400 days.
- **Recording a call** (`call_records.rs`), the sound only: `POST calls/{id}/recording { action: ask|agree|refuse|stop }`. Nothing
  is recorded until everyone in the call agreed; it waits while somebody joins who did not agree yet, and ends when one refuses,
  when anyone stops it, or when who asked leaves (`recording` of the call: `asking`, `on`, `refused`, `done`). The browser of who
  asked mixes the sound and sends it afterwards (`POST recordings/{id}/file?seconds=&peaks=`, 90 minutes and 25 MB at most); if
  that browser is closed first, the recording is lost. What was said is then written down by the speech service of Integrations
  (`stt.transcribe`, which reads the file at `/api/public/chat/media/{token}`, a link of one hour); without such a connection the
  recording says why, and `POST recordings/{id}/words` tries again. Only the people who agreed hear it
  (`GET recordings/{id}/sound`) and read it (`GET recordings/{id}`), also no manager who was not in the call. Who asked, or an owner
  or admin who is in it, deletes it; who did and when stays. Recordings go with their calls after 400 days
  (`admin.call-recordings`, every hour).

Collections: `_chat_threads`, `_chat_messages`, `_chat_reads`, `_chat_files`, `_chat_people`, `_chat_links`, `_chat_calls`, `_chat_recordings`. AI tools (`chat_tools.rs`, as the
signed-in person, members too): `list_chat_threads`, `read_chat_thread`, `search_chat`, `send_chat_message`,
`create_chat_channel`, `open_direct_chat`, `list_team_calls`.

## MCP tools (`tools.rs`)

Members, their history, details and custom roles, the figures of the members dashboard and the days someone was here; the health of an account with giving, correcting and taking back points; the people of a partner; identity documents (one's own; for owners and admins the list, asking, the decision, the log and the settings, never a number or file); the launch waitlist and its email; requests of partners (list, read, answer, decide, figures) and the settings of joining, without phone numbers and files; access changes, and taking back one that is approved for a later day (need a confirmation); the live board for a city or a day; roles, permissions and their history;
asking for, taking back and deciding approvals; organization settings; categories and their lock; service areas and zones;
interest in plans and telling those who wait for a plan (`tell_plan_subscribers`, needs a confirmation); limiting an admin to places (`set_member_places`, owners); badges (progress, give, revoke); sign-in codes (`get_code_channels`, `set_code_channel`, `verify_code_channel`), one's own addresses (`list_my_addresses`, `save_my_address`, `set_default_address`, `remove_my_address`, which needs a confirmation) and `export_my_data`, all only for the caller; checking an address, the counts and the log. Every tool checks the
caller's role on the server; members only get `list_approvals`, `raise_approval`, `withdraw_approval`, `check_service_area`,
`get_member_activity`, `get_member_health`, `get_member_payments` and `get_badge_progress` of these new ones, with their own data, and the tools of one's own codes, addresses and data.

The rules live in `access.rs`, `access_requests.rs`, `people.rs`, `rbac.rs`, `approvals.rs`, `categories.rs`, `settings.rs`, `email.rs`,
`email_reports.rs`, `roles.rs`, `locations.rs`, `plans.rs`, `awards.rs`, `activity.rs`, `live.rs`, `health.rs`, `payments.rs`, `intake.rs`, `partners.rs`, `identity/`, `waitlist.rs`, `mails.rs`, `chat.rs`, `chat_files.rs`, `chat_me.rs`, `calls.rs`, `contact.rs`, `code_channels.rs`, `signup.rs`, `addresses.rs`, `export.rs`, `share.rs`, `places.rs` and `onboarding/`; `tests.rs` and `tests/` run the routes end to end against MongoDB (`TEST_MONGODB_URI`) with a fake mail verifier.

## Web (`web/src`)

One file per custom page with a `*.test.tsx` next to it; `schemas.ts` holds the form rules (the same messages the
server uses) and `api.ts` the calls. Run the tests with `npx vitest run --root portals/admin/web` from `core/platform`.
