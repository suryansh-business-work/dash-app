# Events between portals

Written by `node scripts/events.mjs` from every `portal.json` and the Rust of the portals, workers and engine. Do not edit it:
change the portal, run the script again. `node scripts/check-portals.mjs` fails when this file is old, or when somebody hears an
event nobody sends.

An event is named `<portal>.<module>.<what happened>`, and only that portal may send it. Every module of a portal sends
`created`, `updated`, `deleted`, `restored` for its records; below, `<portal>.<module>.*` stands for these four. In what is heard, `*` is any one word and `#` any words.

Hear the records of every portal: Analytics, Developers, Intel, Logs, Tech, Workflows. They are left out of "Heard by".

## Every portal

The engine sends these for each portal, when they apply:

| Event | What | Heard by |
| --- | --- | --- |
| `<portal>.files.created` | A file was added | AI, Uploads |
| `<portal>.files.updated` | A file was put on a record or taken off | Uploads |
| `<portal>.files.deleted` | A file is gone | Uploads |
| `<portal>.option-lists.updated` | The organization changed a list of choices | Localization |
| `<portal>.member-access.updated` | What a person may do in the portal changed |  |
| `<portal>.board-links.*` | A dashboard was shared by link, or no longer |  |
| `<portal>.usage.created` | Which pages people opened |  |
| `<portal>.presence.snapshot` | Who is here now | Admin |
| `<portal>.person-languages.updated` | A person chose a language |  |
| `<portal>.tours-seen.updated` | A person took the first tour |  |
| `<portal>.ai-requests.created` | Asks Integrations for an AI answer | AI, Integrations |
| `<portal>.lookup-requests.created` | Asks Integrations to look something up | Integrations |
| `<portal>.connection-requests.created` | Asks Integrations to do something with a connected service | Integrations |
| `<portal>.payment-requests.created` | Asks Integrations for a page to pay on | Integrations |
| `<portal>.record-action-results.created` | What became of a change Workflows asked for |  |
| `<portal>.mcp-calls.created` | An AI app used a tool | AI, MCP |
| `<portal>.mcp-tools.snapshot` | The tools of the portal | MCP |
| `<portal>.definition-requests.created` | Asks every portal for its definition |  |
| `<portal>.definition.snapshot` | The definition of the portal | Analytics, AI, Tech, Developers, Workflows, Intel |
| `<portal>.screen-texts.snapshot` | The texts of the screens | Localization |
| `<portal>.blocked-requests.created` | Requests over a limit | Tech |
| `<portal>.traffic.snapshot` | How many requests there were | Tech |
| `<portal>.pace.snapshot` | How fast it answers and how often it fails | Tech |
| `<portal>.screen-errors.created` | A page broke | Tech |
| `<portal>.server-errors.created` | The server failed at something | Tech |
| `platform.snapshot.requested` | A portal started and asks for what it missed | Admin, AI, Integrations, Marketing, Website, Finance, Legal, Tech, Localization, MCP, Time Tracker |

And each portal hears these through the engine, but not those it sends itself:

| Event | What |
| --- | --- |
| `superadmin.#` | Organizations, members and sign-ins |
| `admin.app-settings.*` | The currency and formats of an organization |
| `admin.brand.snapshot` | Logo and colours |
| `admin.screen-formats.snapshot` | How dates and numbers are written |
| `admin.role-readers.snapshot` | Who may only read |
| `localization.languages.snapshot` | Languages |
| `localization.people.snapshot` | Languages people chose |
| `localization.texts-*.snapshot` | Translations of the portal |
| `localization.text-requests.created` | Asks for the texts to translate |
| `mcp.access.snapshot` | Which AI apps may use what |
| `mcp.tool-requests.created` | Asks for the tools |
| `tech.portal-modes.snapshot` | Portals that are closed for now |
| `tech.traffic-rules.snapshot` | Limits on requests |
| `uploads.sync-requests.created` | Asks for the files |
| `workflows.record-actions.created` | A workflow changes a record |
| `*.definition-requests.created` | Asks for the definition |
| `*.person-languages.updated` | A person chose a language |
| `*.tours-seen.updated` | A person took the first tour |
| `*.option-lists.updated` | Only portals with lists of choices: a list with the same id changed |

## Admin

| Sends | What | Heard by |
| --- | --- | --- |
| `admin.member-profiles.*` | Member profiles | Admin, CRM, HR |
| `admin.member-changes.*` | Access changes | Communications |
| `admin.member-history.*` | Member history |  |
| `admin.role-history.*` | Role history |  |
| `admin.roles.*` | Roles | Admin |
| `admin.approvals.*` | Approvals | Communications, Support, HR, Bookings |
| `admin.branding.*` | Branding |  |
| `admin.app-settings.*` | App settings |  |
| `admin.upload-settings.*` | Upload settings |  |
| `admin.categories.*` | Categories |  |
| `admin.departments.*` | Departments |  |
| `admin.locations.*` | Locations |  |
| `admin.policies.*` | Policies |  |
| `admin.membership-plans.*` | Membership plans | Admin |
| `admin.membership-benefits.*` | Membership benefits | Admin |
| `admin.membership-subscribers.*` | Membership subscribers | CRM |
| `admin.badges.*` | Badges |  |
| `admin.badge-awards.*` | Badges given |  |
| `admin.partners.*` | Partners | Admin, Website, Finance |
| `admin.email-validations.*` | Email validations |  |
| `admin.app-settings.snapshot` | App settings |  |
| `admin.brand.snapshot` | Brand |  |
| `admin.code-channels.snapshot` | Code channels |  |
| `admin.contact-proofs.created` | Contact proofs |  |
| `admin.identity-documents.updated` | Identity documents |  |
| `admin.mails.created` | Mails | Communications |
| `admin.member-places.snapshot` | Member places |  |
| `admin.otp-requests.created` | OTP requests | Communications |
| `admin.partner-accounts.snapshot` | Partner accounts | Client |
| `admin.partner-answers.created` | Partner answers | Client |
| `admin.partner-applications.created` | Partner applications | Support |
| `admin.partner-forms.snapshot` | Partner forms | Client |
| `admin.partner-joined.created` | Partner joined | CRM, Support |
| `admin.pricing.snapshot` | Pricing | Website |
| `admin.role-readers.snapshot` | Role readers |  |
| `admin.screen-formats.snapshot` | Screen formats |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `admin.membership-plans.*` | Admin | Membership plans | own code |
| `admin.membership-benefits.*` | Admin | Membership benefits | own code |
| `admin.roles.*` | Admin | Roles | own code |
| `admin.member-profiles.*` | Admin | Member profiles | own code |
| `*.approval-requests.asked`, `.closed` | Every portal | Approval requests | own code |
| `*.presence.snapshot` | Every portal | Who is here now | own code |
| `legal.appeals.*` | Legal | Appeals, … | own code |
| `bookings.bookings.*` | Bookings | Bookings | own code |
| `client.partner-cases.*` | Client | Partner requests | own code |
| `admin.partners.*` | Admin | Partners | own code |
| `admin.option-lists.updated` | Admin | The organization changed a list of choices | own code |
| `superadmin.partners.requested` | Super-admin | Partners | own code |
| `communications.messages.*` | Communications | Messages | own code |
| `finance.payments.*` | Finance | Payments | own code |
| `communications.otp-logs.*` | Communications | OTP logs | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Agents

| Sends | What | Heard by |
| --- | --- | --- |
| `agents.bots.*` | Bots |  |
| `agents.numbers.*` | Numbers |  |
| `agents.contacts.*` | Contacts |  |
| `agents.messages.*` | Messages | Integrations |
| `agents.handovers.*` | Handovers |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | updates Messages; own code |
| `integrations.inbound-messages.created` | Integrations | Inbound messages | own code |
| `integrations.numbers.*` | Integrations | Numbers | own code |
| `integrations.templates.*` | Integrations | WhatsApp templates | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |

## AI

| Sends | What | Heard by |
| --- | --- | --- |
| `ai.features.*` | AI features | Integrations |
| `ai.prompts.*` | Prompts |  |
| `ai.agents.*` | Agents |  |
| `ai.usage.*` | Model calls | Analytics, Integrations |
| `ai.rate-cards.*` | Model rates | AI |
| `ai.flows.*` | Automation flows |  |
| `ai.flow-runs.*` | Flow runs |  |
| `ai.limits.*` | Limit rules | Integrations |
| `ai.limit-requests.*` | Requests for more |  |
| `ai.limit-settings.*` | Limit settings | Integrations |
| `ai.checks.*` | Upload checks |  |
| `ai.limit-alerts.*` | Limit alerts | Communications |
| `ai.flow-messages.*` | Flow messages | Communications |
| `ai.assistant-questions.*` | Questions to the assistant |  |
| `ai.assistant-handovers.*` | Handed over | Support |
| `ai.monitoring-settings.*` | Monitoring settings |  |
| `ai.meetings.*` | Meetings | CRM, Tech, Employee, Bookings |
| `ai.meeting-rules.*` | Sending rules |  |
| `ai.notetaker-settings.*` | Note Taker settings |  |
| `ai.booking-asks.created` | Booking asks | Bookings |
| `ai.meeting-deliveries.created` | Meeting deliveries | Communications |
| `ai.meeting-notes.created` | Meeting notes | CRM, Tech, Employee, Bookings |
| `ai.meeting-requests.answered` | Meeting requests | CRM, Tech, Employee, Bookings |
| `ai.notetaker-health.snapshot` | Notetaker health | Tech |
| `ai.rules.snapshot` | Rules | Integrations |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated`, `.created` | Communications | Messages | updates Limit alerts; updates Flow messages; own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `*.ai-requests.created` | Every portal | Asks Integrations for an AI answer | own code |
| `*.mcp-calls.created` | Every portal | An AI app used a tool | own code |
| `*.definition.snapshot` | Every portal | The definition of the portal | own code |
| `integrations.inbound-emails.created` | Integrations | Inbound emails | own code |
| `bookings.booking-answers.created` | Bookings | Booking answers | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `integrations.ai-models.created`, `.updated` | Integrations | AI models | own code |
| `ai.rate-cards.created`, `.updated` | AI | Model rates | own code |
| `integrations.inbound-messages.created` | Integrations | Inbound messages | own code |
| `integrations.templates.*` | Integrations | WhatsApp templates | own code |
| `integrations.numbers.*` | Integrations | Numbers | own code |
| `*.meeting-requests.created` | Every portal | Meeting requests | own code |
| `tech.notetaker.snapshot` | Tech | Notetaker | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `*.files.created` | Every portal | A file was added | own code |

## Analytics

| Sends | What | Heard by |
| --- | --- | --- |
| `analytics.goals.*` | Goals |  |
| `analytics.reports.*` | Reports |  |
| `analytics.sources.*` | Sources |  |
| `analytics.funnels.*` | Funnels |  |
| `analytics.revenue.*` | Revenue |  |
| `analytics.costs.*` | Costs |  |
| `analytics.test-runs.*` | Test runs |  |
| `analytics.alerts.*` | Alerts |  |
| `analytics.mail-subscribers.*` | Mail subscribers |  |
| `analytics.deliveries.*` | Deliveries | Communications |
| `analytics.alert-messages.*` | Slack notices | Communications |
| `analytics.chart-notes.*` | Chart notes |  |
| `analytics.screen-pictures.*` | Screen pictures |  |
| `analytics.app-downloads.imported` | App downloads |  |
| `analytics.app-downloads.recorded` | App downloads |  |
| `analytics.dashboard-readers.updated` | Dashboard readers |  |
| `analytics.data-grants.ended` | Data grants |  |
| `analytics.data-grants.given` | Data grants |  |
| `analytics.event-names.updated` | Event names |  |
| `analytics.outside-settings.updated` | Outside settings |  |
| `analytics.own-use-settings.updated` | Own use settings |  |
| `analytics.person-data.opened` | Person data |  |
| `analytics.recording-settings.updated` | Recording settings |  |
| `analytics.recordings.deleted` | Recordings |  |
| `analytics.recordings.watched` | Recordings |  |
| `analytics.replays.deleted` | Replays |  |
| `analytics.replays.watched` | Replays |  |
| `analytics.storage-limit.updated` | Storage limit |  |
| `analytics.storage.near-limit` | Storage |  |
| `analytics.target-reminders.updated` | Target reminders |  |
| `analytics.targets.updated` | Targets |  |
| `analytics.tracking-data.deleted` | Tracking data |  |
| `analytics.tracking-data.exported` | Tracking data |  |
| `analytics.tracking-settings.updated` | Tracking settings |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated`, `.created` | Communications | Messages | updates Deliveries |
| `communications.slack-messages.updated` | Communications | Slack messages | updates Slack notices |
| `finance.invoices.updated` | Finance | Invoices | makes Revenue |
| `ai.usage.created` | AI | Model calls, Which pages people opened | makes Costs |
| `#` | Every portal | Every record | keeps it |
| `*.definition.snapshot` | Every portal | The definition of the portal | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Bookings

| Sends | What | Heard by |
| --- | --- | --- |
| `bookings.services.*` | Services |  |
| `bookings.resources.*` | Team and rooms | Client, Salon |
| `bookings.places.*` | Places |  |
| `bookings.holidays.*` | Holidays |  |
| `bookings.policies.*` | Cancellation rules |  |
| `bookings.price-rules.*` | Price rules |  |
| `bookings.events.*` | Events | Client |
| `bookings.series.*` | Repeating events |  |
| `bookings.bookings.*` | Bookings | Admin, CRM, Marketing, Communications, Support, Client, Salon, Customers |
| `bookings.outcomes.*` | Results | CRM, Support |
| `bookings.ratings.*` | Ratings |  |
| `bookings.waitlist.*` | Waiting list | Communications |
| `bookings.interests.*` | Interested people |  |
| `bookings.coupons.*` | Coupons |  |
| `bookings.payments.*` | Payments and refunds | Finance |
| `bookings.notices.*` | Messages | Communications, Customers |
| `bookings.approval-requests.asked` | Approval requests | Admin |
| `bookings.approval-requests.closed` | Approval requests | Admin |
| `bookings.booking-answers.created` | Booking answers | AI |
| `bookings.meeting-requests.created` | Meeting requests | AI |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `marketing.coupons.created`, `.updated` | Marketing | Coupons | makes Coupons |
| `marketing.coupons.deleted` | Marketing | Coupons | updates Coupons |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `hr.holidays.created` | HR | Holidays | makes Holidays |
| `hr.holidays.updated`, `.deleted` | HR | Holidays | updates Holidays |
| `integrations.payments.updated` | Integrations | Payments | own code |
| `integrations.checkouts.updated` | Integrations | Checkouts | own code |
| `integrations.refunds.updated` | Integrations | Refunds | own code |
| `admin.approvals.updated` | Admin | Approvals | own code |
| `ai.booking-asks.created` | AI | Booking asks | own code |
| `salon.visits.created`, `.updated` | Salon | Services done | own code |
| `ai.meetings.created`, `.updated`, `.deleted` | AI | Meetings | own code |
| `ai.meeting-notes.created` | AI | Meeting notes | own code |
| `ai.meeting-requests.answered` | AI | Meeting requests | own code |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |
| `integrations.lookup-answers.created` | Integrations | Lookup answers | own code |

## Client

| Sends | What | Heard by |
| --- | --- | --- |
| `client.projects.*` | Projects | Finance |
| `client.milestones.*` | Milestones |  |
| `client.project-updates.*` | Project updates |  |
| `client.invoices.*` | Invoices | Finance |
| `client.payments.*` | Payments | Finance |
| `client.tickets.*` | Tickets |  |
| `client.ticket-messages.*` | Ticket messages |  |
| `client.deals.*` | Deals |  |
| `client.leads.*` | Leads |  |
| `client.campaigns.*` | Campaigns |  |
| `client.partner-cases.*` | Partner requests | Admin |
| `client.gig-requests.created` | Gig requests | Website |
| `client.mails.created` | Mails | Communications |
| `client.otp-requests.created` | OTP requests | Communications |
| `client.withdrawal-requests.created` | Withdrawal requests | Finance |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `crm.deals.*` | CRM | Deals | own code |
| `crm.leads.*` | CRM | Leads | own code |
| `marketing.campaigns.*` | Marketing | Campaigns | own code |
| `tech.payment-gateways.*` | Tech | Payment gateways | own code |
| `admin.partner-forms.snapshot` | Admin | Partner forms | own code |
| `admin.partner-accounts.snapshot` | Admin | Partner accounts | own code |
| `admin.partner-answers.created` | Admin | Partner answers | own code |
| `finance.payouts.*` | Finance | Payment releases | own code |
| `finance.withdrawals.*` | Finance | Withdrawals | own code |
| `finance.payee-wallets.snapshot` | Finance | Payee wallets | own code |
| `finance.withdrawal-requests.updated` | Finance | Withdrawal requests | own code |
| `website.gig-setup.snapshot` | Website | Gig setup | own code |
| `website.gig-posts.snapshot` | Website | Gig posts | own code |
| `legal.policies.*` | Legal | Policies, … | own code |
| `support.faqs.*` | Support | FAQs | own code |
| `support.settings.*` | Support | Settings | own code |
| `bookings.bookings.*` | Bookings | Bookings | own code |
| `bookings.resources.*` | Bookings | Team and rooms | own code |
| `bookings.events.*` | Bookings | Events | own code |
| `communications.otp-logs.*` | Communications | OTP logs | own code |

## Communications

| Sends | What | Heard by |
| --- | --- | --- |
| `communications.announcements.*` | Announcements | Employee |
| `communications.messages.*` | Messages | Admin, Analytics, Logs, AI, Integrations, CRM, Marketing, Website, Communications, Finance, Legal, Support, Tech, HR, Employee, Ecomm, Time Tracker, Bookings, Real Estate, Laundry, Salon, Customers, Dine, Fleet, Inventory |
| `communications.templates.*` | Templates |  |
| `communications.fragments.*` | Email fragments |  |
| `communications.preference-changes.*` | Mail preferences |  |
| `communications.mailboxes.*` | Mail automation |  |
| `communications.slack-channels.*` | Slack channels |  |
| `communications.slack-messages.*` | Slack messages | Analytics, Logs, Integrations, Finance, Support |
| `communications.otp-logs.*` | OTP logs | Admin, Integrations, Client, Ecomm |
| `communications.calls.*` | Calls |  |
| `communications.call-events.*` | Call events |  |
| `communications.call-numbers.*` | Call numbers |  |
| `communications.call-routes.*` | Call routing |  |
| `communications.sending-rules.*` | Sending rules |  |
| `communications.notice-rules.*` | Notice rules |  |
| `communications.code-rules.*` | Code rules |  |
| `communications.campaigns.*` | Campaigns |  |
| `communications.whatsapp-catalogue.*` | Provider templates |  |
| `communications.whatsapp-scenarios.*` | WhatsApp scenarios |  |
| `communications.warmup-mailboxes.*` | Warm-up mailboxes |  |
| `communications.provider-requests.created` | Provider requests | Integrations |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `marketing.tasks.created` | Marketing | Tasks | makes Messages |
| `support.outbox.created` | Support | Outgoing messages | makes Messages; makes Slack messages |
| `tests.alerts.created` | Tests | Slack alerts | makes Slack messages |
| `legal.notices.created` | Legal | Emails | makes Messages |
| `ecomm.notices.created` | Ecomm | Emails | makes Messages |
| `bookings.notices.created` | Bookings | Messages | makes Messages |
| `realstate.notices.created` | Real Estate | Messages | makes Messages |
| `crm.survey-mails.created` | CRM | Survey emails | makes Messages |
| `analytics.alert-messages.created` | Analytics | Slack notices | makes Slack messages |
| `website.notices.created` | Website | Emails sent | makes Messages |
| `tracker.notices.created` | Time Tracker | Emails sent | makes Messages |
| `analytics.deliveries.created` | Analytics | Deliveries | makes Messages |
| `finance.alert-messages.created` | Finance | Messages | makes Messages; makes Slack messages |
| `logs.alert-messages.created` | Logs | Raised alerts | makes Messages; makes Slack messages |
| `ai.limit-alerts.created` | AI | Limit alerts | makes Messages |
| `crm.broadcast-messages.created` | CRM | Broadcast messages | makes Messages |
| `ai.meeting-deliveries.created` | AI | Meeting deliveries | makes Messages |
| `ai.flow-messages.created` | AI | Flow messages | makes Messages |
| `integrations.templates.created`, `.updated` | Integrations | WhatsApp templates | makes Provider templates; own code |
| `integrations.deliveries.created` | Integrations | Deliveries | updates Messages; updates Slack messages; updates OTP logs; makes Calls; own code |
| `integrations.deliveries.updated` | Integrations | Deliveries | updates Messages; updates Slack messages; updates OTP logs; updates Calls; own code |
| `tech.incidents.created` | Tech | Incidents | makes Announcements |
| `laundry.notices.created` | Laundry | Messages | makes Messages |
| `customers.notices.created` | Customers | Messages | makes Messages |
| `salon.notices.created` | Salon | Messages | makes Messages |
| `dine.notices.created` | Dine | Messages | makes Messages |
| `fleet.notices.created` | Fleet | Messages | makes Messages |
| `inventory.notices.created` | Inventory | Messages | makes Messages |
| `pos.notices.created` | Counter POS | Messages | makes Messages |
| `employee.notices.created` | Employee | Notices | own code |
| `hr.candidates.updated` | HR | Candidates | own code |
| `admin.member-changes.created`, `.updated` | Admin | Access changes | own code |
| `admin.approvals.updated` | Admin | Approvals | own code |
| `integrations.alerts.created` | Integrations | Alerts | own code |
| `tech.login-verifications.updated` | Tech | Login verifications | own code |
| `tech.deletion-requests.created`, `.updated` | Tech | Account deletions | own code |
| `admin.mails.created` | Admin | Mails | own code |
| `hr.mails.created` | HR | Mails | own code |
| `tech.mails.created` | Tech | Mails | own code |
| `client.mails.created` | Client | Mails | own code |
| `marketing.mails.created` | Marketing | Mails | own code |
| `integrations.provider-answers.created` | Integrations | Provider answers | own code |
| `integrations.templates.deleted` | Integrations | WhatsApp templates | own code |
| `ecomm.orders.created`, `.updated` | Ecomm | Orders | own code |
| `bookings.bookings.created`, `.updated` | Bookings | Bookings | own code |
| `finance.invoices.created`, `.updated` | Finance | Invoices | own code |
| `support.tickets.created`, `.updated` | Support | Tickets | own code |
| `support.callbacks.created` | Support | Callback requests | own code |
| `ecomm.returns.updated` | Ecomm | Returns | own code |
| `ecomm.customers.created`, `.updated` | Ecomm | Customers | own code |
| `bookings.waitlist.updated` | Bookings | Waiting list | own code |
| `finance.failed-payments.created`, `.updated` | Finance | Failed payments | own code |
| `finance.refunds.created`, `.updated` | Finance | Refunds | own code |
| `finance.payouts.updated` | Finance | Payment releases | own code |
| `finance.withdrawals.updated` | Finance | Withdrawals | own code |
| `finance.transfers.created`, `.updated` | Finance | Send money | own code |
| `customers.customers.created`, `.updated`, `.deleted` | Customers | Customers | own code |
| `support.mailboxes.created`, `.updated`, `.deleted`, `.restored` | Support | Mailboxes | own code |
| `*.otp-requests.created` | Every portal | OTP requests | own code |
| `integrations.otp-results.created` | Integrations | OTP results | own code |
| `tests.safety-mode.created`, `.updated` | Tests | Safety mode | own code |
| `communications.messages.created`, `.updated`, `.deleted` | Communications | Messages | own code |
| `integrations.lookup-answers.created` | Integrations | Lookup answers | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |

## Counter POS

| Sends | What | Heard by |
| --- | --- | --- |
| `pos.items.*` | Items |  |
| `pos.taxes.*` | Taxes |  |
| `pos.outlets.*` | Outlets |  |
| `pos.registers.*` | Registers |  |
| `pos.staff.*` | Staff |  |
| `pos.shifts.*` | Shifts |  |
| `pos.sales.*` | Sales | Finance, Customers |
| `pos.refunds.*` | Refunds | Finance |
| `pos.refund-requests.*` | Refund requests |  |
| `pos.holds.*` | Bills on hold |  |
| `pos.devices.*` | Devices |  |
| `pos.coupons.*` | Coupons |  |
| `pos.offers.*` | Offers |  |
| `pos.settings.*` | Settings |  |
| `pos.tables.*` | Tables |  |
| `pos.orders.*` | Orders | Customers |
| `pos.tickets.*` | Kitchen tickets |  |
| `pos.requests.*` | Calls and tasks |  |
| `pos.sessions.*` | Table visits |  |
| `pos.notices.*` | Messages | Communications, Customers |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `ecomm.products.created` | Ecomm | Products | makes Items |
| `ecomm.products.updated` | Ecomm | Products | makes Items; updates Items |
| `ecomm.products.deleted` | Ecomm | Products | updates Items |
| `marketing.coupons.created`, `.updated` | Marketing | Coupons | makes Coupons |
| `marketing.coupons.deleted` | Marketing | Coupons | updates Coupons |
| `integrations.checkouts.updated` | Integrations | Checkouts | own code |
| `integrations.payments.updated` | Integrations | Payments | own code |
| `integrations.refunds.updated` | Integrations | Refunds | own code |

## CRM

| Sends | What | Heard by |
| --- | --- | --- |
| `crm.leads.*` | Leads | Marketing, Website, Finance, Client |
| `crm.companies.*` | Companies |  |
| `crm.deals.*` | Deals | CRM, Finance, Legal, Client, Customers |
| `crm.activities.*` | Activities |  |
| `crm.contacts.*` | Contacts | Finance, Customers |
| `crm.calls.*` | Calls | Integrations |
| `crm.reminders.*` | Reminders |  |
| `crm.email-templates.*` | Email templates |  |
| `crm.call-scripts.*` | Call scripts |  |
| `crm.email-assets.*` | Email brand library |  |
| `crm.broadcasts.*` | Broadcasts |  |
| `crm.broadcast-messages.*` | Broadcast messages | Communications |
| `crm.survey-mails.*` | Survey emails | Communications, Support |
| `crm.lead-research.*` | Lead research |  |
| `crm.email-checks.*` | Email checks |  |
| `crm.services-offered.*` | Services offered |  |
| `crm.option-lists.*` | Option lists |  |
| `crm.option-list-values.*` | Option list entries |  |
| `crm.meeting-requests.created` | Meeting requests | AI |
| `crm.survey-answers.created` | Survey answers |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `website.submissions.created` | Website | Contact submissions | makes Leads |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | updates Calls; own code |
| `communications.messages.created`, `.updated` | Communications | Messages | updates Survey emails; updates Broadcast messages |
| `salon.clients.created` | Salon | Clients | makes Contacts |
| `laundry.customers.created` | Laundry | Customers | makes Contacts |
| `realstate.buyers.created` | Real Estate | Buyers | makes Contacts |
| `marketing.inbox.*` | Marketing | Social inbox | own code |
| `website.submissions.*` | Website | Contact submissions | own code |
| `marketing.campaign-recipients.*` | Marketing | Campaign recipients | own code |
| `integrations.inbound-emails.created` | Integrations | Inbound emails | own code |
| `marketing.website-leads.*` | Marketing | Website leads | own code |
| `marketing.chat-leads.created` | Marketing | Chat leads | own code |
| `support.chats.updated`, `.*` | Support | Chats | own code |
| `admin.partner-joined.created` | Admin | Partner joined | own code |
| `bookings.outcomes.*` | Bookings | Results | own code |
| `bookings.bookings.*` | Bookings | Bookings | own code |
| `integrations.inbound-messages.created` | Integrations | Inbound messages | own code |
| `integrations.templates.*` | Integrations | WhatsApp templates | own code |
| `integrations.inbound-calls.created`, `.updated` | Integrations | Inbound calls | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `crm.deals.*` | CRM | Deals | own code |
| `mobile.apps.*` | Mobile Apps | Apps | own code |
| `support.tickets.*` | Support | Tickets | own code |
| `finance.invoices.*` | Finance | Invoices | own code |
| `finance.payments.*` | Finance | Payments | own code |
| `finance.refunds.*` | Finance | Refunds | own code |
| `tracker.projects.*` | Time Tracker | Projects | own code |
| `legal.contracts.*` | Legal | Contracts, … | own code |
| `legal.signature-requests.*` | Legal | Signature requests, … | own code |
| `ai.meetings.*` | AI | Meetings | own code |
| `ai.meeting-notes.*` | AI | Meeting notes | own code |
| `ai.meeting-requests.*` | AI | Meeting requests | own code |
| `admin.member-profiles.*` | Admin | Member profiles | own code |
| `admin.membership-subscribers.*` | Admin | Membership subscribers | own code |
| `ecomm.customers.*` | Ecomm | Customers | own code |
| `laundry.customers.*` | Laundry | Customers | own code |
| `customers.customers.*` | Customers | Customers | own code |
| `customers.sign-ins.*` | Customers | App sign-ins | own code |
| `integrations.lookup-answers.created` | Integrations | Lookup answers | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |

## Customers

| Sends | What | Heard by |
| --- | --- | --- |
| `customers.customers.*` | Customers | CRM, Marketing, Communications, Finance |
| `customers.activity.*` | Timeline |  |
| `customers.points.*` | Points |  |
| `customers.rewards.*` | Rewards |  |
| `customers.vouchers.*` | Vouchers |  |
| `customers.referrals.*` | Friends |  |
| `customers.segments.*` | Segments |  |
| `customers.feedback.*` | Feedback |  |
| `customers.places.*` | Places |  |
| `customers.review-links.*` | Review links |  |
| `customers.reviews.*` | Reviews |  |
| `customers.complaints.*` | Complaints |  |
| `customers.sign-ins.*` | App sign-ins | CRM, Support, Ecomm, Bookings, Real Estate, Laundry, Salon, Customers, Dine |
| `customers.account-deletions.*` | Account deletions | Tech |
| `customers.notices.*` | Messages | Communications |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `ecomm.orders.created`, `.updated` | Ecomm | Orders | own code |
| `pos.sales.created`, `.updated` | Counter POS | Sales | own code |
| `laundry.orders.created`, `.updated` | Laundry | Orders | own code |
| `salon.appointments.created`, `.updated` | Salon | Appointments | own code |
| `bookings.bookings.created`, `.updated` | Bookings | Bookings | own code |
| `dine.orders.created`, `.updated` | Dine | Orders | own code |
| `fleet.jobs.created`, `.updated` | Fleet | Jobs | own code |
| `support.tickets.created`, `.updated` | Support | Tickets | own code |
| `realstate.buyers.created`, `.updated` | Real Estate | Buyers | own code |
| `laundry.customers.created`, `.updated` | Laundry | Customers | own code |
| `salon.clients.created`, `.updated` | Salon | Clients | own code |
| `ecomm.customers.created`, `.updated` | Ecomm | Customers | own code |
| `pos.orders.created`, `.updated` | Counter POS | Orders | own code |
| `ecomm.reviews.created`, `.updated` | Ecomm | Reviews | own code |
| `crm.contacts.created`, `.updated`, `.deleted`, `.restored` | CRM | Contacts | own code |
| `crm.deals.created`, `.updated` | CRM | Deals | own code |
| `ecomm.notices.created` | Ecomm | Emails | own code |
| `laundry.notices.created` | Laundry | Messages | own code |
| `dine.notices.created` | Dine | Messages | own code |
| `pos.notices.created` | Counter POS | Messages | own code |
| `fleet.notices.created` | Fleet | Messages | own code |
| `salon.notices.created` | Salon | Messages | own code |
| `bookings.notices.created` | Bookings | Messages | own code |
| `realstate.notices.created` | Real Estate | Messages | own code |
| `dine.reservations.created`, `.updated` | Dine | Reservations | own code |
| `realstate.bookings.created`, `.updated` | Real Estate | Bookings | own code |
| `tech.deletion-requests.created`, `.updated` | Tech | Account deletions | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Developers

| Sends | What | Heard by |
| --- | --- | --- |
| `developers.api-clients.*` | API clients |  |
| `developers.api-keys.*` | API keys |  |
| `developers.api-requests.*` | API requests |  |
| `developers.webhooks.*` | Webhooks |  |
| `developers.webhook-deliveries.*` | Webhook deliveries |  |
| `developers.incoming-events.*` | Incoming events | Fleet |
| `developers.integrations.*` | Integrations |  |
| `developers.integration-logs.*` | Integration logs |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `*.*.created`, `.updated`, `.deleted`, `.restored` | Every portal | Every record | own code |
| `*.definition.snapshot` | Every portal | The definition of the portal | own code |

## Dine

| Sends | What | Heard by |
| --- | --- | --- |
| `dine.branches.*` | Restaurants | Fleet |
| `dine.tables.*` | Tables |  |
| `dine.dishes.*` | Menu |  |
| `dine.choices.*` | Sizes and extras |  |
| `dine.ingredients.*` | Ingredients |  |
| `dine.recipes.*` | Recipes |  |
| `dine.orders.*` | Orders | Finance, Customers, Fleet |
| `dine.lines.*` | Order lines |  |
| `dine.tickets.*` | Kitchen tickets |  |
| `dine.payments.*` | Payments | Finance |
| `dine.reservations.*` | Reservations | Customers |
| `dine.usage.*` | Ingredients used | Inventory |
| `dine.notices.*` | Messages | Communications, Customers |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `integrations.checkouts.updated` | Integrations | Checkouts | own code |
| `integrations.payments.updated` | Integrations | Payments | own code |
| `fleet.jobs.created`, `.updated` | Fleet | Jobs | own code |
| `inventory.items.created`, `.updated` | Inventory | Items | own code |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |

## Ecomm

| Sends | What | Heard by |
| --- | --- | --- |
| `ecomm.products.*` | Products | Counter POS |
| `ecomm.categories.*` | Categories |  |
| `ecomm.brands.*` | Brands |  |
| `ecomm.stock-movements.*` | Stock movements |  |
| `ecomm.orders.*` | Orders | Marketing, Communications, Finance, Support, Customers |
| `ecomm.payments.*` | Payments and refunds | Finance |
| `ecomm.returns.*` | Returns | Communications, Finance |
| `ecomm.customers.*` | Customers | CRM, Communications, Finance, Customers |
| `ecomm.reviews.*` | Reviews | Marketing, Customers |
| `ecomm.loyalty-entries.*` | Points |  |
| `ecomm.shipping-rates.*` | Shipping rates |  |
| `ecomm.tax-rates.*` | Tax rates |  |
| `ecomm.filters.*` | Filters |  |
| `ecomm.collections.*` | Collections |  |
| `ecomm.pages.*` | Shop pages |  |
| `ecomm.coupons.*` | Coupons |  |
| `ecomm.stock-alerts.*` | Back in stock |  |
| `ecomm.notices.*` | Emails | Communications, Customers |
| `ecomm.gift-designs.*` | Gift card designs |  |
| `ecomm.occasions.*` | Occasions |  |
| `ecomm.newsletter-signups.created` | Newsletter signups | Website |
| `ecomm.otp-requests.created` | OTP requests | Communications |
| `ecomm.questions.created` | Questions | Support |
| `ecomm.shipping-requests.created` | Shipping requests | Integrations |
| `ecomm.vendor-payouts.created` | Vendor payouts | Finance |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `marketing.coupons.created`, `.updated` | Marketing | Coupons | makes Coupons |
| `marketing.coupons.deleted` | Marketing | Coupons | updates Coupons |
| `communications.messages.updated` | Communications | Messages | updates Emails |
| `integrations.shipping-answers.created` | Integrations | Shipping answers | own code |
| `integrations.shipments.created`, `.updated` | Integrations | Parcels | own code |
| `integrations.slots.created`, `.updated` | Integrations | Status by kind | own code |
| `integrations.alerts.created` | Integrations | Alerts | own code |
| `integrations.checkouts.updated` | Integrations | Checkouts | own code |
| `integrations.payments.updated` | Integrations | Payments | own code |
| `integrations.refunds.updated` | Integrations | Refunds | own code |
| `communications.otp-logs.created`, `.updated` | Communications | OTP logs | own code |
| `finance.payouts.created`, `.updated` | Finance | Payment releases | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Employee

| Sends | What | Heard by |
| --- | --- | --- |
| `employee.profiles.*` | My record | HR |
| `employee.leave-requests.*` | Leave | HR |
| `employee.payslips.*` | Payslips |  |
| `employee.pay-structures.*` | Salary structure |  |
| `employee.bank-changes.*` | Bank account | HR |
| `employee.targets.*` | Targets | HR |
| `employee.expense-claims.*` | Expense claims | Finance, Employee |
| `employee.requests.*` | Requests | HR, Employee |
| `employee.holidays.*` | Holidays |  |
| `employee.leave-types.*` | Leave types |  |
| `employee.work-rules.*` | Work rules |  |
| `employee.goals.*` | Goals | HR |
| `employee.reviews.*` | Reviews | HR |
| `employee.trainings.*` | Trainings | HR |
| `employee.documents.*` | Documents and benefits |  |
| `employee.attendance.*` | Attendance | HR |
| `employee.checklists.*` | Checklists | HR |
| `employee.delegations.*` | Handed over approvals |  |
| `employee.tickets.*` | Help tickets |  |
| `employee.notices.*` | Notices | Communications |
| `employee.about-me.updated` | About me | HR |
| `employee.meeting-requests.created` | Meeting requests | AI |
| `employee.paper-signatures.created` | Paper signatures | Legal |
| `employee.policy-acceptances.created` | Policy acceptances | Legal, HR |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `hr.goals.created`, `.updated` | HR | Goals | makes Goals |
| `hr.goals.deleted` | HR | Goals | updates Goals |
| `hr.reviews.created`, `.updated` | HR | Reviews | makes Reviews |
| `hr.reviews.deleted` | HR | Reviews | updates Reviews |
| `hr.trainings.created`, `.updated` | HR | Trainings | makes Trainings |
| `hr.trainings.deleted` | HR | Trainings | updates Trainings |
| `hr.documents.created` | HR | Documents and benefits | makes Documents and benefits |
| `hr.documents.updated` | HR | Documents and benefits | makes Documents and benefits; updates Documents and benefits |
| `hr.documents.deleted` | HR | Documents and benefits | updates Documents and benefits |
| `hr.employees.created`, `.updated` | HR | Employees | makes My record |
| `hr.leave.updated` | HR | Leave | updates Leave |
| `hr.payroll-lines.updated` | HR | Salary lines | makes Payslips |
| `hr.bank-requests.updated` | HR | Bank changes | updates Bank account |
| `hr.targets.created`, `.updated` | HR | Targets | makes Targets |
| `hr.holidays.created`, `.updated` | HR | Holidays | makes Holidays |
| `hr.holidays.deleted` | HR | Holidays | updates Holidays |
| `hr.leave-types.created`, `.updated` | HR | Leave types | makes Leave types |
| `hr.compensation.created`, `.updated` | HR | Compensation | makes Salary structure |
| `hr.compensation.deleted` | HR | Compensation | updates Salary structure |
| `hr.settings.created`, `.updated` | HR | Settings | makes Work rules |
| `finance.expenses.updated` | Finance | Employee expenses | updates Expense claims |
| `hr.payroll-runs.created`, `.updated` | HR | Payroll runs | own code |
| `hr.notices.created` | HR | Notices | own code |
| `workflows.notices.created` | Workflows | App notices | own code |
| `communications.messages.created` | Communications | Messages | own code |
| `hr.attendance.created`, `.updated`, `.deleted` | HR | Attendance | own code |
| `hr.checklists.created`, `.updated`, `.deleted` | HR | Checklists | own code |
| `ai.meetings.created`, `.updated`, `.deleted` | AI | Meetings | own code |
| `ai.meeting-notes.created` | AI | Meeting notes | own code |
| `ai.meeting-requests.answered` | AI | Meeting requests | own code |
| `communications.announcements.created`, `.updated`, `.deleted` | Communications | Announcements | own code |
| `hr.announcements.created`, `.updated`, `.deleted` | HR | Announcements | own code |
| `hr.people-details.updated` | HR | People details | own code |
| `hr.exits.updated` | HR | Exits | own code |
| `legal.policies.created`, `.updated`, `.deleted`, `.snapshot` | Legal | Policies | own code |
| `legal.signature-requests.created`, `.updated`, `.deleted`, `.snapshot` | Legal | Signature requests | own code |
| `legal.acceptances.created`, `.snapshot` | Legal | Acceptances | own code |
| `legal.papers-to-sign.snapshot` | Legal | …, Papers to sign | own code |
| `legal.paper-signatures.refused` | Legal | Paper signatures | own code |
| `tracker.daily-totals.created`, `.updated`, `.deleted` | Time Tracker | Daily totals | own code |
| `tracker.pay-rates.updated` | Time Tracker | Pay rates | own code |
| `employee.requests.created`, `.updated` | Employee | Requests | own code |
| `employee.expense-claims.created` | Employee | Expense claims | own code |

## Finance

| Sends | What | Heard by |
| --- | --- | --- |
| `finance.invoices.*` | Invoices | Analytics, CRM, Communications, Finance, Time Tracker |
| `finance.expenses.*` | Employee expenses | Finance, Employee, Inventory |
| `finance.budgets.*` | Budgets | Finance |
| `finance.ledger.*` | Ledger | Finance |
| `finance.expense-options.*` | Expense settings | Finance |
| `finance.payments.*` | Payments | Admin, CRM, Marketing, Finance, Support |
| `finance.failed-payments.*` | Failed payments | Communications, Finance |
| `finance.refunds.*` | Refunds | CRM, Communications, Finance, Support |
| `finance.payouts.*` | Payment releases | Communications, Finance, Client, Ecomm, Laundry, Salon |
| `finance.partner-rates.*` | Partner commissions |  |
| `finance.withdrawals.*` | Withdrawals | Communications, Finance, Client |
| `finance.transfers.*` | Send money | Communications, Finance |
| `finance.payroll.*` | Payroll | Finance, HR |
| `finance.salaries.*` | Salaries | Finance, HR |
| `finance.rental-items.*` | Things for rent | Finance |
| `finance.rentals.*` | Rented items | Finance |
| `finance.settings.*` | Finance settings | Finance |
| `finance.alert-rules.*` | Alert settings | Finance |
| `finance.alert-messages.*` | Messages | Communications |
| `finance.profit-scenarios.*` | Profit scenarios |  |
| `finance.payee-wallets.snapshot` | Payee wallets | Client |
| `finance.payout-accounts.updated` | Payout accounts |  |
| `finance.withdrawal-requests.updated` | Withdrawal requests | Client |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `admin.partners.created`, `.updated` | Admin | Partners | makes Partner commissions |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `communications.slack-messages.updated` | Communications | Slack messages | updates Messages |
| `crm.deals.updated` | CRM | Deals | makes Invoices; own code |
| `employee.expense-claims.created`, `.updated` | Employee | Expense claims | makes Employee expenses |
| `hr.payroll-runs.updated` | HR | Payroll runs | makes Payroll |
| `laundry.orders.created`, `.updated` | Laundry | Orders | makes Invoices |
| `inventory.purchase-orders.updated` | Inventory | Purchase orders | makes Employee expenses; updates Employee expenses |
| `inventory.supplier-invoices.updated` | Inventory | Supplier invoices | makes Employee expenses |
| `fleet.settlements.created` | Fleet | Settlements | makes Payment releases |
| `laundry.wages.updated` | Laundry | Piece wages | makes Payment releases |
| `salon.commissions.updated` | Salon | Commission sheets | makes Payment releases |
| `salon.payments.created` | Salon | Payments | makes Payments |
| `dine.payments.created` | Dine | Payments | makes Payments; own code |
| `pos.sales.created` | Counter POS | Sales | makes Payments; own code |
| `pos.refunds.created` | Counter POS | Refunds | makes Refunds |
| `finance.payments.*` | Finance | Payments | own code |
| `finance.refunds.*` | Finance | Refunds | own code |
| `finance.failed-payments.*` | Finance | Failed payments | own code |
| `finance.invoices.*` | Finance | Invoices | own code |
| `finance.payouts.*` | Finance | Payment releases | own code |
| `finance.withdrawals.*` | Finance | Withdrawals | own code |
| `finance.transfers.*` | Finance | Send money | own code |
| `finance.payroll.*` | Finance | Payroll | own code |
| `finance.salaries.*` | Finance | Salaries | own code |
| `finance.rentals.*` | Finance | Rented items | own code |
| `finance.rental-items.*` | Finance | Things for rent | own code |
| `finance.ledger.*` | Finance | Ledger | own code |
| `finance.expenses.*` | Finance | Employee expenses | own code |
| `finance.expense-options.*` | Finance | Expense settings | own code |
| `finance.budgets.*` | Finance | Budgets | own code |
| `finance.settings.*` | Finance | Finance settings | own code |
| `finance.alert-rules.*` | Finance | Alert settings | own code |
| `bookings.payments.created` | Bookings | Payments and refunds | own code |
| `client.invoices.created`, `.updated` | Client | Invoices | own code |
| `client.payments.created`, `.updated` | Client | Payments | own code |
| `ecomm.orders.created`, `.updated`, `.deleted`, `.restored` | Ecomm | Orders | own code |
| `ecomm.payments.created` | Ecomm | Payments and refunds | own code |
| `ecomm.returns.created`, `.updated` | Ecomm | Returns | own code |
| `ecomm.vendor-payouts.created` | Ecomm | Vendor payouts | own code |
| `integrations.checkouts.updated` | Integrations | Checkouts | own code |
| `integrations.payments.updated` | Integrations | Payments | own code |
| `integrations.refunds.updated` | Integrations | Refunds | own code |
| `integrations.payouts.updated` | Integrations | Payouts | own code |
| `integrations.account-checks.updated` | Integrations | Account checks | own code |
| `integrations.settlements.created` | Integrations | Settlements | own code |
| `integrations.payment-answers.created` | Integrations | Payment answers | own code |
| `hr.payroll-lines.*` | HR | Salary lines | own code |
| `tracker.invoice-requests.created` | Time Tracker | Invoice drafts | own code |
| `client.withdrawal-requests.created` | Client | Withdrawal requests | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `crm.contacts.created`, `.updated`, `.deleted`, `.restored` | CRM | Contacts | own code |
| `crm.deals.created`, `.deleted`, `.restored` | CRM | Deals | own code |
| `client.projects.created`, `.updated`, `.deleted`, `.restored` | Client | Projects | own code |
| `crm.leads.created`, `.updated`, `.deleted`, `.restored` | CRM | Leads | own code |
| `customers.customers.created`, `.updated`, `.deleted`, `.restored` | Customers | Customers | own code |
| `ecomm.customers.created`, `.updated`, `.deleted`, `.restored` | Ecomm | Customers | own code |
| `dine.orders.created`, `.updated`, `.deleted`, `.restored` | Dine | Orders | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Fleet

| Sends | What | Heard by |
| --- | --- | --- |
| `fleet.riders.*` | Riders |  |
| `fleet.zones.*` | Zones |  |
| `fleet.fees.*` | Fees |  |
| `fleet.jobs.*` | Jobs | Customers, Dine |
| `fleet.stops.*` | Stops |  |
| `fleet.offers.*` | Offers |  |
| `fleet.earnings.*` | Earnings |  |
| `fleet.settlements.*` | Settlements | Finance |
| `fleet.notices.*` | Messages | Communications, Customers |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `dine.branches.created`, `.updated` | Dine | Restaurants | own code |
| `dine.orders.created`, `.updated` | Dine | Orders | own code |
| `developers.incoming-events.created` | Developers | Incoming events | own code |

## HR

| Sends | What | Heard by |
| --- | --- | --- |
| `hr.employees.*` | Employees | Employee, Laundry |
| `hr.employee-history.*` | Employee history |  |
| `hr.compensation.*` | Compensation | Employee |
| `hr.team-structures.*` | Team structures |  |
| `hr.team-seats.*` | Seats |  |
| `hr.candidates.*` | Candidates | Communications |
| `hr.reviews.*` | Reviews | Employee |
| `hr.targets.*` | Targets | Employee |
| `hr.goals.*` | Goals | Employee |
| `hr.trainings.*` | Trainings | Employee |
| `hr.documents.*` | Documents and benefits | Employee |
| `hr.attendance.*` | Attendance | Employee |
| `hr.leave.*` | Leave | Employee, Time Tracker |
| `hr.leave-types.*` | Leave types | Employee |
| `hr.holidays.*` | Holidays | Employee, Time Tracker, Bookings |
| `hr.leave-adjustments.*` | Leave adjustments |  |
| `hr.payroll-runs.*` | Payroll runs | Finance, Employee |
| `hr.payroll-lines.*` | Salary lines | Finance, Employee |
| `hr.bank-requests.*` | Bank changes | Employee |
| `hr.settings.*` | Settings | Employee |
| `hr.announcements.*` | Announcements | Employee |
| `hr.approval-requests.asked` | Approval requests | Admin |
| `hr.approval-requests.closed` | Approval requests | Admin |
| `hr.checklists.*` | Checklists | Employee |
| `hr.exits.updated` | Exits | Employee |
| `hr.legal-assignments.created` | Legal assignments | Legal |
| `hr.legal-assignments.updated` | Legal assignments | Legal |
| `hr.mails.created` | Mails | Communications |
| `hr.notices.created` | Notices | Employee |
| `hr.people-details.updated` | People details | Employee, Time Tracker |
| `hr.work-arrangements.updated` | Work arrangements | Time Tracker |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `website.applications.created` | Website | Job applications | makes Candidates |
| `finance.payroll.updated` | Finance | Payroll | updates Payroll runs |
| `finance.salaries.updated` | Finance | Salaries | updates Salary lines |
| `employee.leave-requests.created` | Employee | Leave | makes Leave; own code |
| `employee.leave-requests.updated` | Employee | Leave | updates Leave; makes Leave; own code |
| `employee.bank-changes.created` | Employee | Bank account | makes Bank changes |
| `employee.targets.updated` | Employee | Targets | updates Targets |
| `employee.goals.updated` | Employee | Goals | updates Goals |
| `employee.trainings.updated` | Employee | Trainings | updates Trainings |
| `employee.reviews.updated` | Employee | Reviews | updates Reviews |
| `employee.bank-changes.updated` | Employee | Bank account | own code |
| `employee.profiles.updated` | Employee | My record | own code |
| `employee.checklists.updated` | Employee | Checklists | own code |
| `employee.about-me.updated` | Employee | About me | own code |
| `communications.messages.updated` | Communications | Messages | own code |
| `admin.approvals.updated` | Admin | Approvals | own code |
| `employee.attendance.created`, `.updated` | Employee | Attendance | own code |
| `tracker.attendance.created`, `.updated` | Time Tracker | Attendance | own code |
| `legal.documents.*` | Legal | Documents, … | own code |
| `legal.contracts.*` | Legal | Contracts, … | own code |
| `legal.policies.*` | Legal | Policies, … | own code |
| `legal.signature-requests.*` | Legal | Signature requests, … | own code |
| `legal.paper-groups.*` | Legal | Groups of papers, … | own code |
| `employee.policy-acceptances.created` | Employee | Policy acceptances | own code |
| `admin.member-profiles.*` | Admin | Member profiles | own code |
| `employee.requests.*` | Employee | Requests | own code |

## Integrations

| Sends | What | Heard by |
| --- | --- | --- |
| `integrations.deliveries.*` | Deliveries | Admin, Analytics, Logs, AI, CRM, Marketing, Website, Communications, Finance, Legal, Support, Tech, Ecomm, Workflows, Agents, Intel, Localization, Laundry, Customers |
| `integrations.templates.*` | WhatsApp templates | AI, CRM, Marketing, Communications, Agents |
| `integrations.tests.*` | Test log |  |
| `integrations.slots.*` | Status by kind | Ecomm |
| `integrations.requests.*` | Requests |  |
| `integrations.alerts.*` | Alerts | Communications, Support, Ecomm |
| `integrations.message-rates.*` | Message prices | Marketing |
| `integrations.ai-models.*` | AI models | AI, Marketing |
| `integrations.shipments.*` | Parcels | Ecomm |
| `integrations.account-checks.updated` | Account checks | Finance |
| `integrations.ai-answers.created` | AI answers | Admin, Analytics, AI, CRM, Marketing, Website, Communications, Finance, Legal, Support, Tech, Ecomm, Workflows, Agents, Intel, Localization, Laundry, Customers |
| `integrations.checkouts.updated` | Checkouts | Finance, Ecomm, Bookings, Laundry, Counter POS, Dine |
| `integrations.connection-answers.created` | Connection answers | Admin, AI, CRM, Marketing, Website, Finance, Support, Tech, Ecomm, Uploads, Tests, Customers, Mobile Apps |
| `integrations.inbound-calls.created` | Inbound calls | CRM |
| `integrations.inbound-calls.updated` | Inbound calls | CRM |
| `integrations.inbound-emails.created` | Inbound emails | AI, CRM, Marketing, Support |
| `integrations.inbound-messages.created` | Inbound messages | AI, CRM, Marketing, Agents |
| `integrations.lookup-answers.created` | Lookup answers | CRM, Marketing, Communications, Support, Bookings |
| `integrations.numbers.*` | Numbers | AI, Agents |
| `integrations.numbers.created` | Numbers | AI, Agents |
| `integrations.numbers.deleted` | Numbers | AI, Agents |
| `integrations.numbers.updated` | Numbers | AI, Agents |
| `integrations.otp-results.created` | OTP results | Communications |
| `integrations.payment-answers.created` | Payment answers | Finance |
| `integrations.payments.updated` | Payments | Finance, Ecomm, Bookings, Laundry, Counter POS, Dine |
| `integrations.payouts.updated` | Payouts | Finance |
| `integrations.post-removal-answers.created` | Post removal answers | Marketing |
| `integrations.provider-answers.created` | Provider answers | Communications |
| `integrations.push-tokens.expired` | Push tokens | Marketing |
| `integrations.refunds.updated` | Refunds | Finance, Ecomm, Bookings, Counter POS |
| `integrations.settlements.created` | Settlements | Finance |
| `integrations.shipping-answers.created` | Shipping answers | Ecomm |
| `integrations.social-accounts.updated` | Social accounts | Marketing |
| `integrations.social-ads.updated` | Social ads | Marketing |
| `integrations.social-answers.created` | Social answers | Marketing |
| `integrations.social-comments.created` | Social comments | Marketing |
| `integrations.social-mentions.created` | Social mentions | Marketing |
| `integrations.social-messages.created` | Social messages | Marketing |
| `integrations.social-posts.updated` | Social posts | Marketing |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.created`, `.updated`, `.deleted` | Communications | Messages | own code |
| `workflows.messages.created`, `.updated`, `.deleted` | Workflows | Messages | own code |
| `agents.messages.created`, `.updated`, `.deleted` | Agents | Messages | own code |
| `communications.slack-messages.created`, `.updated`, `.deleted` | Communications | Slack messages | own code |
| `communications.otp-logs.created`, `.updated`, `.deleted` | Communications | OTP logs | own code |
| `crm.calls.created`, `.updated`, `.deleted` | CRM | Calls | own code |
| `marketing.posts.created`, `.updated`, `.deleted` | Marketing | Social posts | own code |
| `tech.slack-messages.created` | Tech | Slack messages | own code |
| `*.ai-requests.created` | Every portal | Asks Integrations for an AI answer | own code |
| `*.lookup-requests.created` | Every portal | Asks Integrations to look something up | own code |
| `*.shipping-requests.created` | Every portal | Shipping requests | own code |
| `*.payment-requests.created` | Every portal | Asks Integrations for a page to pay on | own code |
| `marketing.post-removals.created` | Marketing | Post removals | own code |
| `marketing.social-requests.created` | Marketing | Social requests | own code |
| `communications.provider-requests.created` | Communications | Provider requests | own code |
| `*.connection-requests.created` | Every portal | Asks Integrations to do something with a connected service | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `marketing.customer-notifications.created` | Marketing | Customer notifications | own code |
| `marketing.push-devices.created`, `.updated`, `.deleted`, `.restored` | Marketing | Push devices | own code |
| `ai.features.created`, `.updated`, `.deleted`, `.restored` | AI | AI features | own code |
| `ai.limits.created`, `.updated`, `.deleted`, `.restored` | AI | Limit rules | own code |
| `ai.limit-settings.created`, `.updated`, `.deleted`, `.restored` | AI | Limit settings | own code |
| `ai.usage.created`, `.updated` | AI | Model calls, Which pages people opened | own code |
| `ai.rules.snapshot` | AI | Rules | own code |

## Intel

| Sends | What | Heard by |
| --- | --- | --- |
| `intel.questions.*` | Questions |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `*.*.created`, `.updated`, `.deleted`, `.restored`, `.snapshot` | Every portal | Every record | own code |
| `*.definition.snapshot` | Every portal | The definition of the portal | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Inventory

| Sends | What | Heard by |
| --- | --- | --- |
| `inventory.items.*` | Items | Dine |
| `inventory.stores.*` | Stores |  |
| `inventory.suppliers.*` | Suppliers |  |
| `inventory.supplier-contacts.*` | Supplier sign-ins |  |
| `inventory.stock-levels.*` | Stock levels |  |
| `inventory.moves.*` | Stock movements |  |
| `inventory.purchase-orders.*` | Purchase orders | Finance |
| `inventory.purchase-lines.*` | Purchase lines |  |
| `inventory.supplier-invoices.*` | Supplier invoices | Finance |
| `inventory.counts.*` | Stock counts |  |
| `inventory.count-lines.*` | Counted items |  |
| `inventory.notices.*` | Messages | Communications |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `dine.usage.created` | Dine | Ingredients used, Which pages people opened | own code |
| `finance.expenses.updated` | Finance | Employee expenses | own code |

## Laundry

| Sends | What | Heard by |
| --- | --- | --- |
| `laundry.branches.*` | Branches |  |
| `laundry.fabrics.*` | Fabrics |  |
| `laundry.garments.*` | Garment catalogue |  |
| `laundry.services.*` | Services |  |
| `laundry.rates.*` | Rates |  |
| `laundry.customers.*` | Customers | CRM, Customers |
| `laundry.plans.*` | Subscription packages |  |
| `laundry.subscriptions.*` | Subscriptions |  |
| `laundry.orders.*` | Orders | Finance, Customers |
| `laundry.items.*` | Garments |  |
| `laundry.batches.*` | Batches |  |
| `laundry.machines.*` | Machines |  |
| `laundry.maintenance.*` | Maintenance |  |
| `laundry.consumables.*` | Consumables |  |
| `laundry.staff.*` | Workers and riders |  |
| `laundry.wages.*` | Piece wages | Finance |
| `laundry.issues.*` | Quality and claims |  |
| `laundry.trips.*` | Pickups and deliveries |  |
| `laundry.transfers.*` | Branch transfers |  |
| `laundry.notices.*` | Messages | Communications, Customers |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `hr.employees.created` | HR | Employees | makes Workers and riders |
| `hr.employees.updated` | HR | Employees | updates Workers and riders |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `finance.payouts.updated` | Finance | Payment releases | updates Piece wages |
| `integrations.checkouts.updated` | Integrations | Checkouts | own code |
| `integrations.payments.updated` | Integrations | Payments | own code |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Legal

| Sends | What | Heard by |
| --- | --- | --- |
| `legal.documents.*` | Documents | HR |
| `legal.document-versions.*` | Document versions |  |
| `legal.contracts.*` | Contracts | CRM, HR |
| `legal.policies.*` | Policies | HR, Employee, Client, Time Tracker |
| `legal.policy-versions.*` | Policy versions |  |
| `legal.acceptances.*` | Acceptances | Employee |
| `legal.notices.*` | Emails | Communications |
| `legal.grievances.*` | Grievances |  |
| `legal.grievance-officer.*` | Grievance officer |  |
| `legal.appeals.*` | Appeals | Admin |
| `legal.compliance.*` | Compliance |  |
| `legal.obligations.*` | Obligations |  |
| `legal.templates.*` | Templates |  |
| `legal.paper-groups.*` | Groups of papers | HR |
| `legal.signature-requests.*` | Signature requests | CRM, HR, Employee |
| `legal.legal-requests.*` | Requests to legal |  |
| `legal.legal-settings.*` | Legal settings |  |
| `legal.reports.*` | Reported content |  |
| `legal.content-checks.*` | Content checks |  |
| `legal.blocked-accounts.*` | Blocked accounts |  |
| `legal.risks.*` | Risks |  |
| `legal.audits.*` | Audits |  |
| `legal.findings.*` | Findings |  |
| `legal.objectives.*` | Objectives |  |
| `legal.management-reviews.*` | Management reviews |  |
| `legal.review-actions.*` | Review actions |  |
| `legal.*.snapshot` | … | Admin, CRM, HR, Employee, Client, Time Tracker |
| `legal.paper-signatures.refused` | Paper signatures | Employee |
| `legal.papers-to-sign.snapshot` | Papers to sign | Employee |
| `legal.signature-requests.refused` | Signature requests | CRM, HR |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Emails |
| `crm.deals.updated` | CRM | Deals | makes Contracts |
| `support.tickets.created`, `.updated` | Support | Tickets | own code |
| `hr.legal-assignments.created`, `.updated` | HR | Legal assignments | own code |
| `employee.policy-acceptances.created` | Employee | Policy acceptances | own code |
| `employee.paper-signatures.created` | Employee | Paper signatures | own code |
| `tracker.policy-acceptances.created` | Time Tracker | Policy acceptances | own code |
| `tech.deletion-requests.updated` | Tech | Account deletions | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Localization

| Sends | What | Heard by |
| --- | --- | --- |
| `localization.glossary.*` | Glossary |  |
| `localization.releases.*` | Releases |  |
| `localization.languages.snapshot` | Languages |  |
| `localization.people.snapshot` | People |  |
| `localization.text-requests.created` | Text requests |  |
| `localization.texts-*.snapshot` | Texts … |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `*.screen-texts.snapshot` | Every portal | The texts of the screens | own code |
| `*.option-lists.updated` | Every portal | The organization changed a list of choices | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Logs

| Sends | What | Heard by |
| --- | --- | --- |
| `logs.telemetry.*` | Telemetry logs |  |
| `logs.blocked-requests.*` | Blocked requests |  |
| `logs.message-logs.*` | Message logs |  |
| `logs.payment-logs.*` | Payment logs |  |
| `logs.campaign-logs.*` | Campaign logs |  |
| `logs.campaign-recipient-logs.*` | Campaign recipient logs |  |
| `logs.alert-rules.*` | Alert rules |  |
| `logs.alert-messages.*` | Raised alerts | Communications |
| `logs.bug-requests.created` | Bug requests | Tests |
| `logs.cleanups.created` | Cleanups |  |
| `logs.error-decisions.created` | Error decisions | Tests |
| `logs.error-reports.created` | Error reports | Tech, Tests |
| `logs.settings.created` | Settings |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | makes Message logs |
| `communications.messages.created` | Communications | Messages | makes Message logs |
| `communications.messages.updated` | Communications | Messages | makes Message logs; updates Raised alerts |
| `communications.slack-messages.updated` | Communications | Slack messages | updates Raised alerts |
| `#` | Every portal | Every record | keeps it |

## Marketing

| Sends | What | Heard by |
| --- | --- | --- |
| `marketing.campaigns.*` | Campaigns | Client |
| `marketing.campaign-recipients.*` | Campaign recipients | CRM |
| `marketing.content.*` | Content |  |
| `marketing.channels.*` | Social accounts | Website |
| `marketing.posts.*` | Social posts | Integrations |
| `marketing.audiences.*` | Audiences |  |
| `marketing.contacts.*` | Contacts | Marketing |
| `marketing.coupons.*` | Coupons | Ecomm, Bookings, Counter POS |
| `marketing.links.*` | Links |  |
| `marketing.sequences.*` | Sequences |  |
| `marketing.enrollments.*` | Enrollments |  |
| `marketing.tasks.*` | Tasks | Communications |
| `marketing.approvals.*` | Approvals |  |
| `marketing.notifications.*` | Notifications |  |
| `marketing.customer-notifications.*` | Customer notifications | Integrations |
| `marketing.push-devices.*` | Push devices | Integrations |
| `marketing.inbox.*` | Social inbox | CRM |
| `marketing.media.*` | Media library |  |
| `marketing.banners.*` | Banners |  |
| `marketing.reels.*` | Reels |  |
| `marketing.chat-leads.created` | Chat leads | CRM |
| `marketing.contest-results.created` | Contest results |  |
| `marketing.contests.*` | Contests |  |
| `marketing.link-clicks.updated` | Link clicks |  |
| `marketing.mails.created` | Mails | Communications |
| `marketing.points.created` | Points |  |
| `marketing.post-removals.created` | Post removals | Integrations |
| `marketing.reel-exports.created` | Reel exports | reel-render |
| `marketing.reel-exports.updated` | Reel exports |  |
| `marketing.social-requests.created` | Social requests | Integrations |
| `marketing.website-leads.*` | Website leads | CRM |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated`, `.created` | Communications | Messages | updates Tasks; own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | updates Social posts; own code |
| `crm.leads.created` | CRM | Leads | makes Contacts |
| `crm.leads.updated` | CRM | Leads | updates Contacts |
| `website.subscribers.created` | Website | Newsletter subscribers | makes Contacts |
| `marketing.contacts.#` | Marketing | Contacts | own code |
| `integrations.push-tokens.expired` | Integrations | Push tokens | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `integrations.post-removal-answers.created` | Integrations | Post removal answers | own code |
| `integrations.templates.#` | Integrations | WhatsApp templates | own code |
| `integrations.message-rates.#` | Integrations | Message prices | own code |
| `integrations.ai-models.#` | Integrations | AI models | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `ecomm.orders.*` | Ecomm | Orders | own code |
| `finance.payments.*` | Finance | Payments | own code |
| `crm.leads.*` | CRM | Leads | own code |
| `integrations.social-accounts.#` | Integrations | Social accounts | own code |
| `integrations.social-posts.#` | Integrations | Social posts | own code |
| `integrations.social-comments.#` | Integrations | Social comments | own code |
| `integrations.social-messages.#` | Integrations | Social messages | own code |
| `integrations.social-mentions.#` | Integrations | Social mentions | own code |
| `integrations.social-answers.#` | Integrations | Social answers | own code |
| `integrations.social-ads.#` | Integrations | Social ads | own code |
| `ecomm.reviews.*` | Ecomm | Reviews | own code |
| `bookings.bookings.*` | Bookings | Bookings | own code |
| `uploads.files.created`, `.updated`, `.deleted` | Uploads | Files, A file was added | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `reel-render.exports.updated` | reel-render | Exports | own code |
| `customers.customers.*` | Customers | Customers | own code |
| `integrations.inbound-messages.created` | Integrations | Inbound messages | own code |
| `integrations.inbound-emails.created` | Integrations | Inbound emails | own code |
| `integrations.lookup-answers.created` | Integrations | Lookup answers | own code |

## MCP

| Sends | What | Heard by |
| --- | --- | --- |
| `mcp.connections.*` | Connections |  |
| `mcp.shares.*` | Shared connectors |  |
| `mcp.prompts.*` | Prompts |  |
| `mcp.access.snapshot` | Access |  |
| `mcp.guard.updated` | Guard |  |
| `mcp.prices.updated` | Prices |  |
| `mcp.settings.updated` | Settings |  |
| `mcp.tool-requests.created` | Tool requests |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `*.mcp-calls.created` | Every portal | An AI app used a tool | own code |
| `*.mcp-tools.snapshot` | Every portal | The tools of the portal | own code |

## Mobile Apps

| Sends | What | Heard by |
| --- | --- | --- |
| `mobile.apps.*` | Apps | CRM |
| `mobile.builds.*` | Builds |  |
| `mobile.releases.*` | Releases |  |
| `mobile.devices.*` | Phones |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |

## Real Estate

| Sends | What | Heard by |
| --- | --- | --- |
| `realstate.projects.*` | Projects |  |
| `realstate.units.*` | Units |  |
| `realstate.buyers.*` | Buyers | CRM, Customers |
| `realstate.visits.*` | Site visits |  |
| `realstate.charges.*` | Price list |  |
| `realstate.quotes.*` | Cost sheets |  |
| `realstate.bookings.*` | Bookings | Customers |
| `realstate.partners.*` | Channel partners |  |
| `realstate.plans.*` | Payment plans |  |
| `realstate.dues.*` | Dues |  |
| `realstate.receipts.*` | Receipts |  |
| `realstate.compliance.*` | RERA and approvals |  |
| `realstate.listings.*` | Portal listings |  |
| `realstate.land.*` | Land |  |
| `realstate.works.*` | Construction |  |
| `realstate.vendors.*` | Vendors |  |
| `realstate.purchases.*` | Purchases and stock |  |
| `realstate.leases.*` | Leases |  |
| `realstate.snags.*` | Snags |  |
| `realstate.notices.*` | Messages | Communications, Customers |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |

## Worker reel-render

| Sends | What | Heard by |
| --- | --- | --- |
| `reel-render.exports.updated` | Exports | Marketing |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `marketing.reel-exports.created` | Marketing | Reel exports | own code |

## Salon

| Sends | What | Heard by |
| --- | --- | --- |
| `salon.branches.*` | Branches |  |
| `salon.levels.*` | Staff levels |  |
| `salon.staff.*` | Team |  |
| `salon.time-off.*` | Time off |  |
| `salon.services.*` | Services |  |
| `salon.rates.*` | Prices by level |  |
| `salon.clients.*` | Clients | CRM, Customers |
| `salon.appointments.*` | Appointments | Customers |
| `salon.visits.*` | Services done | Bookings |
| `salon.payments.*` | Payments | Finance |
| `salon.packages.*` | Packages |  |
| `salon.client-packages.*` | Packages sold |  |
| `salon.memberships.*` | Memberships |  |
| `salon.client-memberships.*` | Members |  |
| `salon.commission-rules.*` | Commission rules |  |
| `salon.commissions.*` | Commission sheets | Finance |
| `salon.notices.*` | Messages | Communications, Customers |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Messages |
| `finance.payouts.updated` | Finance | Payment releases | updates Commission sheets |
| `bookings.bookings.created`, `.updated` | Bookings | Bookings | own code |
| `bookings.resources.created`, `.updated` | Bookings | Team and rooms | own code |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |

## Worker server-tools

## Support

| Sends | What | Heard by |
| --- | --- | --- |
| `support.tickets.*` | Tickets | CRM, Website, Communications, Legal, Tech, Customers |
| `support.ticket-replies.*` | Ticket replies |  |
| `support.articles.*` | Articles |  |
| `support.callbacks.*` | Callback requests | Communications |
| `support.faqs.*` | FAQs | Client |
| `support.playbook.*` | Playbook |  |
| `support.faq-submissions.*` | FAQ submissions |  |
| `support.learnings.*` | Learnings |  |
| `support.learning-topics.*` | Learning topics |  |
| `support.learning-playlists.*` | Learning playlists |  |
| `support.learning-subtitles.*` | Learning subtitles |  |
| `support.learning-activity.*` | Learning activity |  |
| `support.problems.*` | Reported problems |  |
| `support.mailboxes.*` | Mailboxes | Communications |
| `support.outbox.*` | Outgoing messages | Communications |
| `support.alert-rules.*` | Alert rules |  |
| `support.chats.*` | Chats | CRM |
| `support.chat-messages.*` | Chat messages |  |
| `support.sos-alerts.*` | Urgent alerts |  |
| `support.settings.*` | Settings | Client |
| `support.approval-requests.*` | Approval requests |  |
| `support.approval-requests.asked` | Approval requests | Admin |
| `support.approval-requests.closed` | Approval requests | Admin |
| `support.learning-audience.updated` | Learning audience |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `website.submissions.created` | Website | Contact submissions | makes Tickets |
| `ai.assistant-handovers.created` | AI | Handed over | makes Tickets |
| `communications.messages.updated`, `.created` | Communications | Messages | updates Outgoing messages |
| `communications.slack-messages.updated` | Communications | Slack messages | updates Outgoing messages |
| `finance.payments.created`, `.updated` | Finance | Payments | own code |
| `finance.refunds.created`, `.updated` | Finance | Refunds | own code |
| `ecomm.orders.created`, `.updated`, `.deleted` | Ecomm | Orders | own code |
| `integrations.inbound-emails.created` | Integrations | Inbound emails | own code |
| `integrations.alerts.created` | Integrations | Alerts | own code |
| `ai.assistant-handovers.updated` | AI | Handed over | own code |
| `ecomm.questions.created` | Ecomm | Questions | own code |
| `admin.approvals.updated` | Admin | Approvals | own code |
| `crm.survey-mails.created` | CRM | Survey emails | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `bookings.bookings.*` | Bookings | Bookings | own code |
| `bookings.outcomes.*` | Bookings | Results | own code |
| `admin.partner-joined.created` | Admin | Partner joined | own code |
| `admin.partner-applications.created` | Admin | Partner applications | own code |
| `customers.sign-ins.created`, `.updated` | Customers | App sign-ins | own code |
| `integrations.lookup-answers.created` | Integrations | Lookup answers | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Tech

| Sends | What | Heard by |
| --- | --- | --- |
| `tech.issues.*` | Issues |  |
| `tech.error-groups.*` | Errors |  |
| `tech.releases.*` | Releases | Tech |
| `tech.incidents.*` | Incidents | Communications |
| `tech.incident-actions.*` | Follow-ups |  |
| `tech.monitors.*` | Monitors |  |
| `tech.maintenance.*` | Maintenance |  |
| `tech.feature-flags.*` | Feature flags |  |
| `tech.domains.*` | Domains |  |
| `tech.dns-records.*` | DNS records |  |
| `tech.ssl-certificates.*` | SSL certificates |  |
| `tech.rate-limit-rules.*` | Rate-limit rules |  |
| `tech.blocked-clients.*` | Blocked clients |  |
| `tech.deletion-requests.*` | Account deletions | Communications, Legal, Customers |
| `tech.env-keys.*` | Environment keys |  |
| `tech.backups.*` | Backups |  |
| `tech.status-reports.*` | Status reports | Tech |
| `tech.runtime-errors.*` | Runtime errors |  |
| `tech.login-verifications.*` | Login verifications | Communications |
| `tech.package-updates.*` | Package updates |  |
| `tech.payment-gateways.*` | Payment gateways | Client |
| `tech.it-assets.*` | Devices |  |
| `tech.it-licences.*` | Licences |  |
| `tech.it-apps.*` | Applications |  |
| `tech.it-holdings.*` | Who has what |  |
| `tech.it-access.*` | Access requests |  |
| `tech.it-purchases.*` | Purchase requests |  |
| `tech.it-changes.*` | Change requests |  |
| `tech.it-vulnerabilities.*` | Vulnerabilities |  |
| `tech.it-cloud.*` | Cloud resources |  |
| `tech.it-network.*` | Network |  |
| `tech.bug-requests.created` | Bug requests | Tests |
| `tech.dns-changes.created` | DNS changes |  |
| `tech.job-runs.created` | Job runs |  |
| `tech.mails.created` | Mails | Communications |
| `tech.meeting-requests.created` | Meeting requests | AI |
| `tech.monitor-changes.created` | Monitor changes |  |
| `tech.notetaker.snapshot` | Notetaker | AI |
| `tech.portal-modes.snapshot` | Portal modes |  |
| `tech.rate-limit-alerts.created` | Rate limit alerts |  |
| `tech.readings.snapshot` | Readings |  |
| `tech.server-actions.created` | Server actions |  |
| `tech.server-load.created` | Server load | Tests |
| `tech.sign-in-length.snapshot` | Sign in length |  |
| `tech.slack-messages.created` | Slack messages | Integrations |
| `tech.traffic-rules.snapshot` | Traffic rules |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `support.tickets.created` | Support | Tickets | makes Issues |
| `*.*.created`, `.updated`, `.deleted`, `.restored` | Every portal | Every record | own code |
| `logs.error-reports.created` | Logs | Error reports | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `*.blocked-requests.created` | Every portal | Requests over a limit | own code |
| `*.traffic.snapshot` | Every portal | How many requests there were | own code |
| `*.pace.snapshot` | Every portal | How fast it answers and how often it fails | own code |
| `customers.account-deletions.created`, `.updated` | Customers | Account deletions | own code |
| `communications.messages.created`, `.updated` | Communications | Messages | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |
| `tech.releases.created`, `.updated` | Tech | Releases | own code |
| `ai.meetings.created`, `.updated`, `.deleted` | AI | Meetings | own code |
| `ai.meeting-notes.created` | AI | Meeting notes | own code |
| `ai.meeting-requests.answered` | AI | Meeting requests | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `*.screen-errors.created` | Every portal | A page broke | own code |
| `*.server-errors.created` | Every portal | The server failed at something | own code |
| `ai.notetaker-health.snapshot` | AI | Notetaker health | own code |
| `tech.status-reports.updated` | Tech | Status reports | own code |
| `*.definition.snapshot` | Every portal | The definition of the portal | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |

## Tests

| Sends | What | Heard by |
| --- | --- | --- |
| `tests.projects.*` | Projects |  |
| `tests.flows.*` | Flows |  |
| `tests.suites.*` | Suites |  |
| `tests.cases.*` | Test cases | Tests |
| `tests.plans.*` | Test plans |  |
| `tests.manual-runs.*` | Manual runs |  |
| `tests.case-results.*` | Case results |  |
| `tests.test-runs.*` | Test runs | Tests |
| `tests.e2e-runs.*` | End to end runs |  |
| `tests.safety-mode.*` | Safety mode | Communications |
| `tests.alerts.*` | Slack alerts | Communications |
| `tests.stress-runs.*` | Stress tests |  |
| `tests.bugs.*` | Bugs |  |
| `tests.ticket-requests.created` | Ticket requests | Time Tracker |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `tech.bug-requests.created` | Tech | Bug requests | own code |
| `logs.bug-requests.created` | Logs | Bug requests | own code |
| `logs.error-reports.created` | Logs | Error reports | own code |
| `logs.error-decisions.created` | Logs | Error decisions | own code |
| `tests.cases.*` | Tests | Test cases | own code |
| `tests.test-runs.*` | Tests | Test runs | own code |
| `tracker.tasks.*` | Time Tracker | Tasks | own code |
| `tech.server-load.created` | Tech | Server load | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |

## Time Tracker

| Sends | What | Heard by |
| --- | --- | --- |
| `tracker.projects.*` | Projects | CRM |
| `tracker.columns.*` | Board columns |  |
| `tracker.sprints.*` | Sprints |  |
| `tracker.milestones.*` | Milestones |  |
| `tracker.tasks.*` | Tasks | Tests, Time Tracker |
| `tracker.comments.*` | Comments | Time Tracker |
| `tracker.claims.*` | Off-computer time |  |
| `tracker.attendance.*` | Attendance | HR |
| `tracker.daily-totals.*` | Daily totals | Employee |
| `tracker.days-off.*` | Holidays |  |
| `tracker.leave.*` | Leave |  |
| `tracker.notices.*` | Emails sent | Communications |
| `tracker.invoice-requests.*` | Invoice drafts | Finance |
| `tracker.pay-rates.updated` | Pay rates | Employee |
| `tracker.policy-acceptances.created` | Policy acceptances | Legal |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `hr.holidays.created`, `.updated` | HR | Holidays | makes Holidays |
| `hr.holidays.deleted` | HR | Holidays | updates Holidays |
| `hr.leave.created`, `.updated` | HR | Leave | makes Leave |
| `communications.messages.updated` | Communications | Messages | updates Emails sent |
| `finance.invoices.*` | Finance | Invoices | own code |
| `legal.policies.*` | Legal | Policies, … | own code |
| `hr.work-arrangements.updated` | HR | Work arrangements | own code |
| `hr.people-details.updated` | HR | People details | own code |
| `tests.ticket-requests.created` | Tests | Ticket requests | own code |
| `tracker.tasks.*` | Time Tracker | Tasks | own code |
| `tracker.comments.created` | Time Tracker | Comments | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |

## Uploads

| Sends | What | Heard by |
| --- | --- | --- |
| `uploads.upload-rules.*` | Upload rules |  |
| `uploads.crop-presets.*` | Crop presets |  |
| `uploads.files.*` | Files | Marketing |
| `uploads.sync-requests.created` | Sync requests |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `*.files.*` | Every portal | Files | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |

## Website

| Sends | What | Heard by |
| --- | --- | --- |
| `website.sites.*` | Sites |  |
| `website.pages.*` | Pages | Website |
| `website.fragments.*` | Components |  |
| `website.entries.*` | Collection entries |  |
| `website.posts.*` | Blog |  |
| `website.press-releases.*` | Newsroom |  |
| `website.solutions.*` | Solutions |  |
| `website.products.*` | Products |  |
| `website.offers.*` | Offers and banners |  |
| `website.videos.*` | Videos |  |
| `website.images.*` | Images |  |
| `website.jobs.*` | Job posts |  |
| `website.applications.*` | Job applications | HR |
| `website.gigs.*` | Gigs |  |
| `website.career-settings.*` | Careers settings |  |
| `website.form-settings.*` | Form settings |  |
| `website.notices.*` | Emails sent | Communications |
| `website.submissions.*` | Contact submissions | CRM, Support |
| `website.nav-items.*` | Navigation |  |
| `website.subscribers.*` | Newsletter subscribers | Marketing |
| `website.gig-posts.snapshot` | Gig posts | Client |
| `website.gig-setup.snapshot` | Gig setup | Client |
| `website.partner-page-setup.snapshot` | Partner page setup |  |
| `website.partner-pages.snapshot` | Partner pages |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `communications.messages.updated` | Communications | Messages | updates Emails sent |
| `support.tickets.*` | Support | Tickets | own code |
| `crm.leads.*` | CRM | Leads | own code |
| `admin.pricing.snapshot` | Admin | Pricing | own code |
| `marketing.channels.*` | Marketing | Social accounts | own code |
| `ecomm.newsletter-signups.created` | Ecomm | Newsletter signups | own code |
| `client.gig-requests.created` | Client | Gig requests | own code |
| `website.pages.*` | Website | Pages | own code |
| `admin.partners.*` | Admin | Partners | own code |
| `platform.snapshot.requested` | Every portal | A portal started and asks for what it missed | own code |
| `integrations.connection-answers.created` | Integrations | Connection answers | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | own code |

## Workflows

| Sends | What | Heard by |
| --- | --- | --- |
| `workflows.workflows.*` | Workflows |  |
| `workflows.decisions.*` | AI decisions |  |
| `workflows.lessons.*` | Lessons |  |
| `workflows.messages.*` | Messages | Integrations |
| `workflows.notices.*` | App notices | Employee |
| `workflows.record-actions.created` | Record actions |  |
| `workflows.runs.updated` | Runs |  |

| Hears | From | What | Then |
| --- | --- | --- | --- |
| `integrations.deliveries.created`, `.updated` | Integrations | Deliveries | updates Messages; own code |
| `*.*.created`, `.updated`, `.deleted`, `.restored` | Every portal | Every record | own code |
| `*.definition.snapshot` | Every portal | The definition of the portal | own code |
| `integrations.ai-answers.created` | Integrations | AI answers | own code |
