# Porting Duncit's portal features

The 16 organization portals take their features from Duncit's internal consoles
(`Desktop/Projects/duncit-all/portals/<name>`, read-only reference). Only general business features come across.
Duncit's own domain (pods, clubs, venues, hosts, its lead types, OpenWA, its mobile app builds, Duncit coin, gift
cards, the pet store) does not.

Where Duncit fixes a list or the rupee in code (lead types, expense categories, leave types, ticket categories, …),
DashApp gives each organization its own: see "An organization's own setup" in the [README](../README.md).

How a feature lands:

1. **Records** become modules in `portals/<id>/portal.json`, with KPIs, widgets, boards and reactions. This needs
   no code.
2. **Screens the generic module pages can't show** (calculators, funnels, org charts, editors) become `custom`
   sections in `portals/<id>/web/src/`. The Duncit screen's layout and behaviour are copied and restyled with
   `@dashapp/platform-ui` and the dashapp theme.
3. **Server logic** (payroll runs, scoring, short-link redirects) becomes an engine `Extension` in
   `portals/<id>/server/src/`.
4. **Anything two portals need** goes into `engine/` or `ui/` once.

Phase 0 (shared) adds the `ref` (link to a record) and `file` field types and a test that runs every module of
every portal through the API.

## Portal by portal

Duncit routes are relative to the Duncit portal. Every row is ported (✓); each portal’s `README.md` lists its modules, routes, reactions and tests.

| dashapp portal | Duncit source | Features to port | Status |
| --- | --- | --- | --- |
| HR | `hr` | Hire flow; job changes, exits and rehires with history; compensation; team structures (org chart editor); payroll runs with lines, adjustments, holds, approve and return; payslips; leave types, holidays, leave balances and adjustments; bank-detail change requests with proof; HR settings | ✓ [README](../portals/hr/README.md) |
| Employee | `employee` | My record; bank account change request; payslips (from HR); team calendar (leave and holidays); targets; expenses with edit; leave for me and my team | ✓ [README](../portals/employee/README.md) |
| Finance | `finance` | Ledger; payments log; failed payments; refunds; payouts and payment release requests; withdrawals; send money with logs; payroll (from HR); expense dashboard and settings; default deductions; round-offs; rented items; startup dashboard (burn and runway); profit calculator; alert settings | ✓ [README](../portals/finance/README.md) |
| Legal | `legal` | Documents with versions; policies with acceptance logs; grievance tickets and grievance officer info; consents; account appeals | ✓ [README](../portals/legal/README.md) |
| Support | `support` | Callback requests; FAQs and FAQ submissions; learnings (topics and insights from tickets); reported problems with settings; mail automation; alert settings; live chat | ✓ [README](../portals/support/README.md) |
| Tech | `tech` | Feature flags; domains and DNS records; SSL certificates; rate-limit rules and blocked clients; account deletion requests; environments; database backups; status reports; runtime health; security (login verifications, verification requests); package updates; server tools (backup, restore, containers, ready-made commands, data clone, app builds); note taker health and rules | ✓ [README](../portals/tech/README.md) |
| Developers | `developers` | API keys; API request logs; API docs page; onboarding API logs | ✓ [README](../portals/developers/README.md) |
| Logs | `logs` | Error logs (telemetry) with detail; monitoring; blocked requests; message logs by channel | ✓ [README](../portals/logs/README.md) |
| Analytics | `analytics` | Product analytics (events, sessions, screens, funnels, retention, time spent, users); growth funnel; revenue; costs by provider; testing (unit coverage, e2e, stress); alert settings; scheduled analytics mails | ✓ [README](../portals/analytics/README.md) |
| Admin | `admin` | Roles and permissions (RBAC); approvals; branding; categories; locations; app settings; upload settings; membership plans and subscribers; badges; partners; email validations | ✓ [README](../portals/admin/README.md) |
| AI | `ai` | AI features with prompts; email and WhatsApp automation flows; prompt library dashboard; limits (per person, per app, requests, subscriptions, history); monitoring; model call logs | ✓ [README](../portals/ai/README.md) |
| Communications | `communications` | Calls (logs, events, settings); email templates, fragments, logs and mail preferences; mail automation; OTP (logs, analytics, settings); Slack (channels, logs); WhatsApp | ✓ [README](../portals/communications/README.md) |
| CRM | `crm` | Lead stages; dynamic fields; lead quality scoring and analytics; lead research; leads dashboard and funnel; reminders; email templates; call scripts; broadcasts; tools (email verifier, move leads) | ✓ [README](../portals/crm/README.md) |
| Marketing | `marketing` | Audiences; contacts; coupons; short links and external links; outreach sequences; tasks; approvals; notifications and app pop-ups; social accounts, inbox and calendar; studio (banners, media); analytics | ✓ [README](../portals/marketing/README.md) |
| Website | `website-app` | Sites and collections; blog; careers (jobs and applications, applications reach HR candidates); contact submissions; navigation; newsletter subscribers; newsroom; solutions; error pages | ✓ [README](../portals/website/README.md) |
| Integrations | (Duncit `tech/openwa`, `communications/*` provider settings) | Already dashapp-native; take only provider settings screens that are missing | ✓ [README](../portals/integrations/README.md) |

## Open items

- Some modules still take generic writes because their screens save through the generic API: Marketing `tasks` and `posts`, Support `mailboxes`, AI `flows`, `features` and `checks`, Communications `messages` and `call-events`. Each needs an extension route before it can be marked `"writes": "extension"`.
