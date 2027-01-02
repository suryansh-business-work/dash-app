# Marketing portal

Campaigns, content, social publishing, audiences, outreach and marketing analytics (marketing.dashapp.cloud, port 9106
in development).

- `portal.json`: the records (20 modules), KPIs, overview widgets, sections and reactions.
- `server/`: the `portal-marketing` crate. The engine plus an extension (`Marketing`) for what the generic pages cannot
  do: sending campaigns and tracking them, public link redirects, audience rules, sequences, coupons, the calendar, approvals, the inbox, mail preferences,
  app pop-ups, customers' notifications and push devices, analytics, the MCP tools and the background jobs.
- `web/`: the portal's pages. The generic ones come from `@dashapp/platform-ui`; the custom sections are in `web/src/`.

## Modules

| Module | What it holds |
| --- | --- |
| `campaigns`, `content` | Campaigns (email and WhatsApp are sent from here, a social one puts its posts on their way; other channels are plans and results kept by hand) and content pieces. |
| `campaign-recipients` | Who got which campaign: one record per person, written by the server. Other portals can bind to its events (below). |
| `channels` | Social accounts (network, handle, followers). |
| `posts` | Social posts: one record per network, written and planned in the post planner (below). Published through the Integrations portal; deliveries come back by reaction. |
| `audiences` | Lists: fixed hand-picked lists, and segments of contacts built from filter groups, live or fixed. |
| `contacts` | Marketing contacts with mail preferences (`optOuts`). Leads from the CRM and website subscribers arrive by reaction. |
| `coupons` | Percentage discount codes with dates, a minimum order, a total and a per-person limit. |
| `links` | Short links (with UTM tags and an optional preview card) and tracked external links. |
| `sequences`, `enrollments`, `tasks` | Outreach sequences of email, WhatsApp, task and wait steps; who is on them; the tasks they make. |
| `approvals` | Approval requests for posts and campaigns. |
| `notifications` | App messages and pop-ups for the organization's own apps and site. A due push notification is written to each customer's inbox. |
| `customer-notifications` | One notification for one customer, with optional buttons and what they pressed; written by the server. |
| `push-devices` | Phones and browsers customers allowed notifications on; written by the server. |
| `inbox` | Comments on the posts of the social accounts (they arrive by themselves), with what AI read in them and how a reply went. |
| `media`, `banners` | Studio: the media library (folders, pictures and PDFs in a `file` field, videos by their `address`) and banners made in the editor (PNG in a `file` field, layout as JSON). |
| `reels` | Reel projects of the reel studio: name, shape, network, caption, status, length, the version number, the timeline as JSON, and the post it went out as (below). |

## Reactions

- `integrations` deliveries update the post they published, also when it is deleted at the network (`removed`). A post that
  is out may carry a note in `error`: what the network left out, or why a deletion did not work.
- `crm.leads` created or updated → a contact; stage moves are recorded for the funnel. Somebody who is a contact already
  (the same email address, or phone number when there is no address) gets no second one: their contact is linked to the lead.
- `website.subscribers` created → a contact, in the same way.
- `integrations.templates` and `integrations.message-rates` → the WhatsApp templates and prices kept here for picking and
  estimates (`_whatsapp_mirror`; the newest word wins).
- `communications.messages` created or updated → the campaign recipient the message belongs to (sent, delivered, read,
  failed, skipped).

## Extension API

Under `/api`. Organization routes (`/o/:org/...`) need a signed-in member; changes need `x-portal-request: 1` from the
portal's own origin. Public routes (`/r/...`, `/p/...`) need no session.

| Route | What it does |
| --- | --- |
| `GET /r/:org/:code` | Short link redirect (303). Counts the click for people, not bots (bots get the preview card). Stores a salted hash of the IP, the country header, platform and referrer; Global Privacy Control and Do Not Track keep only the count when the policy says so. |
| `POST /o/:org/links/new`, `GET links/check` | Create a link (custom or generated code, UTM tags, preview card); check a code. |
| `PUT links/:id` | Change a link in use (name, destination, campaign, on or off); its short address stays. The page also makes its QR code, in the browser. |
| `GET links/:id/stats?days`, `POST links/:id/erase` | Clicks by day, platform, country, referrer; erase a link's clicks. |
| `GET/PUT links/policy`, `POST links/policy/sweep`, `POST links/policy/rotate` | Retention, consent, own and blocked domains; delete old clicks now; rotate the IP salt. |
| `POST audiences/preview`, `GET/POST audiences/:id/members`, `GET audiences/:id/candidates`, `POST audiences/:id/refresh`, `POST audiences/:id/duplicate` | Audience rules preview, members (add and remove on fixed lists), refresh and copy. |
| `POST sequences/check`, `GET sequences/overview`, `POST sequences/run`, `POST sequences/:id/switch`, `POST sequences/:id/enroll` | Check steps, counts per sequence, run now, switch on or off, enroll contacts, a list or a stage/city (with dry run). |
| `POST enrollments/:id/{pause,resume,remove}`, `POST tasks/:id/complete` | Manage an enrollment; finish a task (a sequence waiting on it moves on), or leave it out with `skipped`. |
| `GET campaigns/dashboard?from&to&tz`, `GET/PUT campaigns/settings` | Campaign figures against the days before; the sending rules (quiet hours, speed, how much one person gets, test addresses; managers). |
| `GET campaigns/:id/detail`, `GET/PUT campaigns/:id/people`, `GET campaigns/:id/preview?contact` | Results of one campaign; who it reaches and who not, with the reason, and the choices by hand; the message as one person gets it. |
| `POST campaigns/:id/{test,submit,duplicate,audience}` | Send a test; ask for approval; copy; keep a group of its people as an audience. |
| `POST campaigns/:id/do/{launch,pause,resume,cancel,retry,withdraw}` | Steer a campaign (managers; anyone may withdraw a request for approval). |
| `GET social-campaigns/:id`, `POST social-campaigns/:id/{posts,times}` | A social campaign with its posts, what each still needs and its results; posts of the planner join or leave it; its drafts get their times. Launching and the rest are the routes above. |
| `GET/PUT contact-fields` | The organization's own fields of a contact, for personal messages (managers change). |
| `GET/PUT email-theme`, `POST email-design/preview` | How emails made of blocks look (managers change); such an email as it will be, before it is saved. |
| `GET/POST campaigns/:id/followups`, `POST campaigns/:id/followups/:step/remove` | Steps that run by themselves after a campaign (adding and removing: managers). |
| `GET campaigns/:id/conversions` | The orders, payments and leads the campaign brought, with their amounts. |
| `GET campaign-compare?ids` | Two to five campaigns side by side, with the best at each figure. |
| `GET campaigns/:id/recipients`, `GET campaigns/:id/recipients.csv`, `GET campaign-people/:id/events`, `GET contacts/:id/campaigns` | People by what they did, as a file, one person's story, every campaign of one contact. |
| `GET /p/:org/o/:recipient/:sig`, `GET /p/:org/c/:recipient/:link/:sig` | Signed open picture and click links. A click goes only to a link of that campaign. |
| `GET engagement/summary`, `POST engagement/notify`, `POST engagement/devices/:id/remove`, `GET/POST engagement/app-key` | Figures; notify up to 100 customers; forget a device; the app key (managers; POST makes a new one). |
| `POST /p/:org/devices`, `POST /p/:org/devices/remove`, `GET /p/:org/inbox`, `POST /p/:org/inbox/read`, `POST /p/:org/inbox/:id/act` | For the organization's own apps and sites (CORS, 60 a minute per address), see "Customers' notifications". |
| `POST engagement/reach`, `POST notifications/:id/test` | How many people and devices a push would reach; send one to up to 10 people now, marked as a test. |
| `GET/PUT planner`, `GET planner/times`, `POST planner/guard` | The post planner: settings, goals, best and next free times; stop or start all publishing (managers change). |
| `GET/POST planner/posts`, `GET/PUT planner/posts/:id`, `POST planner/bulk` | Every post with its quality score; write one for several networks; one post in full; change one; change up to 100. |
| `POST planner/posts/:id/do/{publish,draft,approval,take-down,copy,delete}`, `.../by-hand`, `.../posted` | Publish now or again, take back, send for approval, delete at the network, copy, delete the entry; ask somebody to publish it by hand; note that it is out, with its link. |
| `GET planner/posts/:id/insights`, `GET social/accounts/:id/posts/:post/insights` | Everything the network tells about one post, read now (`social.insights` of Integrations): figures, the last 28 days, places, ages, sources, devices, and `notes` with what it does not tell. |
| `POST planner/captions`, `planner/ideas`, `planner/check`, `planner/posts/:id/analysis` | AI: captions per network, content ideas, a quality check, why a post did well or not. |
| `GET planner/quality` | How good the posts are that are not out yet: averages by what AI looks at and by network, and the ones to improve first. |
| `POST media/:id/address`, `GET /p/:org/{media,banners}/:id/:sig/:name` | A signed public address of a picture in the media library or of a banner, so a network can read it. |
| `GET media/library?folder&everywhere&kind&tag&q&page`, `GET media/:id/detail` | The folders with their number of files, and the files of one or of all; one file with its size in pixels and everything that uses it. |
| `POST media/folders`, `media/folders/{move,remove}`, `media/{move,remove}` | Make, rename, move or take away a folder (its files go one level up); move up to 100 files or put them in the bin. |
| `POST media/import` | A picture or PDF from a web address into the library, see "Media library". |
| `POST banners/design` | AI: the words and the look of a banner from a short brief (headline, button, size and style from the lists the organization offers). Nothing is saved; the editor shows the suggestion. |
| `POST profiles/lookup` | A public profile on a network (Instagram, Facebook, Threads, YouTube, LinkedIn, X) read from the public web pages that name it: profile, findings with the pages they come from, sources. Needs a web search in Integrations; cached for a day in `_profile_lookups`; "not found" is never cached. |
| `GET banners/:id/detail` | One banner with the public address of its picture and the posts, links, campaigns and approvals that use it. |
| `POST coupons/check`, `POST coupons/quote`, `POST coupons/redeem`, `GET coupons/:id/usage` | Check and price a code, redeem it once within its limits, usage. |
| `GET calendar?from&to&tz`, `POST calendar/posts/:id/move` | The publishing calendar (posts, content, campaigns, app messages); move a post to a day or by an amount. |
| `POST posts/:id/submit`, `GET approvals/summary`, `POST approvals/:id/decide`, `POST approvals/:id/withdraw` | Send a post for approval; decide (approve, ask for changes, reject; managers); take a request back (whoever asked). |
| `GET/PUT approvals/rules` | Whether members' answers to comments and direct messages wait for a yes (managers change). |
| `GET inbox/summary`, `GET inbox/:id/social`, `POST inbox/:id/{reply,moderate}`, `POST inbox/read`, `POST inbox/bulk` | Inbox counts; one comment with its post and what was done; reply at the network (or in private); hide, show again or delete there (deleting: managers); have AI read new ones; change the status, assignee or flag of up to 100 at once. |
| `GET social/accounts`, `POST social/accounts/:id/sync`, `GET social/accounts/:id/posts` | The connected accounts with figures, what each can do and how its webhooks do; read one now; its newest posts. |
| `GET/PUT social/automation`, `GET/POST social/rules`, `DELETE social/rules/:id`, `GET social/actions?state`, `POST social/actions/:id/decide` | Automatic answers: settings and keyword rules (changes: managers), what waits and went out, send or drop one. |
| `GET chats?view&search&page`, `GET chats/overview`, `GET/POST chats/:id`, `POST chats/:id/{send,draft}`, `POST chats/read-all`, `GET/POST social/replies`, `DELETE social/replies/:id` | Direct messages: list, figures, one chat, change it (read, done, whose, lead, no automatic messages), send, reply options from AI; saved replies. |
| `GET chats/:id/details`, `POST chats/:id/{judge,contact}` | The person of a chat: contact, AI's verdict, links, files and the opens of tracked links; have AI judge it; make or tie a contact and pass the person on as a lead. |
| `GET/POST chats/reviews`, `DELETE chats/reviews/:id`, `GET chats/messages.{csv,txt,json}?from&to&account` | AI's review of the messages of up to three months; the messages as a file. |
| `GET mentions?kind&all&page`, `POST mentions/:id`, `GET/POST hashtags` | Where people name the brand; the top posts of a hashtag. |
| `POST notifications/check` | Check an app message or pop-up before saving. |
| `GET /p/:org/popups?platform&visitor`, `POST /p/:org/popups/:id/seen`, `GET /p/:org/popups/:id/image` | Pop-ups for an app or site, shown once per visitor. The first two are public routes (engine `Extension::public_routes`): any site's browser may call them (CORS, no `x-portal-request`); "seen" is limited to 60 a minute per address, the image to 120. "Seen" and clicks count only for a pop-up that is showing now for that platform and device; any other answers 404. |
| `GET /p/:org/unsubscribe` | The signed preference page linked from every marketing message; changes only on confirm, with undo. |
| `GET/POST do-not-contact`, `POST do-not-contact/:id` | The do-not-contact list; add addresses; change a note, take off or put back. |
| `GET/PUT mail-rules` | The organization's own kinds of email and the legal footer (changes: managers). |
| `POST campaigns/draft` | AI writes the subject, preview text and message of a campaign email; nothing is saved. |
| `POST found-contacts/judge`, `POST found-contacts/:id/written` | AI's fit score and first message for up to ten found people; notes that the caller wrote to one. |
| `GET missing-details`, `POST missing-details/decide` | Email addresses, phone numbers and handles contacts lack and other records of the same person tell; fill them in or leave them out. |
| `POST winback/contacts` | Makes contacts of the customers other portals tell of. |
| `GET/POST social/accounts/:id/pages` | The Pages an account may post as; pick one (managers). |
| `GET preferences/summary?days`, `POST preferences/set`, `GET preferences/link?email` | Opt-outs and returns by category and source; change one by hand (managers); a person's preference link. |
| `GET/POST competitors`, `GET/PUT competitors/:id`, `POST competitors/:id/{remove,figures,refresh,analyse,website}`, `GET/PUT competitor-settings`, `competitor-candidates`, `competitor-suggestions` | Competitors: figures by day, pages a search found, AI's analysis, found businesses to add or dismiss, suggestions to accept, finish or dismiss. |
| `GET/POST web-campaigns`, `GET/PUT web-campaigns/:id`, `POST web-campaigns/:id/{ask,start,pause,stop,copy,remove,test}`, `.../winner/:variant`, `.../versions/:version` | Website campaigns: their figures, versions and the A/B test. Members write and copy drafts and ask for approval; what is or was on the website is for managers. |
| `POST web-visit`, `GET web-issues` | What a visitor would see on a page at a moment on a kind of device, and why the rest stays away (nothing is counted); what to fix: campaigns in each other's way, ones nobody sees, unanswered leads. |
| `GET web-leads?campaign`, `POST web-leads/:id/{done,open,remove}`, `GET/PUT web-safety` | Leads of website forms; the switch that hides every website campaign at once, and whether the script reports. |
| `GET /p/:org/site.js`, `GET /p/:org/web-campaigns`, `POST /p/:org/web-events`, `POST /p/:org/web-leads` | For the organization's website (CORS, limited per address), see "Website campaigns". |
| `GET links/:id/journeys?days`, `POST /p/:org/journeys` | What people did after a click; the website or its server reports a step with the click's id. |
| `GET/POST contests`, `GET/PUT contests/:id`, `GET contests/:id/entries`, `POST contests/:id/entries/:entry/out`, `POST contests/:id/{ask,start,pause,resume,end,cancel,archive,copy,remove}`, `GET/POST contest-templates`, `PUT contest-templates/:id`, `POST contest-templates/:id/remove` | Contests, who takes part, and templates. Members write drafts and ask; opening, pausing, ending and taking somebody out is for managers. |
| `POST contest-results/{publish,ask,given}` | Publish or correct the winners of a contest (`contest:<id>`) or of a finished period of a leaderboard (`board:<board>:<period>`), ask for it, and tick a reward as handed over. |
| `GET/PUT points/plan`, `GET points/history`, `GET points/person?person`, `POST points/give`, `GET points/boards/:board?period` | What earns points, the leaderboards and their rewards (changes: managers); the history; one person; points by hand (managers); a leaderboard of `month`, `year`, `all`, `2026-11` or `2026`. |
| `GET /p/:org/contests`, `GET /p/:org/contests/:id`, `POST /p/:org/contests/:id/{enter,confirm,me,answer}`, `GET /p/:org/boards/:board`, `POST /p/:org/boards/:board/me` | What the public page `/c/:org` uses, limited per address, see "Contests, points and leaderboards". |
| `GET/PUT alerts` | What needs attention, also chats and messages automation left to people, and posts we deleted at a network; PUT notes what the person has seen and which kinds they do not want, mutes it for some hours or switches a sound on. The bell in the header shows the same list on every page. |
| `GET whatsapp/templates`, `GET/PUT whatsapp/price`, `GET/PUT whatsapp/media`, `GET campaigns/:id/cost` | The provider's templates; the organization's own price of a message; the picture, video and document a template header takes when a campaign names none; what a WhatsApp campaign costs, per country code. |
| `GET/POST campaigns/:id/series`, `POST campaigns/:id/series/stop` | Repeat a campaign every few days, weeks or months (changes: managers). |
| `POST sequences/draft` | AI writes one email or direct message of a sequence; nothing is saved (managers). |
| `GET analytics?from&to&networks&tz`, `GET insights`, `GET runs?status&page` | Analytics (overview, funnel, content, social with each account's followers by day, contacts, automation, links), insights for the overview, automation runs. The Automation tab also shows what AI cost (dollars, calls, tokens) in all and by agent and feature; questions to a model without a price in Integrations are counted apart. |
| `GET workload?tz` | For each person and for nobody in particular: open and overdue tasks, approvals to decide, open comments and chats, contacts to get back to. |
| `GET winback?days&called&everyone&q&page`, `GET/POST winback/:id/calls`, `POST winback/audience` | The win-back desk: who was not seen for 1 to 365 days, the log of calls with a person, up to 100 of them onto an audience list. |
| `GET analytics/funnel?from&to&tz&leadType&origin`, `POST links/page` | The funnel of one lead type, one source or both (the Funnel tab has a picker for each, and tables of every lead type and source with their share of customers); the title, text and picture a link's destination shows of itself, read by the server from public https pages only (every address of the host public, no redirect followed blindly, 30 reads a minute), which fills the card of a link. |

## Approvals

Posts, campaigns, website campaigns, contests, winners and (when the rule is on) members' answers to comments and direct messages wait in one
queue. While something waits nobody changes it and no second answer is written. Approving does the work itself: the campaign
launches, the website campaign or contest starts, the winners are published, the answer goes to the network in the name of who wrote it. If that is not possible any
more (the comment is closed, the network's time to answer is over, the dates are past) the request stays open and says why.
Rejecting, asking for changes or taking it back makes a campaign a draft again; an answer is not sent and its writer reads why.

## Campaigns

A campaign of channel `email` or `whatsapp` has an audience (`audiences`), excluded lists and people chosen by hand, a
message with personal fields (`{{first_name|there}}`) and an optional time. Launching locks the message. The job then lists
people as `campaign-recipients`, 500 a pass, leaving out (with the reason) whoever has no address, opted out, is in an
excluded list, shares an address with another person or got too many campaigns lately, and hands messages over at the set
speed outside quiet hours as `tasks`, which Communications sends. Opens loaded by a mail app by itself are noted, not counted.
A campaign that waits for approval is launched by approving it. An email may have 10,000 characters with its tracked links,
and an audience 5,000 contacts.

`marketing.campaign-recipients.created` and `.updated` tell other portals about it. `data.values` has `campaign`,
`campaignName`, `channel`, `contact`, `lead` (the CRM lead's id, when the contact came from one), `email`, `phone`, `status`
(`pending`, `queued`, `sent`, `delivered`, `failed`, `skipped`, `cancelled`), `reason`, `queuedAt`, `sentAt`, `deliveredAt`,
`openedAt`, `clickedAt`, `unsubscribedAt`, `opens` and `clicks`. The first open and the first click send an event; later ones only
raise the counters.

After a campaign, up to 10 steps run once each, when their hours are over and every message is out: the people it reached, who
opened it, did not open it, clicked, or were not reached are put in a sequence, kept as an audience or sent an app
notification. Each run is written to the activity log.

A campaign can repeat. Every time is a copy of it, made at that moment, to whoever is in the audience then, with its own
people and figures; people an earlier time reached can be left out. Nobody new is no failure; three failures in a row end the
series. A WhatsApp message goes out only with a template the provider approved and as many values as it needs, as far as
Integrations told this portal. The cost of a WhatsApp campaign uses the prices of Integrations (the longest fitting country code, then the
newest in force) and the organization's own price for the rest; messages without a price are counted, never guessed.

Links in a message get UTM tags by themselves when the sending rules say so (a tag somebody wrote stays). What an email's
click (or a read WhatsApp message) led to within the attribution days is counted for the campaign: orders
(`ecomm.orders.*`), payments (`finance.payments.*`) and converted leads (`crm.leads.*`), as chosen in the same rules. The
last campaign before it gets it; only what a campaign brought is kept, and a cancelled order is taken off again. Counting
starts with the events after this was switched on.

**Checks before the launch** (`checks.rs`). The preview lists what is broken (an address that is none, a field nobody fills in) and stops the
launch, and what may cost readers (a long subject, no words beside a picture), which only says so.

**Kinds of email and the legal footer** (`mail_rules.rs`, in the sending rules). An organization names up to 12 kinds of its own, like Newsletter or
Events, and a campaign may be of one. Its unsubscribe page then offers to leave only that kind; `_mail_kinds_left` keeps who did, and campaigns
of the kind leave them out. Company, address, contact, privacy notice and website stand under every campaign email.

**Answers.** An email that came in (`communications` tells of it) or a message on WhatsApp or a network from somebody a campaign reached counts as
`replied` for the newest campaign that reached them, ends their sequences that stop on an answer, and is a group of its own among the people.

**Do not contact** (`do_not_contact.rs`, section Audience). One list of email addresses and phone numbers marketing never writes to, each with its
reason, where it came from and its history: added by the team (up to 5,000 at once), unsubscribed, a complaint, mail that came back for good, or
STOP on WhatsApp (START takes it back). Campaigns, sequences and the win-back desk ask it. Who said no themselves is only taken off by an owner or admin.
Integrations passes on only that a mail failed, so a complaint is known by the words of that failure.

**Results** show opens and clicks by day and by hour on the organization's clock, and by device, system, browser and country. The dashboard takes
any dates of at most 366 days.

### Audiences

Next to the fields of a contact a filter may ask for the organization's own fields, whether the person is a customer, when they last bought or
came by, visits, money spent, and when they last got, opened, clicked or answered a campaign (`facts.rs`). There is no filter by distance, age or
gender, unless the organization keeps these as own fields.

### Social campaigns

A campaign of channel `social` is the posts of the planner that name it. They are written with the composer, or taken in as
drafts, and get their times one after the other or from the planner's free posting times. Launching checks every draft
(what its network needs, a time that is not over) and only then puts all of them on their way, at their times or now;
while one is not ready nothing goes out. Posts written later go out with another launch. While the campaign waits for
approval its posts cannot change by any way. Pausing and cancelling turn what did not go out into drafts that keep their
times. It is done when no post is left to go out, and says how many failed; those can go out again. Figures no network gave
stay empty. A campaign of this channel that was never launched here keeps the status somebody gives it.

### Personal fields and emails made of blocks

Next to the usual `{{first_name|there}}` a message can use up to 20 fields of the organization's own, like `{{birthday|soon}}`.
A manager names them in the sending rules; a contact keeps its values in "Own fields", one per line as `birthday: 4 May`. Only
named fields are taken, and a message with an unknown one cannot go out. Sequences do not use them.

An email can be plain text, formatted text, HTML or blocks (title, text, button, picture, picture with text, line, space). The
server makes the email from the blocks when the campaign is saved, as tables with inline styles in the organization's look
(logo, colours, font, last lines), with everything people wrote escaped; it has to stay under 9,000 characters. A change of the look also
reaches campaigns that are planned and were not launched. There is no MJML, and Communications has its own templates.

## Website campaigns

One script tag on the organization's website shows what is live: a bar at the top or the bottom, a pop-up, a corner card, a banner inside a
page, a full page or a seasonal look, by page, device, trigger and time, once a year again if wanted. `Website` in the portal shows the tag. Visitors are told
apart by a salted hash that is forgotten after 180 days; only counters stay. A form asks for consent, then makes a lead and a
contact. A festival that moves takes up to 30 more dates. A visitor can be shown a campaign a set number of times, and no more once they pressed the
button or sent the form; their browser remembers both. The form can ask for a name, a phone number and a message too. The script draws text, never HTML of a campaign.
A banner goes into the element whose id the campaign names (`<div id="dash-banner"></div>`); without that element it does not show. Banners with
places of their own show side by side. A campaign with an end can count down to it. All but the bars take a video, which starts without sound.
A seasonal look can hang up lights, throw confetti once a visit, and swap the pictures marked `data-dash-logo`; who asked their device for
less movement gets none. Versions of a message run side by side until one is picked, by hand.

A form tells the other portals (the CRM makes a lead of it). Only what is needed to answer the person is in the event, not
the words they agreed to:

| Event | Values |
| --- | --- |
| `marketing.website-leads.created` | `{ name, email, phone, message, campaign, campaignName, page }`; `campaign` is the website campaign's id, `page` the path they were on; `name`, `phone` and `message` are empty when the form does not ask for them. |
| `marketing.website-leads.updated` | The same person sent the form of that campaign again: the same id, their latest words. |
| `marketing.website-leads.deleted` | Somebody deleted the lead here: `values` is empty. |

## Contests, points and leaderboards

A contest is a quiz, a poll, a vote, a rating or a prize draw. It goes from draft (through the approval queue when a member
wrote it) to scheduled, live, paused, ended and archived, or is cancelled. Dates open and close it by themselves; after the
end nothing is taken any more. People take part at `/c/<org>/<contest>` (`/c/<org>` lists what is open):

- They give a name and an email address, tick the organization's own consent text, and confirm the address with a code (can be
  switched off; customers signed in to the organization's app need none). One address takes part once and answers each
  question once.
- Others only see the name somebody picked, or initials; never an address.
- The right answers leave the server only for questions a person has answered, when the contest says so.
- Equal points: earlier first, quicker first, or a shared place. A draw keeps its seed, so it can be checked again.
- Winners are published by an owner or admin, or by approving a member's request. A correction needs a reason and is a new
  version; the earlier ones stay.

Points live in a history that is only ever added to: one line for each thing that happened (told twice, it counts once), and
a second line when it is taken back. A balance never goes below the lowest the organization allows. Each organization sets
its boards, its rewards and what counts: paid orders, published reviews, completed bookings, successful payments, converted
leads, contest entries and contest wins, each a fixed number or so many for every full amount, with limits. Months, years
and the limit for a day follow the organization's clock.

It hears `ecomm.orders.*`, `ecomm.reviews.*`, `bookings.bookings.*`, `finance.payments.*`, `crm.leads.*` and `customers.customers.*`, and tells:

| Event | Values |
| --- | --- |
| `marketing.contests.created`, `.updated`, `.deleted` | `{ name, kind, status, startsAt, endsAt }`. |
| `marketing.contest-results.created` | `{ about, name, version, reason, winners: [{ rank, name, email, reward }] }`, also for each correction. |
| `marketing.points.created` | `{ person, name, board, points, balance, source, label }`; `points` is below zero when they are taken back. |
| `marketing.mails.created` | An email Communications sends, with its text hidden there: `{ kind, category, email, subject, body, status: "queued", secret }`; `kind` is `code` (works for 15 minutes) or `winner`, `body` is HTML. |

## Link journeys

The address behind a short link gets the click's id as `dlc`. The website sends it back with `POST /p/:org/journeys`:
`{ "click", "kind": "visit|lead|signup|order", "page", "value" }`. Erasing or sweeping a link's clicks deletes their journeys.

## Competitors

Figures are entered by hand or come from the web searches and AI of the organization (through Integrations and AI); numbers
are counted here, AI only words them. A refresh runs by itself as often as the settings say.

*Check the website* (`competitors/site.rs`, owners and admins, 10 a minute) opens the first page and `/sitemap.xml` once, public
https only, and checks twelve things: title, description, share card, phone view, site map, structured data, one main heading,
language, a next step, prices, news and words for pictures. The own business on the list gets the same checks, so both stand next to
each other. Up to 4,000 characters of the page's words are kept for the AI analysis, which also says how a competitor presents itself,
whom it speaks to, its prices, tone and offers. Posts of a competitor and their likes are not read.

## Agents and found contacts

Rules the server holds: an approval that names a reviewer is decided only by that person (the same name is compared without case); an agent works once at a time (a lock in `_agent_locks`, freed when the run ends or after 15 minutes); "changes requested" on an agent draft keeps it waiting with the note, and editing it opens a new approval; approving an idea picks the content format from the organization's list.

Two pages of the web app, `web/src/Agents.tsx` and `web/src/Found.tsx`, sit on the routes of `server/src/agents.rs` and
`server/src/found.rs` (their shapes and routes are in `web/src/agentApi.ts` and `web/src/foundApi.ts`). Every member
reads both; the pages show no button somebody could not use.

- **Agents** (section `agents`, group Plan; changing anything is for owners and admins): a card for each agent with its goal, what it may do, its days and hour, when it works
  next, its last run and how many drafts wait. Owners and admins make, change and delete agents (a form of React Hook Form and
  Yup, `agentSchema`) and press *Run now*. Under the agents, *What the agents drafted* lists the drafts of one state (waiting,
  approved or left out). An owner or admin can change the words of a draft that still waits (`draftSchema`); nobody decides it
  there: *Decide in Approvals* leads to the approval queue, where each draft is approved or rejected like any other request.
- **Found contacts** (section `found`, group Audience): the review list of businesses, web pages, Instagram profiles (through the web search) and commenters somebody found,
  in tabs (waiting, added, left out) that can be narrowed by source, by who looks after them and by a word. A yes (one
  row or many chosen) makes contacts, optionally on an audience list, with tags, and passes them on as leads; a no leaves them out
  with a reason and keeps them from coming back with the next search; *Give to someone* names who looks after them; *Bring back*
  undoes a no. A row can be edited, and *Look on their website* fills in an email address and a phone number from it, never over
  what a person wrote. Owners and admins start searches, because a search costs money. A decision on many names every one of them
  and says who could not be changed, so one problem does not stop the rest.
  *Judge with AI* (`first_message.rs`, at most ten at once) scores how well each fits what the team looks for and drafts a first message
  and a reminder; it reads the name, city and public text, never an address or number. A person sends them in the network's own app
  and presses *I wrote to them*: a reminder is due after 3 days, another after 7, then no more, and one person writes to 20 people in
  24 hours at most.

## Post planner

A post written for several networks becomes one `posts` record per network, with that network's own text when it has one. The
server holds every way of writing a post (composer, forms, board, workflows, MCP) to the same rules: text length and media
per network, approval when the organization asks for it (members then cannot schedule or publish), and the stop switch:
while publishing is stopped nothing is queued, and scheduled posts wait. Settings per organization: approval, the AI's
voice and quality list with its lowest good score, weekly posting times, labels, hashtag groups and goals per network.
Quality checks and analyses are kept with the post's content mark, so a page can say that a post changed since.
The settings can have a post checked by itself after it was saved in the composer (off at first: it spends AI). The quality report
counts only posts that are not out yet and checks from after their last change.

A post has a `format` (post, carousel, reel, story; empty picks a carousel for several pictures), one `mediaUrl` with more under
it in `mediaUrls` (one address a line) and a `firstComment`. `planner.rs` holds what each network takes (the same table as
`integrations/README.md`); `GET planner` gives it to the form, and nothing goes out, is scheduled or sent for approval
against it. Written for several networks at once, the first comment is left out where there is none (YouTube, stories).

"Delete at the network" (who may publish; not Instagram, which allows it only in its app) makes the post `removing` and
publishes `marketing.post-removals.created` with `{ status: "queued", post: "<posts id>" }`. The delivery or
`integrations.post-removal-answers.created` makes it `removed`, or `published` again with the reason in `error`. It may be
asked again; a deleted post cannot go out again, only its copy.

A post may carry `altText` (what its picture shows) and, on Instagram, up to three `collaborators`. Both are in the values of the
`marketing.posts.*` events for Integrations and in the task of whoever publishes by hand. A label can have a colour
(`labelColors` of the settings), shown as a dot beside its words.

## Media library

`server/src/media/` and `web/src/media/`. A file says its folder as a path (`Brand/Logos`, at most five deep); folders people make are
kept in `_media_folders`, so an empty one stays. "Used in" looks for the file's id or public address in banners, posts, campaigns and links.
The engine stores no videos: one is kept by its https address and played from there (the portal's CSP allows media over https).

An import opens an address a person typed, so it takes https only, without user name, password or port; every address of the host has to
be public, the connection goes to exactly those, and no redirect is followed. At most 10 MB of PNG, JPEG, WebP, GIF or PDF, told by the
bytes and not by what the site says. The address is kept in `cameFrom`.

"Stock photos and videos" searches the stock service connected in Integrations (the reel studio's route) and brings a picked one into the open
folder, with its title as the alt text (a photo is copied, a video is kept by its address). A picture for a post, an email or a chat can also be uploaded where it is asked for: it goes to the library first,
which gives it the public address the network reads.

**Google Drive** (`server/src/media/drive.rs`, `web/src/media/Drive.tsx`, the "Google Drive" section). The Drive is connected in
Integrations (provider `google-drive`); this portal holds no key and asks with `marketing.connection-requests.created` (kinds `drive.*`),
answered by `integrations.connection-answers.created`. The connection's access says what it reaches: `own` only files made through it,
`read` the whole Drive, `manage` the whole Drive and sharing. Members browse (search, kind, folder, shared drive, pages) and take up to 20
pictures and PDFs of at most 8 MB at once into the library, through the same checks as an upload; `cameFrom` keeps the file's Drive address.
Videos stay in the Drive and are kept by a public address. Owners and admins share a file (person, group, domain, anyone with the link;
view, comment, edit) and take a share back; Integrations writes each in its log of changes. "Space and checks" shows the account, the
space used and the checks (connected, can browse, can share, under 90% full); owners count what the Drive holds (at most 5,000 files) by kind,
with the files that are there twice (same checksum and size) and the space their copies take.

## Reel studio

`server/src/reels/` and `web/src/reels/` (section "Reel studio"). A reel is a `reels` record whose `timeline` is JSON: tracks (video, audio, text), clips with
start, length and trim (milliseconds), text overlays, subtitle cues and the voiceover script. Every save, AI plan, AI edit, voice change and restore
keeps a version in `_reel_versions` (50 are kept); going back puts an old one on top as a new version, and a save from a stale `rev` is refused.
A variant is a copy with its own versions, shape and network (`variantOf`). The modules limit is 20, so versions, export jobs and the
mirror of the Uploads library (`_reel_library`) are collections of their own, not modules.

- **Media.** The Uploads library comes in by events (`uploads.files.created|updated|deleted`, https files only); stock photos and videos
  go through the `stock-photos` / `stock-videos` lookups of Integrations; a web address of a picture, video or sound can be added too.
  A picture made by AI comes from a prompt and a shape (the reel's own, square, upright or wide): `POST /reels/{id}/picture` asks
  Integrations for `image.generate` (`made.rs`), keeps the file in `_blobs` (served at `GET /reels/files/{file}` to members) and answers a source to add.
- **Editor.** Tracks and clips are moved and trimmed by dragging or with the arrow keys, cut at the playhead, and changed in an inspector form; the
  preview plays the media with the browser's own video and audio and draws the words and subtitles over it. Undo and redo go between saves.
- **Voice.** The script makes subtitle cues timed to the words a minute (60 to 260). **Read aloud** (`POST /reels/{id}/voice/speak` with a voice,
  a speed from 0.5 to 2 and the `rev`) asks Integrations for `tts.speak` in the script's language, keeps the MP3 in `_blobs`, puts it on the first
  sound track from the start in place of the voice read before, spreads the subtitles over the time it takes, and saves a new version (`voice`).
  Without a speech connection (OpenAI or ElevenLabs) the answer says so; a recording can still be added to the audio track.
- **AI.** `reel-create` plans scenes, words and narration from a prompt (a new reel, or a new version of one); `reel-edit` answers a chat
  message with a list of operations (`add_clip`, `update_clip`, `remove_clip`, `set_aspect`, `set_script`) that is shown as a diff and applied only on
  accept, against the version it was made for.
- **With a key, or with a subscription.** "Make with AI" asks which one makes the reel. *The AI key*: this portal asks the provider connected in
  Integrations (`reel-create`). *Your own AI app*: the person connects Claude or another app that speaks MCP to `https://<this portal>/mcp`, signs in there,
  and asks for the reel in the app; the app writes the plan itself and hands it over with `create_reel_from_plan`, so no key is needed. Pictures made here
  and voices read aloud (`make_reel_picture`, `read_reel_voiceover_aloud`) still go through a provider and its key.
- **Posting it.** Put the address of a finished export (`fileUrl`) in a post. Files of the Uploads library open only for people who are signed in, so when
  the post is queued they get an address the networks can fetch for a week (`post_files.rs`); nobody has to make the file public.
- **Checks.** Length against the network (Instagram, Facebook and YouTube 180, 90 and 180 seconds in 9:16; Threads 300, LinkedIn 600, X 140), a network
  without reels, empty reel, missing media, media shorter than the clip, overlaps, subtitles, and the caption against the network's limit. Errors stop an export.
- **Results.** A reel linked to a `posts` record shows that post's views, likes, comments and shares (kept up to date by the social insight events), the
  reaction rate, and the average of the other linked reels.
- **Export.** Asking for a file (mp4 or webm, 720p or 1080p, the subtitles burnt into the picture or not) stores a job with the timeline as it was
  (`_reel_exports`), tells `marketing.reel-exports.created` (without the timeline), and answers again with the same job while one for that version and
  those settings waits. The reel renderer (`core/platform/workers/reel-render`) hears it, reads the job with its timeline from
  `GET /api/internal/reel-exports/{org}/{job}` (only the platform's own services, with `INTERNAL_TOKEN`; Nginx answers 404 from outside), makes the video
  with FFmpeg, keeps it in Uploads and reports with `reel-render.exports.updated`: `rendering` with a percentage, then `done` with the file's address or
  `failed` with why. This portal applies a report like an update; one that no longer fits its job (cancelled meanwhile) is only logged. A manager or tool can
  still report with `update_reel_export` (`PUT /reels/exports/{job}`: queued, rendering, done with an https file, failed, cancelled), and
  `marketing.reel-exports.updated` tells the rest of every change.

Tools: `list_reels`, `get_reel`, `list_reel_library`, `make_reel_source_from_url`, `check_reel`, `get_reel_results` and `list_reel_exports` read;
`create_reel`, `search_reel_stock` (it can cost money), `update_reel`, `save_reel_timeline`, `duplicate_reel_as_variant`, `restore_reel_version`, `write_reel_voiceover`, `read_reel_voiceover_aloud`, `make_reel_picture`, `create_reel_from_plan`, `create_reel_with_ai`,
`suggest_reel_edit` (AI, nothing saved), `apply_reel_edit`, `export_reel` and `update_reel_export` write.


## Who works on a social account

An account (`channels`) has an owner and a team (emails). While "Only the team" is off, every member works on it. Once it is on, only its owner,
its team and owners and admins of the organization write its posts and inbox messages, reply to or hide its comments, and change the account.
A member of the team does not change who works on it: only its owner or an admin changes the owner, the team or the limit. The rule holds for the
record form, MCP apps and workflows (`before_write`) and for the reply and moderate routes; MCP with the operator's token and reactions of other
portals are not held back.

The profile link of every active account is on its record (`profileUrl`, with `network`), so other portals read it from the `marketing.channels.*`
events; the footer of Marketing's own emails made of blocks lists them (network name, linked) under the closing lines, and the "Social profiles" live block of a Website page or footer shows them.

## Win back

`server/src/winback.rs` and `web/src/Winback.tsx` (section `winback`, group Audience): customers nobody has seen for a while.

- **Who.** Contacts who converted or bought, and the customers the Customers portal tells of (`customers.customers.*`). The same email
  address, or the same last ten digits of a phone number, is the same person. "Also contacts who never bought" shows the other contacts too.
- **Last seen** is the newest of the Customers portal's own date, an order, a booking and a payment. Of the last three only the address and
  the time are kept (`_winback_heard`), for a year and a day. A contact's `lastActivity` counts only when no portal saw them, because our own messages move it.
- **Calls** are lines in `_winback_notes`: how it went, what was said, who wrote it. They stay with a person who becomes a contact.
- **On a list.** Up to 100 picked people go on a list that is not fixed; who is no contact yet becomes one. Left out: who opted out of
  marketing here (also as a contact in the bin), who gets no offers in the Customers portal, and who has no email address or phone number.
  A no to WhatsApp there is kept on the new contact.
- **Contacts of all customers.** One button makes contacts of the customers other portals know, 500 at a time, so audiences can filter them.
- The Customers portal tells of a customer when something about them changes, and does not answer a request for all of them. So a customer
  from before this desk shows up with their next change there.

The campaign dashboard is a board everybody arranges for themselves (`marketing-campaigns` in the engine's layouts). `server/src/workload.rs` counts for its
"Team workload" card.

## Comments, direct messages and mentions

`server/src/social/` and `web/src/social/`. Integrations alone talks to the networks: it reads the accounts (every 15 minutes, or at once
by webhook) and tells what is new in `integrations.social-{accounts,posts,comments,messages,mentions}.*` events. What this portal wants done
there (reply, hide, delete, send, look up, read now) is a `marketing.social-requests.created` event, and the answer comes back as
`integrations.social-answers.created`. An event that comes twice changes nothing: every comment, message and mention has one key.

- **Accounts** join the `channels` records by network and name; followers, posts and the figures of posts that went out from here follow. Ad spend comes as
  `integrations.social-ads.updated` from a Facebook connection with **Read ad spend** (`_social_ads`).
- **The Page.** One sign-in at Facebook or LinkedIn may reach several Pages. An owner or admin picks which one the account posts as
  (`social.pages` and `social.choose-page` of Integrations); that Page is an account of its own from then on.
- **LinkedIn** is read and answered for a company Page. It does not say who wrote a comment, so the comment is from "A LinkedIn member", no
  placeholder is filled with that, and the writer cannot become a found contact.
- **What goes out** is a row in `_social_actions`: waiting for a yes, scheduled, sending, sent, failed, skipped or dropped, with the reason.
  Without an answer within 15 minutes it has failed; what nobody decides within 7 days is dropped.
- **Automatic answers** are off until a manager switches them on and picks the accounts. A keyword rule comes first, then AI. Never answered:
  the account's own comments, what came before the switch, what is older than the limit, what a person took care of, and what holds
  a word left to people. Limits: answers a day per account, hours before the same person gets another, quiet hours (it goes out in the morning).
  Who writes only a stop word gets no automatic message any more. An AI answer with a link, a number or an address always waits for a person.
- **"Comment GUIDE and get the PDF"** is a comment rule with a direct message: `words` (or `any` for every comment),
  `posts` (only under these; network post ids or `posts` record ids), `link` (an https address, in place of `{link}` or after the
  text) and `public` (said under the post once the message is out, and only then). The PDF itself can be a file of the media
  library: its public address is made there and saved as a download. The rule that fits most narrowly answers first. Such a
  message was asked for: no quiet hours, not counted in the day's limit, at most 500 an hour per account (more wait), and one
  per person, rule and post within the hours between two answers. The network takes a private answer only within 7 days of the
  comment, once per comment.
- **Figures.** `GET social/totals` (MCP `get_social_totals`, and on top of the Accounts tab) adds up likes, comments, shares and
  views of every post read, by account, with the newest and most liked posts, and what boosted posts and ads cost in each
  currency. Older posts than the 25 a network hands out keep their last figures.
- **AI in direct messages** (off until switched on) answers what no rule fits, and leaves complaints and what it cannot know to people. The
  settings say when it answers (always, between or outside two hours), how it sounds, its language, what it knows, and a line that says it is
  an assistant, which stands above its first message in a chat. A chat it left to people stays without AI until somebody lets it go on;
  a person can also pause it in one chat. Suggested replies take a language too. One
  **follow-up** goes out when somebody does not answer our message for 1 to 20 hours, once per silence, within the same limits and quiet hours.
  A chat without a message for the days that are set (0: never) closes by itself, unless the person waits for an answer.
- **The person of a chat**: AI gives a score from 0 to 100, mood, need and the contact details they wrote (prompts `chat-judge`, `chat-review`,
  `chat-answer`). The last 12 verdicts stay, and the panel says whether the mood got better or worse. Passed on once as a lead, `marketing.chat-leads.created` has `data.values`: `name`, `email`, `phone`, `company`,
  `city`, `contact`, `network`, `handle`, `need`, `score`, `lead` (`hot`, `warm`, `cold`) and `assignee`.
- **Tracked links in a message**: each address (up to five) becomes a short link made for that chat, so every open belongs to one person.
- **Direct messages** can be answered within 24 hours of the person's last message; with the Human Agent permission of Meta a person
  (never a rule) may for 7 days. Saved replies and rules fill in `{name}`, `{first_name}`, `{handle}` and `{business}`.
  A message is text and one picture (a web address, one from the media library, or an upload); the network adapters in Integrations send no video, sound or document.
- **Hashtags**: Instagram allows 30 different ones per account in 7 days; the portal counts them.

### Followers

`server/src/social/followers.rs` and `web/src/social/Followers.tsx`. Instagram and Facebook do not hand out the list of an account's
followers, so the list is made of everybody who wrote to the account (taken from the chats, each time the list is read) and of follower files
a person brings: the network's own download (JSON with `string_list_data`), a JSON list, a CSV with a username or handle column, or one
handle a line, at most 20,000 people. A file can be the whole list: who was in an earlier file and is not in it is marked as left.
Each person says whether they can be written to now (the 24-hour window of a direct message is open), by hand (the window closed, or they
never wrote), or not at all (do not message, left, the account cannot send), with the reason. A message by hand is written in the network's
app and noted here, so nobody writes again too soon. A message to many is off until a manager switches it on; it goes out one by one with a
pause between two (`bulkGapSeconds`), at most `bulkMax` people, nobody twice within `personGapDays`, and at most `accountDailyLimit` a day
per account. Each waiting message is checked again when it is due, and a manager can stop the rest of a send. Rows: `_social_followers`,
`_social_follower_messages`, `_social_follower_reads`; settings kind `followers`.

## Clicks of links

`marketing.link-clicks.updated` tells that a short link was opened. Clicks are collected: at most one event per link and minute. `data` is
`{ id, title, values, changed: ["clicks"], source: null }` with the link's id and label and these `values`: `code`, `label`, `channel`,
`campaign`, `utmSource`, `utmMedium`, `utmCampaign`, `lastClickAt`, `link` (the link's id again), `clicks` (all so far) and `added` (since the
last event, to add up). An event that is lost is made good by the next one's `clicks`.

## Customers' notifications

`marketing.customer-notifications.created` has `data.values`: `title`, `person` (email), `contact`, `body`, `link`, `actions` (JSON
text: `[{"id","label"}]`, or null), `status` (`sent`, `read`, `acted`), `readAt`, `action`, `actedAt` and `notification`. `.updated`
follows when it is read or answered, with the pressed button in `action`.

An app reads them through the public routes. Its own server signs the customer's address: `signature` is the hex HMAC-SHA256
of `person:<email in lower case>` with the app key. A device may be saved without an email; with one, the signature is
needed. `marketing.push-devices.created`, `.updated` and `.deleted` carry the token for a push sender; this portal does not
call Apple, Google or browser push services itself.

`integrations.push-tokens.expired` drops devices whose token no longer works. On `platform.snapshot.requested` from
Integrations, every device is told again as `marketing.push-devices.updated`.

## MCP tools

Next to the generic tools of every module: `check_campaign_audience`, `preview_campaign_message`, `get_campaign_results`,
`list_campaign_people`, `get_contact_campaigns`, `get_campaign_dashboard`, `get_campaign_settings`, `get_audience_size` and
`get_engagement_summary`, `get_post_planner`, `find_posting_times`, `get_post_detail`, `get_post_quality`, `estimate_push_reach`, `compare_campaigns` and
`list_campaign_followups`, `audit_social_account` (posts, best and weakest, times and followers of an account against the
days before), `monitor_marketing` (what needs attention now), `get_marketing_costs` (money month by month), `list_competitors`, `get_competitor`, `list_competitor_suggestions`, `get_competitor_settings`,
`list_web_campaigns`, `get_web_campaign`, `list_web_leads`, `get_website_safety`, `get_link_journeys`, `list_marketing_alerts`,
`list_whatsapp_templates`, `estimate_campaign_cost`, `get_campaign_series`, `list_campaign_conversions`, `get_whatsapp_default_media`,
`simulate_website_visit`, `list_website_issues`, `list_social_accounts`, `list_account_posts`, `get_post_insights`, `get_social_totals`, `get_comment_context`,
`get_social_automation`, `list_auto_reply_rules`, `list_automatic_answers`, `get_chat_overview`, `list_chats`, `read_chat`, `list_saved_replies`, `list_mentions`, `list_hashtags`, `browse_media_library`, `get_media_file`, `get_banner`, `get_chat_person`, `list_chat_reviews`, `get_approval_rules`, `get_social_campaign`, `list_personal_fields`, `get_email_theme`, `preview_email_design`, `list_inactive_customers` and `get_team_workload` read; `write_captions`, `suggest_content_ideas`, `check_post_quality`, `analyse_post_results`,
`ask_to_publish_by_hand`, `mark_post_published`, `get_media_address`, `remove_campaign_followup`, `set_campaign_people`, `submit_campaign_for_approval`, `submit_web_campaign_for_approval`, `withdraw_approval`, `duplicate_campaign`, `set_social_campaign_posts`, `plan_social_campaign`,
`suggest_banner_design` (AI, nothing saved), `look_up_public_profile` (a web search that costs money, so it writes with a reason), `save_campaign_audience`, `save_competitor`, `record_competitor_figures`, `refresh_competitor`, `analyse_competitor`, `check_competitor_website`, `find_competitors`,
`decide_found_competitor`, `update_competitor_suggestion`, `save_web_campaign`, `handle_web_lead`,
`mark_marketing_alerts_seen`, `sync_social_account`, `read_comments_with_ai`, `update_chat`, `draft_chat_replies`, `save_saved_reply`, `mark_mention`, `look_up_hashtag`, `update_comments`, `judge_chat`, `review_chats`, `make_media_folder`, `move_media_folder`, `move_media_files`, `import_media`, `set_whatsapp_price`, `set_whatsapp_default_media`, `log_customer_call`, `add_inactive_customers_to_audience` and `draft_sequence_step` write with a reason; `send_campaign_test`, `launch_campaign`, `change_campaign_run`,
`update_campaign_settings`, `decide_approval`, `update_approval_rules`, `update_contact_fields`, `update_email_theme`, `send_customer_notification`, `compose_social_post`, `change_social_posts`, `delete_post_at_network`,
`stop_publishing`, `update_post_planner`, `send_push_test`, `add_campaign_followup`, `remove_competitor`, `update_competitor_settings`, `change_web_campaign`,
`pick_web_campaign_version`, `reply_to_comment`, `moderate_comment`, `save_social_automation`, `save_auto_reply_rule`, `remove_auto_reply_rule`, `decide_automatic_answer`,
`send_chat_message`, `remove_saved_reply`, `keep_chat_person`, `remove_chat_review`, `remove_media_folder`, `update_website_safety`, `repeat_campaign` and `stop_campaign_series` also ask for a confirmation.

For who gets mail and how: `list_do_not_contact`, `get_email_kinds_and_footer` and `list_missing_details` read; `add_do_not_contact`,
`change_do_not_contact`, `draft_campaign_email`, `add_customers_as_contacts`, `decide_missing_details`, `update_email_kinds_and_footer` and
`choose_account_page` (after `list_account_pages`) write.

For contests and points: `list_contests`, `get_contest`, `list_contest_entries`, `list_contest_templates`, `get_points_settings`,
`list_points_history`, `get_points_of_person` and `get_leaderboard` read; `save_contest`, `submit_contest_for_approval`,
`submit_contest_results_for_approval`, `mark_contest_reward_given` and `save_contest_template` write with a reason;
`change_contest`, `take_out_contest_entry`, `publish_contest_results`, `delete_contest_template`, `update_points_settings` and
`give_points` also ask for a confirmation.

For followers and the Google Drive: `list_followers`, `list_follower_imports`, `list_follower_messages`, `get_follower_settings`,
`drive_status`, `browse_drive`, `list_drive_shared_drives`, `list_drive_file_sharing` and `count_drive` read; `import_followers`,
`set_follower_do_not_message`, `note_follower_message_by_hand`, `cancel_follower_messages`, `save_follower_settings` and
`import_from_drive` write with a reason; `message_follower`, `message_followers`, `share_drive_file` and `unshare_drive_file` also ask
for a confirmation.

## Background jobs

Every 30 seconds campaigns go on; every minute automatic answers are chosen and sent, new comments are read by AI, other portals hear of clicks on links, and due push notifications are written to customers' inboxes, and due posts move from scheduled to publishing (not while publishing is stopped). Every five minutes, for every organization: steps after campaigns run; campaigns that repeat go out; app messages start and end;
sequences send what is due (each sequence's own quiet hours, on its clock, and daily limit, skipping people who opted
out of marketing); follower counts are snapshotted. Every hour, live audience lists and competitors that are due are refreshed. Every day,
clicks past the retention period are deleted. Each run is written to the activity log.

## Sequence steps and sending

Email and WhatsApp steps become queued `tasks` (channel, recipient, subject, text, unsubscribe link). Communications
turns each into a `messages` record (reaction on `marketing.tasks.created`, kind email or whatsapp, status `queued`),
and this portal's reaction on `communications.messages.updated` sets the task to sent or failed, with `doneAt` and the
error in `note`. `tasks` stays a generic module (people's to-dos live there too), so a member who queues an email
task by hand sends it as well: Marketing members may already send to contacts. A task of kind `social` is work no network allows from
outside, like adding a story to a highlight, with its account, link and steps. `Tasks` shows a person their own open tasks first,
with the post or link each is about, and closes several at once. Task steps make an
open task and wait for it to be finished.

## Tests

- Rust: unit tests next to each calculation (`links.rs`, `coupons.rs`, `sequences.rs`, `audiences.rs`,
  `analytics.rs`, `rules.rs`, `util.rs`, `api_public.rs`, `api_social.rs`, `api_preferences.rs`) and integration
  tests over the engine with the extension in `server/src/tests.rs`, `tests_campaigns.rs`, `tests_engagement.rs`, `tests_planner.rs`, `tests_social_campaigns.rs`, `tests_winback.rs`, `media/tests.rs` and `social/tests.rs` (with `social/tests/people.rs`).
- Web: a vitest file next to every custom page (`npx vitest run --root portals/marketing/web` from `core/platform`).
