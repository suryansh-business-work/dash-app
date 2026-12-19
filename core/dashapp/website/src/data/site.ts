// Site copy and structured content. Only claims the platform supports today; anything else is marked planned.

export const BUILD_HREF = '/build-your-mvp';
export const BOOK_HREF = '/pricing#book';

// ---- Main menu: groups open as mega menus (icon, title, description); plain links have no items. ----
export type IconName =
  | 'grid' | 'rocket' | 'chart' | 'code' | 'bolt' | 'layers' | 'cart' | 'repeat' | 'calendar' | 'spark'
  | 'users' | 'mail' | 'clock' | 'shield' | 'target' | 'tag';

export interface MenuItem { href: string; icon: IconName; title: string; desc: string }
export interface MenuGroup {
  id: string;
  label: string;
  /** Plain link when there are no items. */
  href?: string;
  items?: MenuItem[];
  /** Highlighted card beside the items. */
  feature?: { label: string; title: string; desc: string; href: string; cta: string; points: string[] };
  /** Link under the items. */
  more?: { href: string; text: string };
}

/** Anchor id for a use case on /solutions. */
export const useCaseId = (name: string) => name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/(^-|-$)/g, '');

export const MENU: MenuGroup[] = [
  {
    id: 'platform',
    label: 'Platform',
    items: [
      { href: '/ai', icon: 'spark', title: 'AI-native', desc: 'What our agents do, where they stop and who approves.' },
      { href: '/platform', icon: 'grid', title: 'Platform overview', desc: 'Apps, portals and services on one shared core.' },
      { href: '/mvp-development', icon: 'rocket', title: 'MVP Development', desc: '30 days from a signed PRD to a working product.' },
      { href: '/market-validation', icon: 'chart', title: 'Market Validation', desc: 'Analytics from the first user, and what to do next.' },
      { href: '/tech-stacks', icon: 'code', title: 'Tech stack', desc: 'Every tool we build with, by category, plus how AI fits in.' },
    ],
    feature: {
      label: '/start here',
      title: 'Build your MVP',
      desc: 'Scope your idea in seven steps and see the launch time for every platform.',
      href: BUILD_HREF,
      cta: 'Start scoping',
      points: ['mWeb: 30 days + 1 day', 'iOS: 30 days + App Store review', 'Android: 30 days + Play review'],
    },
  },
  {
    id: 'solutions',
    label: 'Solutions',
    items: [
      { href: `/solutions#${useCaseId('Startup Founders')}`, icon: 'bolt', title: 'Startup founders', desc: 'Test the core idea with real users before raising.' },
      { href: `/solutions#${useCaseId('SaaS Businesses')}`, icon: 'layers', title: 'SaaS businesses', desc: 'A mobile companion or a new product line, fast.' },
      { href: `/solutions#${useCaseId('E-commerce Businesses')}`, icon: 'cart', title: 'E-commerce', desc: 'A native shopping app for customers you already have.' },
      { href: `/solutions#${useCaseId('Service Marketplaces')}`, icon: 'repeat', title: 'Marketplaces', desc: 'Match customers with providers and take a fee.' },
      { href: `/solutions#${useCaseId('Booking Platforms')}`, icon: 'calendar', title: 'Booking platforms', desc: 'Slots, reminders and deposits for studios and clinics.' },
      { href: `/solutions#${useCaseId('AI-powered Applications')}`, icon: 'spark', title: 'AI-powered apps', desc: 'A model behind a real product with accounts and data.' },
    ],
    more: { href: '/solutions', text: 'See all 10 use cases' },
  },
  { id: 'pricing', label: 'Pricing', href: '/pricing' },
  {
    id: 'company',
    label: 'Company',
    items: [
      { href: '/about', icon: 'users', title: 'About DashApp', desc: 'Why we build MVPs this way, and what we will not promise.' },
      { href: '/contact', icon: 'mail', title: 'Contact', desc: 'Send a message; we reply by email.' },
      { href: BOOK_HREF, icon: 'clock', title: 'Book a consultation', desc: 'A 30-minute call to scope and price your idea.' },
      { href: '/privacy', icon: 'shield', title: 'Privacy', desc: 'What the forms collect and how it is used.' },
    ],
  },
];

export const TAGLINE = 'Agents build. People decide.';

// ---- Hero pipeline ----
export const PIPELINE = [
  { id: 'idea', label: 'Idea', day: 'Day 0', title: 'Your idea, written down', body: 'One page that says who the app is for, the problem it solves and what the first release must do.' },
  { id: 'build', label: 'MVP Development', day: 'Day 1–29', title: 'Agents write it, engineers review it', body: 'Design, API, database and apps, built to our written standards and tested as they are written.' },
  { id: 'launch', label: 'Market Launch', day: 'Day 30', title: 'Live and in review', body: 'Mobile web goes live on your domain. iOS and Android builds go to App Store and Google Play review.' },
  { id: 'validate', label: 'Validation', day: 'Month 2+', title: 'Real users, real numbers', body: 'Sign-ups, activation, retention and feedback, in one dashboard you can act on.' },
  { id: 'scale', label: 'Scale', day: 'Next', title: 'Grow the same app', body: 'Add modules, integrations and capacity to the codebase you already have. No rebuild.' },
] as const;

export const PLATFORMS = ['iOS', 'Android', 'Web', 'Cloud'] as const;

// ---- Problem ----
export const PROBLEMS = [
  { title: 'High initial cost', body: 'Months of salaries or agency fees before a single customer has used the product.' },
  { title: 'Long development cycles', body: 'By the time version one ships, the market, the budget or the team has moved on.' },
  { title: 'Unvalidated ideas', body: 'Features get built on assumptions, and nobody learns which assumption was wrong until launch.' },
  { title: 'Technical complexity', body: 'Apps, servers, databases, stores, security and payments each need a specialist.' },
  { title: 'Costly redevelopment', body: 'Prototypes built to be thrown away get thrown away, and the real product starts from zero.' },
  { title: 'Fragmented operations', body: 'Admin tools, CRM, email and analytics live in different products that do not talk to each other.' },
] as const;

// ---- Advantage (bento) ----
export const ADVANTAGES = [
  { id: 'seven', title: '30-Day MVP Development', body: 'A fixed, agreed scope built and shipped in 30 days once the PRD is signed off.', size: 'wide' },
  { id: 'native', title: 'Native Mobile Applications', body: 'One Kotlin Multiplatform codebase compiles to real native Android and iOS apps.', size: 'tall' },
  { id: 'ai', title: 'Agents on the Team', body: 'Agents write the plan, the code and the tests against written engineering standards. People review every change.', size: '' },
  { id: 'validate', title: 'Real-Time Market Validation', body: 'Analytics wired in from day one, so the first users already produce data.', size: '' },
  { id: 'scale', title: 'Scalable Architecture', body: 'A Rust API and MongoDB from the start, so growth means more capacity, not a rewrite.', size: '' },
  { id: 'multi', title: 'Multi-Application Management', body: 'Run many apps from one portal, each with its own database, settings and releases.', size: 'wide' },
  { id: 'ops', title: 'Operations Agents Can Help Run', body: 'Admin, CRM and support portals with AI agents, email, SMS and WhatsApp, configured per app.', size: '' },
  { id: 'cloud', title: 'Flexible Cloud Infrastructure', body: 'Docker containers on a server you choose, with HTTPS and automated deploys.', size: 'wide' },
] as const;

// ---- 30-day journey ----
export const JOURNEY = [
  {
    day: 'Day 1–4', title: 'Requirements and MVP scope',
    does: 'We turn your PRD into a build plan: the screens, the data, the integrations and what is explicitly out of scope.',
    gets: 'A signed-off scope and plan', you: 'Approve the scope',
  },
  {
    day: 'Day 5–9', title: 'Product design and architecture',
    does: 'User flows, the main screens and the data model, designed on a shared component library and theme.',
    gets: 'Screen designs and the data model', you: 'Review the main flows',
  },
  {
    day: 'Day 10–17', title: 'Agents build the frontend and backend',
    does: 'The API, database and apps are built with AI agents working to our standards. Every change is reviewed and tested as it lands.',
    gets: 'A working build on your phone', you: 'Try it and leave comments',
  },
  {
    day: 'Day 18–21', title: 'Essential integrations',
    does: 'Sign-in, notifications, email or SMS, maps and analytics: whatever the agreed scope includes.',
    gets: 'Integrations connected in staging', you: 'Share any account access we need',
  },
  {
    day: 'Day 22–26', title: 'Quality, security and performance',
    does: 'Automated unit and end-to-end tests, a load test and a security pass on access rules and configuration.',
    gets: 'Test and coverage reports', you: 'Final review of the build',
  },
  {
    day: 'Day 27–30', title: 'Deployment and store-ready delivery',
    does: 'Production deploy with HTTPS, store listings and builds submitted for review, and a walkthrough of everything that was built.',
    gets: 'A live web app and store submissions', you: 'Approve the release',
  },
] as const;

export const LAUNCH_TIMES = [
  { platform: 'Mobile web (mWeb)', build: '30 days', launch: '1 day', detail: 'Live on your domain on day 31.' },
  { platform: 'iOS', build: '30 days', launch: 'Apple review', detail: 'Live once Apple approves. Review time is set by Apple.' },
  { platform: 'Android', build: '30 days', launch: 'Google Play review', detail: 'Live once Google approves. Review time is set by Google.' },
] as const;

// ---- Ecosystem modules ----
export type ModuleKind = 'standard' | 'config' | 'planned';
export const MODULE_GROUPS = [
  {
    name: 'Apps',
    modules: [
      { name: 'Android Application', kind: 'standard', note: 'Native, Kotlin Multiplatform' },
      { name: 'iOS Application', kind: 'standard', note: 'Native, same codebase' },
      { name: 'Web Application', kind: 'standard', note: 'Responsive, mobile web first' },
    ],
  },
  {
    name: 'Portals',
    modules: [
      { name: 'Admin Portal', kind: 'standard', note: 'Manage users, content and settings' },
      { name: 'Analytics Portal', kind: 'config', note: 'Dashboards built on your events' },
      { name: 'CRM Portal', kind: 'config', note: 'Leads, contacts and follow-ups' },
      { name: 'Marketing Portal', kind: 'config', note: 'Campaigns, banners and store assets' },
    ],
  },
  {
    name: 'Services',
    modules: [
      { name: 'Authentication', kind: 'standard', note: 'Sign-in, roles and sessions' },
      { name: 'Database Management', kind: 'standard', note: 'MongoDB with backups' },
      { name: 'Cloud Infrastructure', kind: 'standard', note: 'Docker, HTTPS, monitoring' },
      { name: 'Application Publishing', kind: 'standard', note: 'Store builds from CI' },
      { name: 'Notification Management', kind: 'config', note: 'Email, SMS, WhatsApp, push' },
      { name: 'Payment Integrations', kind: 'config', note: 'With the gateway you choose' },
      { name: 'MCP Server', kind: 'standard', note: 'Connect Claude, ChatGPT or Cursor' },
      { name: 'WhatsApp Agents', kind: 'config', note: 'Answer, collect details, hand over' },
      { name: 'AI Workflows', kind: 'config', note: 'Decide, or ask a person when unsure' },
    ],
  },
] as const satisfies readonly { name: string; modules: readonly { name: string; kind: ModuleKind; note: string }[] }[];

// ---- Validation (illustrative data) ----
export const METRICS = [
  {
    id: 'acquisition', label: 'Acquisition',
    kpis: [['New users', '1,284', '+18%'], ['App downloads', '742', '+11%'], ['Cost per acquisition', '$2.40', '-9%']],
    series: [3, 4, 4, 5, 6, 5, 7, 8, 7, 9, 8, 10],
    caption: 'New users per day, last 12 days',
  },
  {
    id: 'engagement', label: 'Engagement',
    kpis: [['Daily active users', '386', '+7%'], ['Monthly active users', '1,102', '+15%'], ['Sessions per user', '3.4', '+4%']],
    series: [5, 5, 6, 6, 5, 7, 6, 7, 8, 7, 8, 8],
    caption: 'Daily active users, last 12 days',
  },
  {
    id: 'retention', label: 'Retention',
    kpis: [['Day 1 retention', '42%', '+3 pts'], ['Day 7 retention', '21%', '+2 pts'], ['Day 30 retention', '11%', '-1 pt']],
    series: [10, 7, 6, 5, 4, 4, 3, 3, 3, 3, 2, 2],
    caption: 'Share of a cohort still active, by day',
  },
  {
    id: 'revenue', label: 'Revenue',
    kpis: [['Conversion to paid', '4.1%', '+0.6 pts'], ['Transactions', '214', '+22%'], ['Revenue', '$3,920', '+19%']],
    series: [2, 3, 3, 4, 3, 5, 5, 6, 6, 7, 8, 9],
    caption: 'Transactions per day, last 12 days',
  },
] as const;

export const FUNNEL = [
  ['Visited', 100],
  ['Signed up', 46],
  ['Activated', 28],
  ['Returned in week 1', 17],
  ['Paid', 4],
] as const;

export const DECISIONS = [
  { name: 'Continue', when: 'Users activate and come back, but the numbers are still small.', next: 'Keep building on the core loop and grow acquisition.' },
  { name: 'Improve', when: 'People sign up but drop at one clear step.', next: 'Fix that step and measure it again.' },
  { name: 'Pivot', when: 'The audience engages with something other than the main promise.', next: 'Rescope around what they actually use.' },
  { name: 'Scale', when: 'Retention holds and acquisition cost is below customer value.', next: 'Add modules, capacity and channels.' },
] as const;

// ---- Multi-app ----
export const SAMPLE_APPS = [
  { id: 'studio', name: 'Studio Booking', stage: 'Live', env: 'Production', db: 'studio_prod', infra: 'Dedicated server', portals: ['Admin', 'CRM', 'Analytics'], platforms: 'iOS · Android · Web' },
  { id: 'market', name: 'Local Market', stage: 'Validating', env: 'Production', db: 'market_prod', infra: 'Shared server', portals: ['Admin', 'Analytics'], platforms: 'Android · Web' },
  { id: 'club', name: 'Club Community', stage: 'In build', env: 'Staging', db: 'club_staging', infra: 'Shared server', portals: ['Admin', 'Marketing'], platforms: 'iOS · Android' },
] as const;

export const MULTI_CAPABILITIES = [
  'Multiple organizations', 'Multiple applications', 'Independent deployments', 'App-specific databases and configuration',
  'Dedicated or shared infrastructure', 'Admin, CRM and marketing portals per app', 'Centralized monitoring',
  'Role-based access', 'App-specific analytics', 'Central build and release management',
] as const;

// ---- Engineering ----
export const PRINCIPLES = [
  ['AI-native engineering', 'Agents write plans, code and tests against written standards; people review and approve.'],
  ['Native platform capabilities', 'Kotlin Multiplatform with Compose: real native apps with camera, location and notifications.'],
  ['Reusable, modular architecture', 'Shared design tokens, components and modules mean less code written twice.'],
  ['API-first development', 'A typed GraphQL API that the apps, portals and MCP tools all use.'],
  ['Automated builds and deploys', 'GitHub Actions test, build and release every change. No manual server work.'],
  ['Scalable backend', 'A Rust server on Tokio and Axum, with MongoDB, built for high load on modest hardware.'],
  ['Security first', 'HTTPS everywhere, strict content security policy, rate limits and secrets kept out of code.'],
  ['Flexible cloud deployment', 'Docker containers that run on a VPS or the cloud provider you prefer.'],
  ['Continuous integration and testing', 'Unit, end-to-end, regression and load tests run on every pull request.'],
  ['Less repetitive coding', 'Engineers spend their time on what is specific to your product.'],
] as const;

export const STACK = [
  ['Mobile', 'Kotlin Multiplatform, Compose Multiplatform, Material 3'],
  ['Web app and portals', 'React, TypeScript, MUI'],
  ['Website', 'Astro, TypeScript'],
  ['API', 'Rust, Tokio, Axum, async-graphql'],
  ['Database', 'MongoDB'],
  ['AI and tools', 'Model Context Protocol (MCP) server in every app'],
  ['Delivery', 'Docker, Nginx, Let’s Encrypt, GitHub Actions, fastlane'],
  ['Quality', '100% line coverage on the server, Playwright end-to-end, k6 load tests'],
] as const;

// ---- Evolution ----
export const STAGES = [
  { n: '01', name: 'MVP', body: 'Essential features, rapid development and the first launch.' },
  { n: '02', name: 'Validation', body: 'Real users, analytics, feedback and demand testing.' },
  { n: '03', name: 'Growth', body: 'More modules, integrations, agents and infrastructure.' },
  { n: '04', name: 'Enterprise', body: 'Advanced architecture, dedicated infrastructure, security reviews and operational scale.' },
] as const;

// ---- Use cases ----
export const USE_CASES = [
  { name: 'Startup Founders', body: 'Test the core idea with real users before raising or hiring.', example: 'Sign-up, the core flow, payments, analytics' },
  { name: 'Serial Entrepreneurs', body: 'Run several ideas side by side and keep only the ones that work.', example: 'Several apps, one portal, shared modules' },
  { name: 'E-commerce Businesses', body: 'A native shopping app for the customers you already have.', example: 'Catalogue, cart, orders, push offers' },
  { name: 'Service Marketplaces', body: 'Match customers with providers and take a fee on each job.', example: 'Listings, requests, chat, reviews' },
  { name: 'Community Platforms', body: 'Give a group a home: events, posts and membership.', example: 'Profiles, feed, events, moderation' },
  { name: 'SaaS Businesses', body: 'Ship the mobile companion or a new product line quickly.', example: 'Accounts, roles, dashboards, billing' },
  { name: 'On-Demand Services', body: 'Book, track and pay for a service in a few taps.', example: 'Booking, live status, maps, payments' },
  { name: 'Booking Platforms', body: 'Slots, reminders and payments for studios, clinics and venues.', example: 'Calendar, reminders, deposits, CRM' },
  { name: 'AI-powered Applications', body: 'Put a model behind a real product with accounts and data.', example: 'Model APIs, MCP tools, usage limits' },
  { name: 'Enterprise Innovation Teams', body: 'Prove an internal idea fast without a long procurement cycle.', example: 'SSO-ready auth, admin, audit trail' },
] as const;

// ---- Comparison ----
export const COMPARISON = [
  ['Development timeline', 'Usually months for a first release.', '30 days for an agreed MVP scope, plus store review.'],
  ['Initial investment', 'Paid before anything is validated.', 'Sized to the first release only.'],
  ['AI in the build', 'Depends on the team.', 'Agents write plans, code and tests. Engineers review every change.'],
  ['AI after launch', 'Often bought and connected separately.', 'Agents in the portals, plus MCP for your own AI apps.'],
  ['Native application support', 'Often separate Android and iOS teams.', 'One Kotlin Multiplatform codebase, two native apps.'],
  ['Integrated business tools', 'Bought and connected separately.', 'Admin and dashboard portals in the same platform.'],
  ['Market validation', 'Added after launch, if at all.', 'Analytics live from the first release.'],
  ['Scalability', 'Prototypes are often rebuilt.', 'The MVP is the production codebase.'],
  ['Multi-application management', 'Each app is a separate project.', 'Every app in one portal.'],
  ['Infrastructure management', 'Set up by hand per project.', 'Automated deploys, HTTPS and monitoring.'],
] as const;

// ---- Builder options ----
export const INDUSTRIES = [
  'E-commerce and retail', 'Marketplace', 'Booking and scheduling', 'Community and social', 'Health and fitness',
  'Education', 'Food and hospitality', 'Finance and payments', 'Logistics and delivery', 'Real estate', 'SaaS and productivity', 'Other',
] as const;

export const FEATURES = [
  ['Sign-up and login', 'Email, phone OTP or social'],
  ['User profiles', ''],
  ['Search and filters', ''],
  ['Booking and scheduling', ''],
  ['Payments', 'Gateway of your choice'],
  ['Chat and messaging', ''],
  ['Push notifications', ''],
  ['Maps and location', ''],
  ['Photo and file uploads', ''],
  ['Reviews and ratings', ''],
  ['Content and listings', 'Managed from the admin portal'],
  ['Offline mode', ''],
  ['Multiple languages', ''],
] as const;

export const BUSINESS_MODULES = [
  ['Admin portal', 'Included in every build'],
  ['Analytics dashboard', ''],
  ['CRM portal', ''],
  ['Marketing portal', ''],
  ['Email', 'Transactional and marketing'],
  ['SMS and OTP', ''],
  ['WhatsApp messages', ''],
  ['MCP tools for AI agents', ''],
] as const;

export const AUDIENCES = [
  ['Consumers (B2C)', 'People using it for themselves'],
  ['Businesses (B2B)', 'Teams and companies'],
  ['Both', 'Two-sided, such as a marketplace'],
  ['Internal team', 'Your own staff'],
] as const;
