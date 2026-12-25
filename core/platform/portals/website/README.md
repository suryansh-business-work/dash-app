# Website portal

Runs an organization's websites: sites with their pages, components and collections, the design screen for a page or component, the blog, newsroom and solutions pages, careers (job posts and applications), gigs for freelancers, contact submissions, navigation menus, newsletter subscribers and error pages.

## Modules (portal.json)

| Module | What it holds |
| --- | --- |
| sites | One record per site. Key, domains, collections it publishes (blog, careers, newsletter, case studies, newsroom) and the path of each, header and footer components, SEO and social defaults, JSON-LD, and what search engines may see (`hideFromSearch`, `blockedPaths`). A domain belongs to one site. |
| pages | A site's pages: path (unique per site), kind (page, collection list, collection detail), status, SEO fields, header and footer switches, published version. A collection has one list page and one item page of its own at most; without them it has standard ones. |
| fragments ("Components") | Headers, footers and sections built once and placed on many pages by key (unique per site). |
| entries | Collection entries (blog, careers, newsletter, case studies, newsroom) of a site: slug unique per site and collection, body, cover, tags, SEO, and a time to go live (`publishAt`). |
| posts ("Blog"), press-releases ("Newsroom"), solutions | The organization's own content: rich text (at most 100 000 characters with its formatting), picture, button, SEO, and a time to go live. Blog categories and solution audiences are option lists (Settings, Lists). |
| products | What the organization sells: price in its currency, features, two buttons, page text, SEO. Categories are an option list. |
| offers ("Offers and banners") | Short sections that run between two dates, on one site or on all: badge, text, picture, code, button. `placement` makes a record an offer, a **strip** (one line above the header: text, icon, theme, marquee or pulse, shine, bounce, a link, a terms link, a close button) or a **page banner** (a plain heading with text, or a picture with a phone version, at the top, middle or bottom of chosen pages). `alsoOn` adds more site keys (none: every site), `pages` lists paths (`/blog/*` is everything under /blog; none: every page), `priority` orders banners that meet (higher first). `trackingId` (`TS-…` for a strip, `PB-…` for a page banner) is made by the server and never changes; the kind cannot change either. Banners are not shown by the Offers live block. |
| videos | The video library: an uploaded file (up to 25 MB, played in parts from `/media/{org}/video/{file}.mp4` while the record exists) or a YouTube, Vimeo or file link, an upright one is a `reel`; topics are an option list. |
| images | Pictures for the website, in folders (an option list). Each has a public address, `/media/{org}/{id}`, that stays when the picture is replaced. |
| jobs ("Job posts") | Roles on the careers page, with pay, lists (one item per line), apply-by date, HR contact, SEO and view counters. |
| gigs | Short work for freelancers: category, roles, work dates, city, area, place, budget (for the gig, a day or an hour), people needed and its standing (to review, open, closed, not accepted). Only the gig routes write it. |
| applications | Applications for a job: applicant, job (`ref`), resume link or file, portfolio, cover note and status. |
| career-settings | One record (`default`): HR contact, country, default closing days, what the careers page shows and asks for. |
| submissions ("Contact submissions") | What visitors sent through the site's forms, with attachments, a status, the colleague who answers it, a note for the team, and the answer or date the visitor was given. |
| form-settings | One record (`default`): who is told about a submission, the automatic reply, the newsletter's welcome email, whether files may be attached and whether a small sum is asked. |
| notices ("Emails sent") | The portal's outbox. Communications sends what is `queued`; its answer sets the status here and clears the text, which can hold a personal link. |
| nav-items ("Navigation") | Header and footer links of a site, grouped and ordered. |
| subscribers | Newsletter sign-ups, also from the foot of the shop (`ecomm.newsletter-signups.created`): email (unique), where they signed up (`signupSource`), status. |

## Pages (`web/src/custom.tsx`)

| Section | Page |
| --- | --- |
| sites | Site cards with what each holds, search, settings and delete; a site's workspace (`?site=`, `?tab=`) with pages and components (search, settings, publish, versions, preview links, duplicate, delete; where a component is used), collections, design system (tokens, fonts, stylesheets, base CSS), code (head, body end, CSS, script) with earlier saves, search engines (sitemap, robots.txt, what is left out and why) and domains (the records to set, and whether they are found); the design screen (`?doc=`). |
| blog, newsroom, solutions, products, entries | A list with search, filters, saved views, export and bulk publish, and the writing screen (`?item=new` or `?item=<id>`): text, picture from the library, schedule, SEO, preview. |
| images | The picture library: upload, rename, move between folders, replace, delete. |
| captions | Captions of the videos (`?video=<id>`): write them from a video file through the speech service, a tab per language with its status (ready, being written, failed and why) and who made them (the speech service or a person), a preview player that shows them, the lines (from, to, words) to change, add and remove, read a `.vtt` or `.srt` file, download `.vtt`, delete. |
| error-pages | The 404, 500 and 503 page of each site: create, then design. |
| navigation | Header and footer links per site, picked from its pages or typed, reordered with up and down. |
| partner-pages | Every partner Admin told about with their public page: make one with one click, publish, design, open; settings (site, path, draft or public, whether partners make their own). |
| careers | Job posts with search, filters, paging, totals and delete; the numbers of one post (views and applications by day); the job post editor (`?job=new` or `?job=<id>`) with its picture. |
| applications | Applications with search, filters, paging, totals and delete; one with its resume, a status to move it on and the email about it. |
| career-settings | Careers settings. |
| gigs | The numbers (each opens its list), every gig with filters for status, category and city, close, open again, accept or not, delete; the editor (`?edit=new` or `?edit=<id>`) and one gig with the people who are interested (`?gig=<id>`). |
| freelancers | The directory: search, category, city, free now; show a contact with a reason, block, delete; who looked at contacts. |
| gig-settings | Categories with their roles in order, the public board, whether partners may post, who may look at a contact, the address that hears about news. |
| submissions | Submissions by form and status, searched and exported; one with its attachments, the ticket and lead made from it, who answers it, a note, an answer or a date that goes to the visitor by email, and delete (`?submission=<id>`); the files held back; the settings of the forms. |
| newsletter | Subscriber counts and list with export; add, unsubscribe and subscribe again by hand. |
| banner-results (offers, `paths: banners, consent`) | "Banners": a table of every strip and page banner with its tracking id, sites, an on switch, priority up and down, and for 7, 30, 90, 180 or 400 days the impressions, clicks, link clicks, terms clicks, closes and click rate. "Visitor choices": how many answered the cookie box, accepted all, rejected all, allowed analytics or marketing; each site's cookie box (switch and settings: policy link, cookie domain, message) and the latest choices. |

**Hiding.** Taking a page, post, entry, press release, solution or product off the public site (from Published to anything else) needs `hiddenReason`; the record keeps a line for it, and for putting it back, in `visibilityLog` (who, when, why; the last 40 lines; nobody writes it by hand). Showing it again clears the reason.

The design screen builds a page or component from blocks: heading, paragraph, image, button, list, quote, divider, spacer, video, HTML, a placed component, and the boxes section and columns that hold other blocks. Each block can have its own look (colours from the design system, alignment, spacing, corners, width, hidden on phones or computers). Blocks move by dragging them, with buttons or with Alt and the arrow keys: up, down, right (into the box above) and left (out of it).

Live blocks fill themselves when a visitor opens the page: latest content, open jobs, offers, the plans kept in Admin (`pricing.rs`, from the event `admin.pricing.snapshot`), links to the social accounts kept in Marketing (`profiles.rs`, from `marketing.channels.*`; an account shows from its next change or sync), the video library, a form and, on a collection's own pages, its items, page links and the parts of one item. In the HTML of a page a live block is `<cms-live data-kind="posts" data-options="{&quot;count&quot;:3}"></cms-live>`; `live.rs` holds the kinds and their options, and the MCP tool `list_live_blocks` lists them.

The design screen saves the blocks and the HTML they make, previews them in a sandboxed frame with the site's design system and the live components (scripts never run there), and publishes, unpublishes, shows and restores published versions (into the draft or straight live), and makes preview links. Only owners and admins change a design's script, a page's head code, the site's design system and its code.

## Extension API (`server/`, under `/api/o/{org}`, signed in)

| Area | Routes |
| --- | --- |
| Careers | `GET/POST careers/jobs` (rows with status, applications and HR contact, plus settings), `PUT careers/jobs/{id}`, `DELETE careers/jobs/{id}`, `GET careers/jobs/{id}/stats`, `GET careers/applications/totals`, `POST careers/applications/{id}/status`, `DELETE careers/applications/{id}`, `GET/PUT careers/settings` |
| Gigs | `GET/POST gigs`, `PUT/DELETE gigs/{id}`, `POST gigs/{id}/status` (`{status, note}`), `GET gigs/{id}/interests`, `GET freelancers`, `DELETE freelancers/{id}`, `POST freelancers/{id}/block`, `GET gig-contacts` (the log), `POST gig-contacts` (`{freelancer, gig, reason}`), `GET/PUT gig-setup` |
| Partner pages (`partner_pages/`) | `GET partner-pages`, `POST partner-pages` (`{partner}`: makes the page), `GET/PUT partner-page-setup` (writing: owners and admins) |
| Forms | `GET/PUT forms/settings`, `GET submissions/{id}/held`, `GET/DELETE held/{id}` (files held back, owners and admins) |
| Designs | `GET documents/{pages or fragments}/{id}`, `PUT .../draft` (stale `baseUpdatedAt` answers 409), `POST .../publish`, `POST .../unpublish`, `GET .../versions/{n}`, `POST .../versions/{n}/restore` (`?publish=true` makes it live; the last 30 published versions are kept), `PUT documents/pages/{id}/head` (`{headHtml}`, owners and admins) |
| Preview links | `GET/POST documents/{pages or fragments}/{id}/previews` (`{version?, hours?}`, 1 hour to 30 days; only the answer to `POST` has the `url`, the database keeps a hash), `POST previews/{id}/revoke` |
| Pages | `POST pages/{id}/duplicate` (`{title, path}`, a draft with the same design) |
| Sites | `GET sites-overview` (what each site holds), `GET sites/{id}/component-uses`, `GET sites/{id}/search-engines`, `GET/PUT sites/{id}/design`, `PUT sites/{id}/code`, `POST sites/{id}/revisions/{n}/restore` (owners and admins), `GET sites/{id}/settings-history` (the settings before each change) |
| Live blocks | `POST live-blocks` (`{site?, page?, blocks: [{kind, options}]}`, answers the HTML of each, for the preview) |
| Fonts | `GET fonts`, `POST fonts?name=` (the file itself, at most 250 KB), `DELETE fonts/{id}` (owners and admins) |
| Navigation | `POST navigation/reorder` (`{ids}`) |
| Domains | `GET sites/{id}/domains`, `POST sites/{id}/domains/check` (looks DNS up now) |
| Audience (`audience.rs`) | `PUT submissions/{id}` (`{values: {status, assignee, note}, version}`; what the visitor sent stays), `DELETE submissions/{id}`, `POST submissions/{id}/reply` (`replies.rs`: `{text, date, time, version}`, a text or a date is needed; kept on the submission and emailed to the visitor; a second answer takes its place, a stale version answers 409; spam is not answered), `GET submissions/{id}/links` (the ticket and the lead other portals made from it), `POST subscribers` (`{email, name}`), `POST subscribers/{id}/status` (`{subscribed, version}`). Applications, submissions and subscribers are written only by these routes and the public forms. |
| Banners (`banners.rs`) | `GET banners?days=` (7 to 400; strips first, then by priority), `POST banners/{id}/enabled` (`{enabled}`), `POST banners/{id}/priority` (`{priority}`, 0 to 9999). Creating and editing go through the Offers and banners module, where `guards.rs` applies the banner rules. |
| Cookie box (`consent.rs`) | `GET consent?days=` (totals, each site's setting, the latest 20 choices with the visitor id cut to 8 characters), `PUT consent/sites/{id}` (`{enabled, policyUrl, cookieDomain, message}`) |

## Roles

Owners and admins do everything, including a site's design script, head code and code. Everyone else is a member who only opens what an owner or admin gives them in "Who may do what" (account menu). Every page of this portal can be given on its own (each custom page names its routes in `portal.json`, `paths`), so:

- **Content manager**: Blog, Newsroom, Solutions, Products, Offers, Videos and Images (add Collection entries and Sites if they also write collection items).
- **Designer**: Sites, Pages, Components, Error pages, Navigation and Partner pages.
- **Careers colleague**: Job posts, Applications and Settings under Careers.
- **Support colleague**: Contact submissions, Newsletter and Form settings.
- **Gigs colleague**: Gigs, Freelancers and Gig settings.
- **Viewer**: "Only read": every page opens and nothing can be changed, over the screens, MCP and workflows alike.

A page lists records of another module only when that module has a page of theirs (the Entries page and Navigation show the sites list when Sites is given too). `tests_roles.rs` holds each of these.

## Rules on every write (`guards.rs`)

They hold for the module API, imports, MCP and workflows alike: a domain belongs to one site; a site that still holds pages, components, entries or links stays; collections have their own paths; a component in use is not deleted, nor does its key change; a page or component goes live only with a published design; content gets its web address from its title and its publish date by itself, is scheduled only for a time ahead, and holds no scripts or frames; code put on every page and base CSS are refused, with the line, when a brace, comment, script or style never ends; a person applies once for a job; a submission is given only to a colleague who can open the portal.

Every minute `website.publish-due` publishes the content whose `publishAt` has come.

## MCP tools (`tools.rs`)

Besides the record tools of every module: `website_overview`, `site_search_engines`, `list_component_uses`, `get_design`, `save_design`, `publish_design`, `unpublish_design`, `restore_design_version`, `create_preview_link`, `list_preview_links`, `revoke_preview_link`, `duplicate_page`, `reorder_navigation`, `render_page`, `list_live_blocks`, `site_settings_history`, `running_offers`, `list_fonts`, `delete_font`, `save_job`, `delete_job`, `job_stats`, `application_totals`, `set_application_status`, `delete_application`, `answer_submission`, `reply_to_submission`, `list_partner_pages`, `make_partner_page`, `get_partner_page_setup`, `save_partner_page_setup`, `delete_submission`, `add_subscriber`, `set_subscribed`, `get_form_settings`, `save_form_settings`, `list_held_files`, `list_site_domains`, `check_site_domains`, `list_submission_links`, `list_gigs`, `save_gig`, `set_gig_status`, `delete_gig`, `list_gig_interests`, `find_freelancers`, `show_gig_contact`, `list_contact_views`, `block_freelancer`, `get_gig_setup`, `save_gig_setup`, `list_video_captions`, `make_video_captions`, `save_video_captions`, `delete_video_captions`, `list_banners`, `create_banner`, `update_banner`, `set_banner_enabled`, `set_banner_priority`, `delete_banner`, `consent_summary`, `set_site_consent`. They follow the same rules and roles as the pages; saving, publishing, unpublishing, restoring and deleting ask for confirmation.

## Public API (under `/api/public/o/{org}`, no sign-in)

`GET jobs`, `GET jobs/{slug}`, `POST jobs/{slug}/view`, `POST jobs/{slug}/apply`, `POST newsletter`, `POST newsletter/unsubscribe`, `GET/POST newsletter/u/{token}` (the link in the welcome email: a page with one button), `POST contact`, `GET challenge`, `POST files`, `POST files/{upload}/{part}`, `GET offers?site=`, `GET videos?site=` (each with its ready `captions`: language, label, `vtt` address), `GET videos/{id}/captions/{language}.vtt` or `.json` (the ready captions of a published video), `GET sites/{key}/page?path=` (the published page, a collection's list or one of its items, with its header, footer, components and the site's design, live blocks filled in; `page` and `category` are for lists; a missing path answers the site's `/404` page with status 404), `GET sites/{key}/html?path=` (the same as a whole HTML document), `GET sites/{key}/navigation`, `GET content/{blog, newsroom, solutions or products}` and `GET content/{kind}/{slug}`, `GET sites/{key}/collections/{collection}` and `.../{slug}` (lists take `q`, `category`, `tag`, `page`, `pageSize`), `GET sites/{key}/sitemap.xml`, `GET sites/{key}/robots.txt`, `GET preview/{token}` (a whole page, never indexed). The site serves the sitemap and robots.txt at its own address from these.

**Banners and the cookie box (`banners.rs`, `consent.rs`, with `banners.js`, `consent.js` and their CSS).** The page renderer puts the strips above the header and the page banners where they were placed, on the pages they name. Counting is public: `POST banners/{id}/count` (`{event: impression, click, link, terms or close, analytics}`; 404 for a banner that is not on, 422 for another event; 120 a minute per client address, 20 000 a minute per organization). Nothing is kept unless `analytics` is true; what is kept is a counter per banner and day (`_banner_days`, 400 days), no person and no address. `POST consent` (`{site, id, choice: accept-all, reject-all or custom, analytics, marketing}`, 20 a minute) keeps one line per answer in `_consents` (3 years): a random id from the visitor's cookie, the choice and the time; no address, browser or page. A site shows the cookie box only when its `consentBanner` is on (off by default). The visitor's answer is the cookie `cms_consent` (`v1.a<0|1>.m<0|1>.<id>`, one year, set for the cookie domain if the site names one) and the event `cms-consent` on the document. A script that must wait for it is written `<script type="text/plain" data-consent="analytics">` (or `marketing`) and starts after the visitor allows it; when something allowed is withdrawn the page reloads, because a script that ran cannot be taken back. Banners count only when the cookie allows analytics, so a site that does not use the cookie box counts nothing unless something else writes `cms_consent`.

**A site on its own domain (`domains.rs`).** A site's domain is served at `/site/...` by the request's `Host` once its owner proved it: a TXT record `_dashapp-site.<domain>` with the text the Domains tab shows, and an A record to this server. Proven domains are looked at again every 6 hours; one that moved away or was proven for another site stops, and DNS that does not answer changes nothing. Names under the platform's own domain are never served. The web server in front passes every address of an unknown host to `/site` with its `Host`, and may ask `GET /api/public/domains/{host}` (200 or 404) before it gets a certificate.

**Another proxy.** A small proxy on the site's own domain can also pass every address to `sites/{key}/html?path=`. That answer carries a `Content-Security-Policy: sandbox` header, because on the portal's address the site's scripts must not act as the portal; the proxy on the site's own domain removes it.

**Forms.** Every form takes a field `website` that the site hides from people: when it is filled, the answer is a thank you and nothing is kept. `GET challenge` says whether files may be attached (`files`) and whether a sum is asked (`ask`, `question`, `challenge`); send `challenge` and `answer` with the form. The form live block does all of this by itself.

**Files.** `POST files` (`{name, size}`, at most 10 MB) answers `{upload, partBytes}`; send the pieces to `files/{upload}/{n}` from 0, then name the uploads in `files` of the contact form (at most 5). What is not an image, a PDF or an office file without macros is held back: only owners and admins can download it, and it is deleted after 30 days.

Outside `/api`: `GET /media/{org}/{imageId}`, the picture of an `images` record, and `GET /media/{org}/fonts/{file}`, a font of the organization.

These are public routes (the engine's `Extension::public_routes`): no session, no `x-portal-request`, CORS for any origin, so the visitor's browser on the organization's site calls them directly. Applying, newsletter sign-up and opt-out and the contact form are rate limited (engine `ratelimit`): 5 a minute per client address (`X-Real-IP`, set by nginx) and 300 per organization; job views 60 and 6000. Past that they answer 429.

## Gigs (`gigs.rs`, `gigs/`)

A business posts short work and freelancers answer it. Every organization sets its own categories and the roles of each; the board is closed until an owner or admin opens it.

**The public board** is the portal's page `/gigs/<org>` (no sign-in), over routes an own site may use too (under `/api/public/o/{org}`): `GET gigs?q=&category=&role=&city=&page=`, `GET gigs/{id}`, `POST freelancers` (join), `POST freelancers/link` (`{email}`), and with the private link's `token` in the body `POST freelancers/me`, `freelancers/me/save`, `freelancers/me/withdraw` and `gigs/{id}/interest` (`{message, interested}`). Joining has the hidden field, the sum and the limits of the other forms.

**A freelancer** has a profile and no password. Joining needs the consent and sends a private link by email; the profile counts only after its owner saved it with that link, and one nobody confirms is deleted after 7 days. The form answers the same for an address that is here already, and nobody gets more than 3 links a day. A link works for 180 days. Taking the profile down deletes it, its links and every interest at once, also while the board is closed.

**Contacts.** No list, public page, event or MCP list has a phone number or an email, texts with one are refused, and the search does not look into them. `POST gig-contacts` and `show_gig_contact` show one contact to who may (owners and admins, or everyone here when the settings say so), with a reason, at most 50 a day per person. Who, when, why and whose is written down before the answer, without the contact, kept for 2 years and read by owners and admins.

**Emails.** The team hears about interest and posts to review at the address of the settings, without contacts. A letter with a private link or a contact is never kept in `notices`: it goes out as a `website.notices.created` event with `secret: true`, whose text only Communications may read.

### Partners post their own gigs: the events with the Client portal

The partner signs in to the Client portal, which keeps their posts and shows the form. Both sides only send events.

| Event | From | `data.values` |
|---|---|---|
| `website.gig-setup.snapshot` | Website, after each save and when Client asks with `platform.snapshot.requested` | `version`, `partnerPosts` (`off`, `review`, `publish`), `categories` (`id`, `name`, `description`, `roles`), `currency` |
| `client.gig-requests.created` | Client | `request` (its own id of the request), `post` (its own id of the gig, the same for every request about it), `action`, `email` (of the signed-in partner, never from the form), `name`, `phone`; for `save` also `gig` (`title`, `description`, `category`, `roles`, `workStart`, `workEnd`, `city`, `area`, `place`, `budget`, `budgetPer`, `openings`); for `contact` also `interest` and `reason` |
| `website.gig-posts.snapshot` | Website | The answer to a request: `email`, `post`, `request`, `action`, `ok`, and when refused `problem` and `fields`. The state after every change or interest: `email`, `post`, `ok`, `status` (`review`, `open`, `closed`, `rejected`, `deleted`), `note`, `gig`, `interests` (`id`, name, skills, city, message, without contacts) |

Actions are `save` (a new gig or a change; with `review` a changed open gig waits again), `close`, `reopen` (a closed one, which starts like a new post: with `review` it waits again), `delete` and `contact`. Only the address that made a post may act on it. A contact is written down with the partner's address and goes to that address by email, never in the event. A partner has at most 20 gigs that are open or wait.

## Partner pages (`partner_pages/`)

A partner's page is a page of the site like any other, built from blocks, so the design screen opens it. The settings say on which
site (the only active one, unless one is chosen), below which path (`/partners`), and whether a page the team makes starts as a draft
(the start) or public.

**What is known.** `admin.partners.*` leaves the partner's name, types, website, "partner since", standing and email. The email only
finds whose page it is. Email, phone, notes and commission of Admin are never on a page nor in the list. A partner shows here
from their next change in Admin, because Admin does not tell all of them again.

**Partners make their own.** Not open yet: the Client portal has no form for it, so `fn bindings` leaves the request out and the settings do not offer it. The rest is ready: The partner signs in to the Client portal, which shows the form and keeps what was typed.
Both sides only send events, as for gigs:

| Event | From | `data.values` |
|---|---|---|
| `website.partner-page-setup.snapshot` | Website, after each save and when Client asks with `platform.snapshot.requested` | `version`, `partnerAsks` (`off`, `review`, `publish`) |
| `client.partner-page-requests.created` | Client | `request` (its own id), `action` (`save`, `hide`, `delete`), `email` (of the signed-in partner, never from the form), `name` (used when Admin does not know the address); for `save` also `page`: `headline` (160), `about` (4000, an empty line starts a paragraph), `services` (12 of 80), `city` (80), `website`, `email`, `phone`, `pictureUrl` (https). All of `page` is public. |
| `website.partner-pages.snapshot` | Website | The answer to a request: `email`, `request`, `action`, `ok`, and when refused `problem` and `fields` (keys of `page`). The state after every change of the page: `email`, `ok`, `name`, `status` (`draft`, `published`, `hidden`, `deleted`), `url` (while public), `changes` (a newer draft waits), `note` (why it is hidden), `canChange`, `page` (what the partner wrote last) |

`save` makes the page or writes it again. With `review` it waits for the team, who hears of it at the address of the settings; a public
page keeps its old text until then. With `publish` it is public at once, but a page the team took down or deleted waits for the team. A page
whose design the team changed is not written over. Each address has one page.

## Emails

`mail.rs` writes to the `notices` outbox: "we have your application", its status changed, "Tell HR", a new submission for the team, the automatic reply, the answer to a visitor's request, a partner's page that waits, and the newsletter's welcome with its own unsubscribe link. They go out when Communications listens to `website.notices.created`.

## Languages (`languages.rs`)

A site's settings name the language it is written in (`language`, blank is `en`), its markets (`markets`: `hi`, or with a country `de-at`; at most 20)
and whether AI translates new texts by itself (`autoTranslate`, off at first). Every address is then also at `/{market}/…`: the same page with its
texts, title and search words in the market's language, its links kept in that market, `lang` and `dir` set, a chooser at the end, and
`hreflang` tags (also in `sitemap.xml`, and as `language` and `alternates` in the page's JSON). A choice in the chooser is kept in the cookie `cms_market`; a visitor
who comes from outside to an address without a language is sent on to it. A market with the site's own language is a country only: nothing is translated.

Translations are per text and language in `_site_texts`, found by the words themselves, so the same text needs one translation for all pages and a
changed text counts as new. Without one, the text shows as it was written. What stands in an element with `translate="no"` is left alone. **Languages** (a tab of the site)
reads the live pages for their texts (up to 300 addresses and 5,000 texts, `_site_words`), lets members write translations and owners and admins start the AI
(job `translate-site`; it never replaces a translation). With `autoTranslate` the hourly schedule does both; the same missing texts are tried once.
Not translated: texts a script writes (the words of the cookie box), structured data, and the emails of forms.

| Route | What it does | Who |
|---|---|---|
| `GET sites/{id}/languages` | Markets, and how much is translated in each language | members |
| `POST sites/{id}/languages/look` | Reads the live pages again | members |
| `POST sites/{id}/languages/translate` | Starts the AI, for `{ language }` or all | owners, admins |
| `GET sites/{id}/languages/{language}?state=&q=&page=` | The texts with their translation; `state` is `missing` or `translated` | members |
| `PUT sites/{id}/languages/{language}/{text}` | Saves `{ translation }`; empty takes it away | members |

MCP: `list_site_languages`, `list_site_texts`, `look_for_site_texts`, `translate_site`, `save_site_text`.

## Captions of videos (`captions.rs`)

Captions are kept per video and language in `_video_captions`. **Write** (`POST videos/{id}/captions` with `language`) asks Integrations for
`stt.transcribe` with the video's file (`website.connection-requests.created`, answered by `integrations.connection-answers.created`; this
portal holds no key) and waits up to 10 minutes; captions still being written after 15 minutes (their writer stopped waiting) show as failed. Long stretches are cut into lines of at most 84 characters between words, their time shared by the words. Only video
files get captions: YouTube and Vimeo make their own. **Change** (`PUT videos/{id}/captions/{language}` with `cues`): at most 2000 lines, each
with words (at most 200 characters), ending after it starts and starting after the line before ends; mistakes come back per line
(`cues.3.start`). `GET videos/{id}/captions` lists them with the languages to choose; `DELETE …/{language}` takes them away. The site's
video lists mark each player with its ready captions (`data-cms-captions`) and add a small script that puts them on the player (shown at
once when the video plays without sound).

## Events out

The engine publishes `website.<module>.created/updated` for every module. The ones other portals use:

- `website.submissions.created` (form types contact, demo and quote): the CRM portal makes a lead.
- `website.partner-pages.snapshot` and `website.partner-page-setup.snapshot`: see "Partner pages".
- `website.gig-posts.snapshot` and `website.gig-setup.snapshot`: see "Partners post their own gigs".
- `website.applications.created`: HR makes a candidate (stage applied, sourced from the careers page) with the
  applicant's name, email, phone, the job title at the time of applying (`role`), `resumeUrl`, the link of an uploaded resume (`resumeFileUrl`,
  which opens for people who may use this portal), `portfolioUrl`, `coverNote`, `experience`, `noticePeriod` and `expectedPay`.

## Tests

- Rules: `server/src/rules.rs` (`mod unit`).
- Integration (database): `server/src/tests.rs`, `tests_sites.rs`, `tests_forms.rs`, `tests_gigs.rs`, `tests_partner_pages.rs`, `tests_live.rs` and `tests_captions.rs`.
- Pages: `npx vitest run --root portals/website/web` from `core/platform`.
