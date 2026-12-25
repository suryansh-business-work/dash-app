# CRM portal

Leads, deals and contacts through the sales pipeline (crm.dashapp.cloud).

- `portal.json`: the records. Leads (one model for every kind of lead, told apart by **Lead type**), deals, contacts,
  calls, reminders, email templates, call scripts, broadcasts and their messages, lead research and email checks.
- `server/`: the `portal-crm` crate. The engine plus an extension for what the generic pages cannot do.
- `web/`: the portal's pages. The generic ones come from `@dashapp/platform-ui`; the custom sections are in `web/src/`.

## Leads

- **Lead type** (`leadType`): business, individual, partner, reseller, creator, community or other.
- **Pipeline stage** (`pipelineStage`): a stage key of the pipeline its lead type uses (Settings → Lead stages): the
  organization's shared one, or the type's own. See [Pipelines](#pipelines).
  Moving a lead through the extension also sets **Status** (`stage`: new, contacted, qualified, converted, lost), the
  field other portals and the KPIs read, and records the move in the stage history the funnel uses. A lead edited in
  the generic form changes neither.
- **Dynamic fields** (Settings → Dynamic fields) are per organization and may be limited to some lead types. Their
  values are stored as JSON in `customFields`.
- **Lead quality score**: a shared model for every lead type, and an own one for each type that needs it (draft,
  published, archived versions; `quality/model.rs`). A type's own model starts as a copy of the shared one, scores its
  leads once it is published, and can be given up again. Criteria carry a weightage
  that adds up to 100, optional sub-criteria with points, required items (gates), automatic checks, bands and a
  minimum score to qualify. Evidence is recorded per item, by hand or by the checks: not a duplicate, has a phone,
  has a social profile, email passes the verifier, website opens. The score, band and qualification are written back
  to the lead. Publishing a model scores the leads it covers again.

## Companies, contacts, deals and activities (`server/src/sales`, `web/src/sales`)

- **Links**: a contact has a company (`account`), a deal a company (`account`) and a contact (`person`), an activity any
  of the three, and each knows the lead it came from (`lead`). The pickers can make a missing company or contact
  (`addNew`). `company` and `contact` stay as text, because Finance, Legal and other portals' reactions read them:
  `sales::complete` fills them from the links, and links a name that is a company here.
- **Clients** are companies with status `client`, with currency, tax ID, state and billing address. Winning a deal makes
  its company a client.
- **Activities**: notes, tasks, calls and meetings with a time, an owner and a status. A call or meeting without a time
  was just had; a note is never open.
- **Deal forecast** (`GET crm/sales/forecast`, `sales/forecast.rs`): open deals per month as their value and weighed with
  their chance, a score per deal with its reasons (chance, days in the stage, last activity, overdue tasks, a reply from
  them, the close date), who won what, and what stands out. A deal keeps `stageSince` and `closedOn` by itself.
- **Pages** (`GET crm/{companies|contacts|deals}/:id/page`): the record, what is linked, and one timeline: activities,
  emails and calls, deals, notes, reminders, meetings and campaigns of their leads, website forms, and support tickets and
  website chats, of which the CRM keeps a line from Support's events (`crm_touches`, by email address).
- **One message** (`leads/messages.rs`): `POST crm/leads/:id/sms` and `POST crm/contacts/:id/sms` (`{ to, text }`, at most
  480 characters, one of their numbers) send one SMS and keep it in the history. `POST crm/leads/:id/draft`
  (`{ channel, goal?, answers? }`) lets AI write a WhatsApp message, an SMS or an answer to an email from what the CRM
  knows and what was said. A WhatsApp message and a WhatsApp bulk send take an uploaded `file`, read by the provider from
  `/api/crm-mail-files/{key}/{name}` for a year.
- **Booked by somebody new** (`leads/visits.rs`): an appointment in Bookings with an address no lead or contact has makes
  a contact, with the booking on its timeline.
- **What a client did** (`sales/touches.rs`): support tickets, website chats, invoices, payments, refunds, projects,
  contracts and papers sent to sign are lines on the page's timeline, found by email address or by the company's name.
- **Meetings file themselves**: a meeting of the AI note taker goes on the timeline of the lead it names, else of every
  contact, company and open deal its guests belong to (by email address).
- **Lifecycle and source**: `lifecycle` moves forward by itself with a deal (opportunity, then customer), never back.
  `origin` says where a record came from (who typed it, a lead, an import, a chat, a booking) and cannot be typed.
- **Google rating** (`POST crm/companies/:id/google-rating`, MCP `crm_google_rating`): the rating, number of reviews and
  profile link of the company on Google.
- **Recording on an activity**: `files` holds a voice note made in the browser, or any file.
- **Convert** (`GET/POST crm/leads/:id/convert`): a lead becomes a contact, a company and a deal and is won. What is
  already there (same address, same company name, or made from this lead before) is linked, not made again.
- **Import** (`GET/POST crm/import/{module}`, `GET …/template`): rows of a file; a company a row names is made when it is
  missing. Wrong rows are told by number, the others go in. `mode` `update` or `both` changes the
  record that is there (a contact by email, a company by website or name, a deal by name and company, a lead by phone,
  email or website); empty cells change nothing.
- **What is due** (`leads/due.rs`): an email for each reminder and activity at its time, one email a morning (08:30 to
  12:00, the organization's clock) with that day's follow-ups and to-dos, and the bell (`GET/PUT crm/due`).

## Leads model

One Leads section for every kind of lead, one set of dynamic fields. Every CRM area builds on this shape.
The `leads` module is at the engine's limit of **32 fields**: put any new lead attribute in `profile` (JSON), never a
new field. Keys are never renamed or dropped, so stored leads stay readable.

| Field | Type | What it holds |
| --- | --- | --- |
| `name` | text, required, 2-120 | The lead's display name. |
| `company` | text | Company or brand name. |
| `leadType` | select | business, individual, partner, reseller, creator, community, other. The quality model and the move tool key on it. |
| `category` | text | What the lead does or sells. |
| `contacts` | longtext (JSON) | `[{ name, role, phone, whatsapp, email }]`, at least one row; row 1 is the primary contact. Phones are `"+91 98765 43210"`. |
| `email`, `phone`, `whatsapp` | email, phone, phone | Copies of the primary contact (row 1), kept in step by the lead routes so search, broadcasts and other portals read them. |
| `website`, `socialProfile` | url | Website; the main Instagram or social link. |
| `city`, `area`, `mapLink` | text, text, url | Location. A map link places the lead exactly (`pin`), else the city centre (`city`); changing any of them resets the point. |
| `platform` | select | Main platform of a creator or community (Instagram, YouTube, WhatsApp, Meetup, …). |
| `profile` | longtext (JSON) | `{ handle, followers, engagementRate, niches[], profileLinks[], collaborationTypes[], rateCard, communityType, members, meetupFrequency, communityLink, interests[], partnershipInterests[], socialLinks: [{ name, url }], services: [{ service, customName, description }] }`. |
| `photo` | file (PNG/JPG, 8 MB) | Profile photo. |
| `tags` | tags | Free labels, lower-cased and de-duplicated by the lead routes. |
| `customFields` | longtext (JSON) | Dynamic field values `{ <field key>: value }` (Settings → Dynamic fields). |
| `pipelineStage` | text | **The lead's status**: a stage key of the pipeline of its lead type (Settings → Lead stages). Forward only: once saved in a stage, earlier stages cannot be picked. |
| `stage` | select | Summary status other portals and KPIs read (new, contacted, qualified, converted, lost), set from `pipelineStage`. |
| `priority` | select, required | high, medium (default), low. |
| `leadSource` | select | website, referral, social, ads, event, outbound, partner, whatsapp, instagram, walk-in, cold-outreach, research, other. |
| `assignee` | email | The CRM team member who owns the lead (must be in the staff directory). |
| `owner` | text | The assignee's name (kept for older leads typed by hand; shown as the "legacy" owner). |
| `nextFollowUp` | date | Next follow-up (YYYY-MM-DD). The list sorts by it. |
| `value`, `lostReason`, `doNotContact`, `notes` | currency, select, boolean, longtext | As before. |
| `score`, `classification`, `qualification` | number, text, select | Written by the quality score (never typed). |

Timestamps and authors are the record's own (`createdAt`, `updatedAt`, `createdBy`, `updatedBy`, `version`). A lead's
map point is the engine's `geo` (`Extension::geo_modules` = `leads`). Write leads through the lead routes below
(`POST /crm/leads`, `PUT /crm/leads/:id`), which validate, copy the primary contact, refuse duplicates, keep the stage
forward-only, reset the map point and refresh the score; Rust code uses `leads::service` (`create`, `update`,
`delete`, `set_status`).

## Lead form

- **Dynamic fields** (Settings → Dynamic fields, `rules::CustomField`): shown for every lead type (`leadTypes` empty)
  or the picked ones. A select takes its choices from its own `options` or from one of the organization's option lists
  (`optionList`, the list's key); `settings::fields` fills the choices in when the fields are read. A choice that is no
  longer offered stays valid on the lead that has it. A list a field uses cannot be deleted.
- **Built-in details** (same page, `leads/form.rs`): the groups `online` (platform, handle), `creator`, `community` and
  `services` each show for every lead type, some, or none. A lead that already has something in a group keeps showing it.
- **Built-in option lists**: `lead-categories`, `collaboration-types`, `community-types` and `meetup-frequencies` feed the
  form. They are made with starter entries on first use, are edited like any list and cannot be deleted.
- **Nothing leads use goes away silently** (`leads/choices.rs`). Leads keep the value they picked as text, so:
  - renaming an option list entry writes the new name on its leads;
  - deleting an entry leads have needs `moveTo`, the entry they get instead (409 with the count without it); switching it
    off keeps it on them;
  - a dynamic field's own option that leads have cannot be taken out (409) until they get another;
  - owners and admins change any value for another on every lead that has it: Tools › Move leads › "Change a value on
    leads", for the source, lost reason, platform, category, the community and collaboration entries and every dynamic
    select. Use it before hiding an option under Settings too.
  - The leads change in the background (job `lead-choices`, 100 a step); scores are not recalculated.
- Leads are moved only to a lead type that is switched on, and forms offer only those.
- Cities offered before the organization has any of its own: the Indian ones when its currency is INR, else none.

## Pipelines

Every lead type uses the shared pipeline until it is given its own (Settings → Lead stages, "Stages for"). A type starts
from a copy of the shared stages, and can go back to them.

- A lead is checked, moved and shown by the stages of its own type (`Pipelines::of`). When a lead changes type it keeps
  its stage if the other pipeline has it, else the nearest earlier stage, else the first (`stages::carry_over`).
- A stage key has one outcome (open, won or lost) in every pipeline: a save that breaks this is refused
  (`OUTCOME_SHARED`), and a new stage with a taken key and another outcome gets a new key. That is why filters and reports
  over all lead types may merge stages by key.
- The funnel over all types is one funnel per pipeline, merged (`stages::merge_funnels`); the board over all types has
  one column per merged stage, and each card offers only the later stages of its own type.
- Removing a stage (or going back to the shared pipeline) moves its leads in the same transaction, to the stages the
  save names in `reassign`.

## Extension API (`/api/o/:org/crm/...`)

| Route | What it does |
| --- | --- |
| `GET/PUT settings/stages` | The shared pipeline, or a lead type's (`?type=`; `leadType` in the body: a type's first save gives it its own). PUT takes `reassign` (removed stage → stage) for removed stages that still hold leads. Owners and admins. |
| `GET settings/stages/all`, `POST settings/stages/share` | Every stage of every pipeline once, for filters; remove a lead type's own pipeline (`leadType`, `revision`, `reassign`), owners and admins. |
| `GET/PUT settings/fields` | Dynamic lead fields, each with its lead types and own options or option list. Owners and admins. |
| `GET/PUT settings/lead-form` | For which lead types each built-in group shows (`groups: { <id>: { every, leadTypes } }`, `revision`). Saving: owners and admins. |
| `GET/PUT settings/email` | Sender name, reply-to, signature, footer. Owners and admins. |
| `GET/PUT settings/incoming-mail` | `{ leadInboxes, inboxes, revision }`: the connected inboxes whose unknown senders become leads (none until chosen), and the inboxes emails have come from. Owners and admins change it. |
| `GET quality/:type`, `PUT/DELETE quality/:type/draft`, `POST quality/:type/publish`, `POST quality/:type/versions/:version/draft`, `GET quality/:type/changes`, `POST quality/validate` | A scoring model: `:type` is `model` (the shared one) or a lead type (its own; until it has one, `own: false` and the shared model). A draft copied from a version; `?shared=true`: the shared model's version. Writes: owners and admins. |
| `POST quality/:type/share` | The lead type goes back to the shared model and its leads are scored again. Owners and admins. |
| `GET quality/analytics` | Scores by type and band, top leads, cities, the weekly trend, missing evidence. |
| `GET leads`, `POST leads` | The leads table (`q`, `page`, `pageSize`, `sort`, `dir`, `filters` as JSON, Nearby `lat`/`lng`/`radiusKm`) and a new lead through the lead form rules (duplicates across every lead refused). |
| `GET leads/meta`, `GET/PUT/DELETE leads/:id/form` | The lead form: `stages` (shared) and `stagesByType` with `allowed`, dynamic fields, options and cities; save a change (version-checked, forward-only status); delete. |
| `GET/POST leads/:id/status`, `POST leads/duplicates`, `POST leads/rescore` | The forward-only status; the live duplicate check; start the `lead-rescore` job. |
| `POST email-statuses`, `GET places` | Latest verification per address (≤200) for the badges; the city list for Nearby. |
| `POST places/find` | "Find address" beside a lead's map link: up to five places a typed address may mean, asked of the maps connection in Integrations (`maps.geocode`); the place picked becomes the map link. |
| `POST settings/stages/suggest`, `PUT/DELETE settings/fields/:key`, `POST settings/fields/reorder` | AI stage suggestion for `leadType` or the shared pipeline (nothing saved, goal ≤600); one dynamic field at a time. Owners and admins. |
| `PUT leads/:id/evidence`, `POST leads/:id/checks` | Record evidence on one lead; run its automatic checks. |
| `GET pipeline` | The board (`?type=&q=&owner=`): columns, the shared `stages` and `stagesByType`. |
| `POST tools/verify` | Verify emails (≤200 per call). |
| `POST templates/render` | Fill `{{ placeholders }}` for a lead or for given values. |
| `GET leads/:id/nearby`, `POST leads/:id/nearby/roads`, `PUT leads/:id/nearby/:other` | The Nearby tab: the leads around a lead (`radiusKm` 0.5 to 50, `leadType`, `shortlisted`), how far the nearest are by road, and putting one on its shortlist or taking it off (`{ shortlisted }`) (`leads/nearby.rs`, see Nearby tab). |
| `GET leads/:id/view`, `GET leads/:id/campaigns`, `GET leads/:id/visits` | The lead page in one read (contacts, profile, dynamic values, assignee name, stages with `allowed`, quality summary, stage history, template values, tab counts); the campaigns the lead was in, the CRM's broadcasts and the Marketing portal's, with each message's event (`leads/campaigns.rs`, see Campaigns); the meetings booked with the lead's email addresses (`leads/visits.rs`, see Bookings tab). |
| `GET choices`, `POST choices/replace` | What leads pick from lists, with the options now and how many leads hold each value; change `from` to `to` in one `field` on every lead that has it (a background job; owners and admins). |
| `GET/POST leads/:id/notes`, `PUT/DELETE leads/:id/notes/:note` | Manual logs (rich text, @mentions email the tagged teammate once; author or owner/admin changes; soft delete with Created / Updated / Deleted history). |
| `GET leads/:id/compose`, `POST leads/:id/compose/preview`, `POST leads/:id/email` | The email window: templates with placeholders filled from the lead, a render, and sending (template, text or rich) through the outbox with a communication log. |
| `GET/POST leads/:id/cold-emails`, `PUT/DELETE leads/:id/cold-emails/:draft`, `POST …/:draft/rewrite` | A first email to the lead written by AI in one to six tones (kept in `crm_cold_emails`): list, write, change the words, reword as asked, delete. `POST leads/:id/email` with `draft` sends one and marks it sent. |
| `GET email-senders` | The email connections of Integrations the person may send through: the shared ones and their own mailboxes (owners and admins: every one). `POST leads/:id/email` takes the one picked as `provider`. |
| `GET comms/:log/conversation` | The emails that belong with one (they name each other, or share a subject), whom an answer goes to and who gets a copy. `POST leads/:id/email` with `answers` (the log), `cc` and `files` (at most 10, 7 MB each) sends the answer in the same thread, from which replies come back to the inbox the conversation is in. The mail service fetches the files from `/api/crm-mail-files/{key}`, valid for seven days. |
| `GET mail`, `GET mail/:mailbox?folder=&search=&next=`, `GET/POST mail/:mailbox/threads/:id`, `GET mail/:mailbox/file?mail=&file=&name=` | The Mail page: the Gmail and Microsoft 365 mailboxes of Integrations that are read. Owners and admins see all of them, a member the ones they connected. Folders `inbox`, `starred`, `sent`, `archive`, `bin`, `all`; a conversation comes with the leads that have an address in it. `POST` takes `what`: `read`, `unread`, `star`, `unstar`, `archive`, `inbox`, `bin`, `restore`. Nothing is kept in the CRM; files up to 7 MB open here. |
| `GET comms`, `GET comms/:log`, `POST/PUT comms/:log/transcript`, `POST comms/:log/summary` | The communication log (`lead`, `type`, `status`, `direction`, `search`, `limit`, `offset`); ask for or paste a call transcript; the AI call summary (prompt `crm.call_summary`, 5-minute lease, one follow-up reminder). |
| `PUT comms/:log/recording` | Add the link of a call's recording by hand (calls only, `https://`, up to 2000 characters). A failed transcript is tried again with the new link. |
| `GET/POST leads/:id/whatsapp` | The WhatsApp chat of one lead: the thread by number (24-hour window, STOP, do-not-contact, approved templates) and sending a text or a template. Free text goes only inside the window; STOP and do-not-contact stop everything. |
| `GET calls/setup`, `GET calls/connections`, `POST calls`, `GET calls/active`, `GET calls/:log`, `POST calls/:log/control` | Click-to-call through a call connection of Integrations (a `calls` record, queued; `connection` names one, else the default): setup, the connections to choose from, start, the caller's live call, status, End. End hangs up at the carrier (`call.end`); when that fails the entry closes all the same and `warning` says why. Mute and hold are refused here: they are on the phone or in the browser. `phase` (`AGENT_RINGING`, `CUSTOMER_RINGING`, `TALKING`), `answeredAt` and `talkSeconds` are filled as the carrier reports them (`integrations.deliveries.updated`). |
| `GET calendar`, `GET/POST reminders`, `PUT/DELETE reminders/:id`, `POST reminders/:id/toggle` | Reminders (`from`, `to`, `status`, `entityType`, `lead`): the calendar adds every lead's next follow-up (read-only, id `f-<lead>`); a reminder without a lead is general. |
| `GET/POST leads/:id/media`, `PUT/DELETE leads/:id/media/:item` | Logos & Images: two groups (logo ≤10, image ≤50, PNG/JPEG/GIF/WebP ≤8 MB); upload and replace go through the engine media routes; add by file id or URL; rename or move; removed with the lead. |
| `GET/POST/DELETE leads/:id/ai`, `GET leads/:id/ai/context`, `POST leads/:id/ai/:message/actions/:action` | Ask AI: one thread per lead and user (prompt `crm.lead_assistant`, last 20 turns, per-source budgets), up to 3 proposals (email draft, create or update a reminder) marked done or dismissed. |
| `GET leads/:id/social`, `GET leads/:id/social/:thread`, `GET leads/:id/form-responses` | Social chats (and, in `passedOn`, the chats Marketing passed on) and form responses mirrored from the marketing inbox, website forms and website campaign forms events, matched by marketing lead, handle, phone or email. Read only. |
| `GET/POST leads/:id/surveys`, `POST leads/:id/surveys/link`, `POST survey-entries/:entry/revoke`, `DELETE survey-entries/:entry`, `GET/POST surveys`, `PUT/DELETE surveys/:id` | Lead surveys: fill manually, a one-use public link (`/s/<token>`, shown once), revoke, delete; survey settings (Settings → Lead surveys) for owners and admins. |
| `PUT/DELETE surveys/:id/share` | One link to a survey for everybody (`mode` `anonymous` or `verified`, `thanks`), and stopping it. Owners and admins. See Open surveys. |
| `GET survey-dashboard`, `GET surveys/:id/insights` | What the open links brought in for a period (`range` today, week, month, year, all or custom with `from`/`to`, `utcOffset`): the funnel, sources, devices, the trend; for one survey also where people stop and each question's numbers. |
| `GET surveys/:id/responses`, `DELETE survey-responses/:id` | The responses (`state` done, waiting or started, part of an `email`, `page`, 25 a page); erasing one, on its lead too (owners and admins). |
| `GET/POST leads/:id/website-pages`, `POST website-pages/:page/fetch`, `DELETE website-pages/:page` | Website pages: discover from the sitemap or the homepage links (same site only, 1–200), read a page as text (≤50 000 chars) for Ask AI. |
| `GET my-activity` | Your recent activity (`from`, `to`, `utcOffset`; at most 731 days): the calls the signed-in person placed and to how many people, the stages they moved, the manual logs they added, edited and deleted, per day (≤62 days) or month. Only ever their own. |
| `GET home`, `GET leads-dashboard`, `GET lead-funnel`, `POST lead-funnel/insights` | CRM home (range `today`…`custom` with `from`/`to` and `tz`), the leads dashboard (type, dates, source, city, assignee, priority) and the funnel with stale, win rate, expected wins and the bottleneck; insights are AI advice (prompt `crm.funnel.insights`). |
| `GET audience/stats`, `GET audience/facets`, `POST audience/table`, `POST audience/count`, `POST audience/export` | The audience: totals, filter fields with options, the table, the live count and the CSV export of every match for a filter tree (≤50 000 leads read). |
| `GET/POST audience/lists`, `PUT/DELETE audience/lists/:id`, `POST audience/ai-lists` | Saved lists (by hand, by filter or suggested by AI). |
| `POST audience/bulk`, `POST audience/bulk-delete`, `POST audience/clean` | Bulk tags, lists and campaign on ticked or all matching leads; bulk delete and Clean data (invalid phone, duplicate numbers) for owners and admins. |
| `POST audience/ai-filter`, `GET/POST audience/insight/:lead`, `POST audience/ai-tag` | AI: a filter from a sentence, a contact insight, and the `crm-audience-tag` job. |
| `GET broadcasts/:id/detail`, `POST broadcasts/:id/check`, `POST broadcasts/:id/status`, `GET broadcasts/:id/recipients`, `POST broadcasts/:id/recipients/:lead/outcome` | Bulk sends through the engine sender (kind `broadcast`): counters and days left, the check (eligible, skipped, warnings, samples), start (`agree` required), pause, resume, cancel; recipients with replied / opted-out. |
| `GET/PUT broadcast-safety`, `POST broadcast-safety/pause-all`, `POST broadcasts-write` | Daily and hourly caps, the random gap, quiet hours and auto-pause on opt-outs (owners and admins); Pause all; the AI message writer. |
| `GET leads/import-fields`, `GET leads/import-template`, `POST leads/import`, `GET leads/export`, `POST leads/parse` | Import from a file (≤2000 rows, an error per row), the Excel template, export to Excel or CSV, and Fill with AI (text ≤20 000 chars, ≤50 rows). |

The email verifier asks the email checking provider the organization connected in Integrations (Reacher, ZeroBounce;
`records.lookups()`), else the server's own Reacher (`REACHER_INTERNAL_URL`), else a DNS-over-HTTPS endpoint
(`CRM_DNS_URL`, default Cloudflare) whether the domain takes mail. Lead discovery and the maps and social quality
checks use the connected web search provider (Serper, SerpApi) the same way, with the server's `CRM_SERPER_API_KEY` as
the fallback; without `CRM_SOCIAL_PROVIDER_URL` a profile's followers are read from its web search result.

## Lead MCP tools

Read: `crm_search_leads`, `crm_get_lead`, `crm_lead_status`, `crm_list_staff`, `crm_check_duplicates`, `crm_email_statuses`, `crm_job_status`, `crm_list_stages`, `crm_suggest_stages`, `crm_list_custom_fields`, `crm_get_lead_form`, `crm_lead_choices`, `crm_get_incoming_mail`.
Lead page read: `crm_get_lead_detail`, `crm_lead_campaigns`, `crm_lead_bookings`, `crm_lead_nearby`, `crm_list_lead_notes`, `crm_list_communications`, `crm_lead_whatsapp`, `crm_get_communication`, `crm_lead_email_options`, `crm_email_senders`, `crm_lead_email_drafts`, `crm_render_template`, `crm_call_setup`, `crm_call_status`, `crm_active_call` (`crm_get_lead` also answers the page under `detail`).
Lead page write: `crm_add_lead_note`, `crm_write_lead_email_drafts`, `crm_shortlist_nearby_lead`, `crm_lead_road_distances`, `crm_update_lead_note`, `crm_request_transcript`, `crm_save_call_transcript`, `crm_set_call_recording`, `crm_summarize_communication`, `crm_control_call`; also `confirm: true`: `crm_delete_lead_note`, `crm_send_lead_email`, `crm_start_call`, `crm_send_lead_whatsapp`.
Write (with a reason): `crm_create_lead`, `crm_update_lead`, `crm_assign_lead`, `crm_recalculate_scores`, `crm_save_custom_field`, `crm_reorder_custom_fields`, `crm_set_lead_custom_values`, `crm_save_lead_form`; also `confirm: true`: `crm_move_lead_stage`, `crm_save_stages`, `crm_share_stages`, `crm_delete_lead`, `crm_delete_custom_field`, `crm_replace_lead_choice`, `crm_save_incoming_mail` (owners and admins).
Lead tabs read: `crm_calendar`, `crm_list_reminders`, `crm_list_lead_media`, `crm_lead_context`, `crm_lead_ai_thread`, `crm_lead_social_threads`, `crm_lead_social_thread`, `crm_lead_form_responses`, `crm_list_surveys`, `crm_list_lead_surveys`, `crm_survey_dashboard`, `crm_survey_insights`, `crm_list_survey_responses`, `crm_list_website_pages`.
Lead tabs write (with a reason): `crm_create_reminder`, `crm_update_reminder`, `crm_toggle_reminder`, `crm_add_lead_media`, `crm_update_lead_media`, `crm_ask_lead_ai`, `crm_set_lead_ai_action_status`, `crm_save_survey`, `crm_save_survey_response`, `crm_revoke_survey_link`, `crm_scrape_website`, `crm_fetch_page_content`; also `confirm: true`: `crm_delete_reminder`, `crm_delete_lead_media`, `crm_clear_lead_ai`, `crm_create_survey_link`, `crm_delete_survey_entry`, `crm_share_survey`, `crm_stop_survey`, `crm_delete_survey_response`, `crm_delete_website_page`.
Reports and audience read: `crm_home_summary`, `crm_my_activity`, `crm_leads_dashboard`, `crm_lead_funnel`, `crm_lead_funnel_insights`, `crm_audience_stats`, `crm_audience_fields`, `crm_count_audience`, `crm_list_audience`, `crm_export_audience`, `crm_list_lists`, `crm_ai_filter`, `crm_ai_suggest_lists`, `crm_get_broadcast`, `crm_preview_broadcast`, `crm_broadcast_recipients`, `crm_get_safety`, `crm_write_broadcast_message`, `crm_lead_import_fields`, `crm_export_leads`, `crm_parse_leads_from_text`.
Audience, bulk sends and import write (with a reason): `crm_save_list`, `crm_bulk_update_leads`, `crm_audience_insight`, `crm_start_ai_tagging`, `crm_set_recipient_outcome`, `crm_save_safety`, `crm_pause_all_broadcasts`, `crm_import_leads`; also `confirm: true`: `crm_delete_list`, `crm_bulk_delete_leads`, `crm_clean_audience`, `crm_set_broadcast_status`.

## Open surveys

`server/src/leads/open_surveys.rs` and `survey_numbers.rs`; pages in `web/src/leads/surveys` (Settings → Survey results).

- Questions: section, text, long text, email, phone, number (with bounds), date, choice, dropdown, yes or no, rating
  (1 to 3..10) and recommend us. A survey can show a progress bar, and end on a page with its own title and button.
- A survey can have one link for everybody next to the one-use links of a lead. The public page (`/s/<token>`, engine
  page `open-survey`) sends `{ action }` to `POST /api/t/:token`: `open` (with `source` from `?source=` or
  `?utm_source=`, and the device), `save` while somebody types, `finish`, and for proven answers `verify` and `resend`.
- Each visit is a row of `crm_survey_visits`: seen, started, waiting (for its code), done. The browser tab holds its key,
  the server only the hash. Only done responses count in a question's numbers; a rate is `null` while nothing came before it.
- `verified`: six digits by email, good for 10 minutes and 5 tries, a new one after a minute, 5 an hour for an address. Then
  a copy of the answers goes to that address, and the first lead with it gets the answers on its Survey tab (source
  OPEN). Nobody is matched by an address that was not proven.
- The link for everybody can close by itself: after a day (`closesOn`, that day still counts in the organization's time
  zone) or after a number of answers (`maxAnswers`). Who opens it later reads that the survey is closed.
- A survey can have a `cover` and a Choice a picture for an option (`pictures`, in the order of `options`): https addresses, written after the option in Settings (`Red | https://…`).
- The emails are `survey-mails` records (`kind` `code` or `copy`). What they say is only in the event
  `crm.survey-mails.created` (`secret: true` for a code), never in the record; `communications.messages.updated`
  brings back whether they were sent.
- An answer with no proven address is told as `crm.survey-answers.created` (`survey` the title, `kind` `anonymous` for an open link without a name or `link` for the one-use link of a lead, `who` the lead's name for `link`): the Logs portal keeps it with every other event, and the alert rules of Support (`survey-answered`) can send it to Slack. An answer with a proven address is told by its copy instead.
- A date is answered as `YYYY-MM-DD` and its answers are listed like text. "Preview" in the editor shows the survey as the
  public page would, before it is saved.
- A rating (1 to 5) has an average; "recommend us" (0 to 10) an NPS: the share of 9 and 10 less the share of 0 to 6.

## Data: call prompts, services offered, option lists

Server in `server/src/data`, pages in `web/src/data`. Any member with CRM access.

| Route | What it does |
| --- | --- |
| `POST call-prompts/table`, `GET call-prompts/:id/context` | The "Static Content" list (search name, description and content; active first, then name); the content and language of an active prompt (404 otherwise). Prompts are `call-scripts` records written through the module API, whose patterns hold the lengths (name 2-80, description ≤200, content 10-5000). |
| `POST services-offered/table`, `GET services-offered?group=&subGroup=&active=&leadType=&search=`, `GET services-offered/groups`, `GET services-offered/titles/:leadType?group=` | The catalogue list (search title or slug; one `for_<type>` flag per lead type), the filtered list, the groups and sub-groups in use with the lead types, and the active titles a lead form of a type offers. |
| `POST services-offered`, `PUT/DELETE services-offered/:id` | Add many titles under one group (and optional sub-group) for the lead types picked: titles slugged, repeats and titles already in the slot skipped (`{ created, skipped }`); edit title (409 on a duplicate slug in the slot), active, sort order, lead types (at least one); delete. |
| `GET/POST option-lists`, `GET/PUT/DELETE option-lists/:key` | The managed picklists with their counts; create one (key from the name, starter entries saved only while empty); rename; delete with its entries (not a built-in list, nor one a dynamic field uses). |
| `GET option-lists/:key/values?inactive=1`, `POST option-lists/:key/values/table`, `GET option-lists/:key/names`, `POST option-lists/:key/seed` | A list's entries by place then name (with `inactive=1` also how many `leads` have each); its table (scoped to the list); the names a lead form offers ("Other" last); fill an empty list. |
| `POST option-lists/:key/values`, `PUT/DELETE option-lists/:key/values/:id` | Add (a blank place goes after the last), rename (409 on a name the list has; its leads follow), move, switch on or off, delete an entry (`?moveTo=` names the entry its leads get; 204, or 200 with the `job` that moves them). |

MCP: `list_call_prompts`, `get_call_prompt_context`, `list_services_offered`, `list_service_titles_for_lead_type`,
`list_option_lists`, `list_option_list_values` (read); `create_services_offered`, `update_service_offered`,
`create_option_list`, `update_option_list`, `save_option_list_value`, `seed_option_list`, and with `confirm: true`
`delete_service_offered`, `delete_option_list`, `delete_option_list_value` (write). The generic record tools create,
change and delete call prompts with the same length rules, and read the catalogue and the lists.

## Who writes what

Broadcast messages (queued when a bulk send starts, their status set by Communications' result) and email checks
(the verifier's results) are `"writes": "extension"`: the generic records API and MCP refuse to write them (403).
Stages, custom fields, email settings and quality models live in the extension's own collections and change only
through its routes. Everything else is a plain record.

## Broadcasts

Starting a bulk send (`broadcasts/:id/status`) creates **Broadcast messages** with status `queued`. Sending them is the Communications portal's job: a
reaction there on `crm.broadcast-messages.created` turns each into a message. The CRM's reaction on
`communications.messages.updated` copies the status back.

## WhatsApp with one lead

Incoming messages come from Integrations (`integrations.inbound-messages.created`) and are matched to the lead by the last digits of the number; each one opens the 24-hour window. Approved templates arrive by `integrations.templates.*`. A message sent from the lead page is a **Broadcast message** (with `template`, `templateLanguage`, `variables`, `mediaUrl`) that Communications turns into a real send, and its status comes back through `communications.messages.updated`. Messages are kept in `crm_wa_messages` and templates in `crm_wa_templates`.

## Call transcript

When the calling connection records, the carrier's recording appears on the call some minutes after it ended, as a link through Integrations that plays without the carrier's keys. A transcript asked for before that waits (`PENDING`) and is read then. When a call has a recording link and a transcript service is connected in Integrations (lookup kind `transcript`), asking for the transcript reads the recording and keeps the text. Without a connection the call says so (`FAILED`) and the transcript can still be pasted or tried again after a link is added.

## More ways to call

Besides click-to-call, the Call button's menu on the lead page has **Call on my phone** and **AI Call**, and a call ringing the organization's number opens an incoming-call window anywhere in the CRM. Every one of them lands on the lead's timeline (the communication log, `mode` `DEVICE`, `BROWSER`, `AI` or empty) with its direction, length, recording link and AI summary. Call connections stay in Integrations; the CRM asks for what it needs with `crm.connection-requests.created` (kinds `vobiz.browser-token`, `vobiz.presence`, `voice-agent.call`, `voice-agent.result`, `voice-agent.answer`, `voice-agent.answered`) and reads the answers from `integrations.connection-answers.created`.

- **Call on my phone**: the phone dials (`tel:` link), then the person says who called, how it went, the minutes and a note. One call is saved once (`clientCallId` per person), and only for a number a lead has (404 "No lead has this number" otherwise). The same route takes calls logged by a phone app.
- **Caller ID**: `calls/lookup?number=` gives up to five leads with the number (name, stage, city, type, who owns it, do-not-contact).
- **Incoming calls**: Integrations' `integrations.inbound-calls.created` for a number a lead has writes one `RINGING` inbound entry per call (`ring:<reference>`) and pushes `crm.incoming-call` to the lead's assignee and owner (to everyone when nobody has it). An unknown number is pushed to everyone and nothing is written. Answered or Missed closes it (`COMPLETED` with who answered, or `NO_ANSWER`). When the connection rings people (`ringsPeople`), the CRM names the phones with `call.route`: who spoke to the lead last, then its assignee, then its owner, each on the phone they called from last (`call_routing.rs`); `integrations.inbound-calls.updated` then writes who took it, or that nobody did.
- **Calling from the browser**: `calls/browser/token` asks the default Vobiz connection for a short calling token (4 hours, outgoing only) when the member's calling setting is on and the connection names a browser application; `calls/browser/presence` reports whether the browser phone is registered; `POST calls {talkFrom: "BROWSER"}` starts a browser call entry and `calls/:log/browser` moves it (`RINGING`, `IN_PROGRESS`, then an end state, with the talk time). The browser phone is `web/src/leads/detail/webphone.ts`: one per tab, signed in at Vobiz with that token through Vobiz's SIP library (`vobiz-jssip`, loaded only when somebody talks from the browser; the page's `connect-src` allows only that registrar). It dials, mutes, holds (a re-INVITE; our sound and theirs both stop), sends keypad tones and hangs up, and reports each step in order. A call lives in the tab: after a reload the window says so and closes the entry.
- **AI answers incoming calls** (Settings › AI answering, `leads/answering.rs`): never, only the calls nobody took, or every call. Integrations puts the instructions on the AI agent's number (`voice-agent.answer`), and `call.route` sends calls on to it after or instead of the phones. Every minute the calls it took are fetched (`voice-agent.answered`): each lands on the caller's lead with recording, transcript and summary; an unknown caller becomes a lead. Only an owner or admin chooses.
- **AI calls**: `POST ai-calls` `{lead, to, prompt?, workflow?, goal?, firstMessage?, voice?}` asks the AI voice agent connection (Vapi) to call, with the call prompt's text, the active call workflows (or the one picked, at most 10) and the lead's data. Refused for a do-not-contact lead, a bad number and a call with neither goal nor prompt. The schedule `crm.ai-calls` (every minute, at most 50 calls of the last 3 hours) and `ai-calls/:log/refresh` read the result: status, length, cost, the recording link (https only) and the transcript, which is kept and summarized by the AI portal like any call.
- **Steps an AI call runs**: with a workflow, the agent gets one tool, `run_workflow_step`. Its service posts to `/api/ai-call-steps/{key}`, an address made for that call that stops when the call is over. The saved step decides what happens: `set_lead_stage` moves the lead (forward only, like for people), `schedule_callback` makes a reminder on the day and time said (the organization's clock), `add_note` writes a note. Every step is kept on the call (`steps`) with what came of it.
- **Call workflows** (Settings › AI call prompts › Call workflows, `crm_call_workflows`): steps `start`, `say`, `ask`, `data` (lead profile, previous calls, stage, notes), `condition`, `action` (move the lead to a stage, schedule a call back, add a note) and `end`, each with where it goes next and when; at most 60 steps and 150 branches, drawn as a list or on a canvas (`x`, `y` of each step). `data` can also be `agent_profile`: the name and address of the person who starts the call. They are turned into plain instructions for the agent; Preview shows them for one lead. Only an owner or admin changes them; a stale `version` is refused (409). The agent is told about the actions; it does not carry them out on the CRM.

| Route | What |
| --- | --- |
| `GET calls/lookup?number=` | Caller ID. |
| `POST calls/device` | `{clientCallId, number, direction, outcome, durationSeconds, lead?, contactName?, note?}`; `fields` per field on 422. |
| `POST calls/:log/incoming` | `{outcome: ANSWERED or MISSED}` for a ringing inbound call. |
| `GET calls/browser/token`, `POST calls/browser/presence`, `POST calls/:log/browser` | Browser calling (above); the token answer is `{available, token, expiresAt, identity, callerId, reason}`. |
| `POST ai-calls`, `POST ai-calls/:log/refresh` | Start an AI call; read its result now. |
| `GET/POST call-workflows`, `GET/PUT/DELETE call-workflows/:id`, `GET call-workflows/:id/preview?lead=` | The workflows. |

MCP: `crm_caller_lookup`, `crm_browser_calling` (the token left out), `crm_call_workflows`, `crm_preview_call_workflow` (read); `crm_log_phone_call`, `crm_incoming_call_outcome`, `crm_refresh_ai_call`, `crm_save_call_workflow` (write); `crm_start_ai_call` and `crm_delete_call_workflow` (need a yes).

## What people send by themselves

- **Emails** to an inbox connected in Integrations (`integrations.inbound-emails.created`) go to the communication log of
  every lead with the sender's address on a contact row (`direction: INBOUND`, status `RECEIVED`, as plain text). When
  only a contact of the CRM has the address, the email goes to the leads of that contact's company, and the contact's
  "Last contacted" moves forward; without such a lead it is in `GET comms` with the contact's id. Automatic replies,
  bounces, the inbox's own address and colleagues are left out. Attachments stay in the mailbox: the log names them.
- **Strangers** become leads only when they write to an inbox an owner or admin chose (Email settings › Incoming; none
  until then).
- **Forms of Marketing's website campaigns** (`marketing.website-leads.created` and `.updated`) become leads with the
  source `website`, unless a lead has the address. What was written shows under the lead's form responses, until
  Marketing removes it (`.deleted`); the lead stays.
- **Visitors passed on from live chat** (`support.chats.updated` that sets `customerAt`, "Add to CRM" in Support) become a customer contact, unless a contact already has their email or phone number.
- **Chats passed on by Marketing** (`marketing.chat-leads.created`) belong to one lead each: the one with the person's email,
  else with their phone, else a new one with the network as its source (`social` when there is none), priority from how keen
  Marketing's AI found them, and the chat's assignee. Network, handle, need and score stay with the chat and show on the
  lead's Social chats, also when the lead came from somewhere else; its own quality score is not touched. A deleted lead
  does not come back with its chat.
- **Who became a partner** (`admin.partner-joined.created`): the open lead with their email moves to the won stage of its
  pipeline, once per application, and the stage history says why. Without an open lead nothing happens.
- **What was decided after a meeting** (`bookings.outcomes.created` and `.updated`): a result of `denied` moves the open lead
  with the email of the person who came to the lost stage of its pipeline, once per booking, and the stage history holds the
  result and its note. A yes changes nothing: the lead is won when Admin takes the person in.

The same event twice changes nothing.

## Campaigns

The lead's Campaigns tab shows the CRM's broadcasts and the Marketing portal's campaigns together. Marketing's come from
its `marketing.campaign-recipients.*` events, which the CRM copies to `crm_marketing_recipients`: a recipient belongs to
the lead Marketing names, else to the leads with its email address or phone number (last ten digits). Only campaigns sent
after the CRM began to listen are there. Opens, clicks and unsubscribes are Marketing's; broadcasts do not track clicks.

## Bookings

The lead's Bookings tab lists the meetings and appointments booked with its email addresses: what, when, how many people, status, and the result written after the meeting (approved or denied, with its note, by whom). The CRM keeps its own copy of the events `bookings.bookings.*` (and the results of `bookings.outcomes.*`) in `crm_bookings`, so bookings made before the copy began are not there, and nothing calls into Bookings. A booking belongs to every lead that has its email address; a lead without one shows nothing.

## Meetings and the Note Taker

The lead's Meetings tab and the Note Taker page (sidebar, Leads) show the meetings the AI portal's note taker joins for leads, and ask it to join more. The CRM never reads the AI portal's database: it keeps its own copy of what the AI portal tells by events (`crm_meetings`), and asks by an event (`crm_meeting_requests`). Everything is per organization.

Events the CRM listens to (a meeting is ours when its link names `portal: crm`, module `leads` or empty, and the id of a lead of this organization; the real record events carry the same as flat `linkedPortal`, `linkedModule`, `linkedId`, `linkedLabel`, and both shapes are read):

| Event | What the CRM does |
| --- | --- |
| `ai.meetings.created`, `.updated` | Keeps title, status, start, kind, who asked (`owner`), notes status, failure text and the lead. An older event (`statusAt`) never overwrites a newer one; a meeting that no longer names a lead of ours is forgotten. |
| `ai.meetings.deleted` | Forgets the copy. |
| `ai.meeting-notes.created`, `.updated` | The notes a person reviewed: summary, decisions, action items (text, owner, due), follow-ups, blockers, who reviewed. Notes that changed after a review count as new notes, so they can be kept again. |
| `ai.meeting-requests.answered` | `{ requestId, ok, meetingId, error }`: the waiting request becomes accepted (the meeting shows at once as scheduled) or failed with the reason. Heard twice, it changes nothing. |

Event the CRM sends: `crm.meeting-requests.created` with `{ title, meetUrl, scheduledAt (empty: join now), language, use, consent: true, requestedBy, link: { portal: "crm", module: "leads", id, label } }`. The AI portal must bind to it and answer with `ai.meeting-requests.answered`. A request with no answer after ten minutes can be removed and asked again.

| Route | What |
| --- | --- |
| `GET leads/:id/meetings` | The lead's meetings and requests, latest first, with the reviewed notes, what was kept on the lead and the link to open the meeting in the AI portal, and the counts per tab and how many need a review. |
| `POST leads/:id/meetings` | "Send a note taker": `{ meetUrl, consent, title?, scheduledAt?, language?, use? }`. 422 with `fields` (Google Meet link only, consent must be true, kind and language from the lists, a real time); 409 when the same meeting is already waiting; 503 when the portal runs without events. `use` is sales unless said. |
| `POST leads/:id/meetings/:meeting/keep` | `{ note?, tasks?: [{ text, dueAt?, assignedTo? }] }`: saves the reviewed notes as a manual log and each picked action item as a reminder. 409 before the notes are reviewed or when everything was kept already; each item is kept once. The lead's stage never moves by itself. |
| `GET meetings` | The Note Taker page: `bucket` (upcoming, live, completed, failed), `q`, `lead`, `notes` (all, reviewed, pending), `mine`, `page`, `pageSize`; with the count of every tab. |
| `GET meetings/:meeting` | One meeting with its notes. |
| `DELETE meeting-requests/:id` | Removes a refused request, or one with no answer for ten minutes. |

Every member of the organization may use them. MCP: `crm_lead_meetings`, `crm_list_meetings`, `crm_get_meeting_notes` (read), `crm_send_note_taker` (write, needs a yes), `crm_keep_meeting_notes`, `crm_dismiss_note_taker_request` (write, with a reason). Meetings found in a connected calendar are joined by the AI portal itself.

A meeting that names no lead is filed by who was invited (`guests` of `ai.meetings.*`: the people of the calendar event, or those typed when booking): with the first guest who is a lead, else with the contacts who have the address. The page of the contact, of their company and of their deals shows it, with the reviewed notes.

## The phone app (`server/src/leads/phone/`)

The shared DashApp phone app shows the CRM as screens this server sends (`sdui/README.md`), so a new field or button needs no new app. `GET /api/o/:org/crm/screens/*route`: Today (`home`), `leads`, `lead/:id` (details, activity, reminders, meetings, more) with its forms, `reminders`, `calendar`, `dashboard`, and `more`, where every other page of the portal is a list with a page and a form per record. Reads and writes go through the functions and routes the web pages use. The few routes under `crm/phone/` only turn a phone form's texts into what those functions take, and lists into list items.

- **Call** dials and opens the form that asks how it went: outcome, minutes, note, the stage the lead moves to, and a reminder.
- `lead/:id/quality|ask|whatsapp|files|surveys|social|website|nearby` (the lead's More tab): the score with its reasons and Recalculate; Ask AI, whose proposals are done or left out with a button; the WhatsApp chat (a plain answer within 24 hours, else an approved template); pictures with the camera; survey links to send or fill in; what they wrote on social pages and forms; the website's pages; leads within 2 to 25 km.
- `search` finds pages, leads and records of every page the person may see. `dial` calls a typed number, shows whose it is, and the last calls.
- `ask` answers about all CRM data (prompt `crm.data_assistant`, `POST`/`DELETE crm/ask`): from the dashboard's numbers, what is due, and the 40 leads and records closest to the question. The conversation is the person's own.
- `leads-many[/:words]` ticks up to 25 leads to assign, prioritise, tag or recalculate; `leads-import` takes rows pasted from a sheet with their headings (up to 500), or any text, in which AI finds the leads. Leads that are there already are filled in.
- `sends` and `send/:id` follow bulk sends: start, pause, go on, cancel, and pause everything. They are written on the web.
- Not on the phone: leads near where the person stands (the app sends no position to screens).

Times are shown and typed in the organization's time zone. A route that starts with `notetaker` belongs to the AI portal and the app asks it there; the calendar shows the way to it to people who may open that portal.

## Members and customers (known people)

A lead that is already a member or customer shows "Already a member / customer" on its page, a column and filter "Member or customer" in the leads list (member, customer, team member, not known), and in the lead MCP tools. The CRM cannot read the other portals' databases, so it keeps its own list of known people (`crm_people`: name, email address, phone, last ten digits, kind, where it came from) from their events: Admin `admin.member-profiles.*` (team member) and `admin.membership-subscribers.*` (member), Customers `customers.customers.*`, E-commerce `ecomm.customers.*` and Laundry `laundry.customers.*` (customer). Only the portal named in the event's own name may say it. A person with no email address and no phone number is not kept, and is dropped when the event no longer has them or says deleted. Marketing contacts and website subscribers are not treated as members.

A lead matches a person by any of its email addresses (lower case), else by phone (last ten digits). The match is worked out when the page is read, so it is right as soon as either side changes. A person can say by hand that two are the same person, or that an automatic match is wrong (`crm_people_links`); a lead that is deleted takes what was said with it.

| Route | What |
| --- | --- |
| `GET leads/:id/people` | `{ items, rejected }`: the people the lead is the same as (`via`: email, phone or hand) and the matches somebody turned down. The lead page (`GET leads/:id/view`) carries the same as `known`. |
| `PUT leads/:id/people` | `{ person, same }`: the person's key (`portal.module:id`) and whether it is the same person. 404 for a person the CRM does not know. |
| `GET people?q=&limit=` | Searches the known people by name, email address or phone number (two letters at least). |
| `GET leads?filters=[{"field":"known","op":"eq","value":"customer"}]` | The leads table: each row has `knownPerson` (`kind`, `label`, `count`) and `known` filters by kind or `none`. |

MCP: `crm_lead_known_people`, `crm_search_known_people` (read) and `crm_set_lead_same_person` (write, with a reason). Admin's membership subscribers have no phone number.

**Phones and last seen.** The Customers portal says when a customer was last active (`lastSeen`) and on which phones they are signed in to an app (`customers.sign-ins.*`: app and device, until it runs out or ends). Each person carries `lastSeen` and `devices` (`{ app, device }`); the leads table has the columns "Uses an app" (`devices`: `app` or `none`) and "Last seen" (`lastSeen`).

## Map search

Lead research (Leads → Lead research) has a Map search tab: a kind of business, and a circle (0.1 to 50 km) or an area drawn corner by corner on an OpenStreetMap map. `POST research/places` `{ query, lat, lng, radiusKm }` or `{ query, area: [[lat, lng], …] }`, with `page` 1 to 5, asks the organization's web search provider around it and leaves out what lies outside: `{ items, outside, page, more }`. Each place has its name, address, phone, website, rating and point, and `known` when a lead or company has its phone or website already. Picked places become leads (through the review queue, approved at once) or companies. MCP: `find_places_on_map` (read).

What was found about a business that is a lead already can go into that lead: `POST research/merge` `{ lead, candidate }` or `{ lead, company, phones, emails, website, … }` fills only what the lead has nothing for, and adds new phones and emails as contacts. In the review queue and on the map it is "Add missing details". MCP: `crm_add_missing_details`.

Contacts, deals and companies take fields the organization adds itself (Lists → Your own fields; `ownFields` in the platform README), in their form, table, filters and file import.

## Repeating research

Lead research (Leads → Lead research) has a Repeats tab: a discovery saved with how often it starts again, every 7, 14, 30 or 90 days, at most 20 per organization (`crm_research_repeats`). The first run is one period after it is saved. Each run is started as the person who set it up, with the same checks and limits as starting it by hand (two running discoveries per person, a web search provider in Integrations), and only while that person is still a member who may open the CRM; otherwise the run is skipped and says why. Every card shows the next run, the last run, the discovery it last started (Last candidates opens the queue on it) and the last error. Its owner, or an owner or admin, pauses and resumes it, changes how often (the next run moves to one period from now) or deletes it; the discoveries it started stay. The schedule `crm.research-repeats` looks every minute and starts at most five due repeats, moving each one's next date before it starts it, so two replicas never start one twice.

| Route | What |
| --- | --- |
| `GET research/repeats` | The repeats, next one first, with the allowed periods and the most an organization keeps. |
| `POST research/repeats` | `{ request, everyDays }`: the request is a discovery's, checked like one (`fields` per field on 422); 403 for somebody who is not a member, 409 at 20. |
| `PUT research/repeats/:id`, `DELETE research/repeats/:id` | `{ everyDays?, paused? }`; the person who set it up, or an owner or admin. |

MCP: `list_research_repeats` (read), `schedule_research_repeat`, `change_research_repeat` (write, with a reason) and `delete_research_repeat` (write, needs a yes). The operator cannot set one up, since a repeat runs as a member.

## Nearby tab

The lead page's Nearby tab lists the other leads around the lead, nearest first, inside a radius of 1 to 50 km (0.5 to 50 by the API and MCP), optionally of one lead type or only the shortlist. A lead sits where the table's Nearby search puts it (its map-link pin, else its area's or city's centre from the location list); a lead with no place has no Nearby list and says why. Distances are straight lines (great circle) between the two points; one marked ≈ comes from an area or a city and is approximate. "Measure by road" asks Integrations (`maps.distance`, a Google Maps or Mapbox connection, which may charge) how far the 24 nearest are by car without traffic, and adds the kilometres and minutes to the list; nothing is kept (`POST leads/:id/nearby/roads`, MCP `crm_lead_road_distances`). A street map (OpenStreetMap) shows the radius as a ring and every lead found as a point coloured by its type (shortlisted ones filled); a click opens the lead's card. Members put leads on the lead's shortlist (`crm_nearby_shortlist`, one row per pair) and download the list as CSV (name, type, stage, place, distance, phone, email, map point, shortlist). At most the nearest 300 are listed. MCP: `crm_lead_nearby` (read) and `crm_shortlist_nearby_lead` (write, with a reason). Nothing is added to the CRM.

## Tests

- `cargo test -p portal-crm`: the calculations (quality score, stages and funnel, dashboard, analytics, rules), and the
  API end to end against MongoDB (`TEST_MONGODB_URI`) with a local DNS mock.
- `npx vitest run --root portals/crm/web` from `core/platform`: the custom pages.
