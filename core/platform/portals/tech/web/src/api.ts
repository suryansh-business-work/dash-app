/** The Tech portal's own API (`/api/o/:org/tech/...`) and the shapes it answers with. */
import { moduleApi, orgApi, request, type PortalRecord } from '@dashapp/platform-ui';
import type { InstallerRule } from './serverTools.ts';

export const techPath = (org: string) => `${orgApi(org)}/tech`;
const at = (org: string, path: string) => `${techPath(org)}${path}`;
const id = (v: string) => encodeURIComponent(v);

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
export const list = (v: unknown): string[] =>
  Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : typeof v === 'string' ? v.split(/[\n,]/).map((s) => s.trim()).filter(Boolean) : [];

/** Up to 100 records of a module (the module API), for pages that act on each row. */
export const modulePage = (org: string, module: string, extra = '') => `${moduleApi(org, module)}?page=1&pageSize=100${extra}`;
export type Page = { items: PortalRecord[]; total: number };

// ---- Feature flags ----

export type FlagRow = PortalRecord & { effective: boolean; groupKey: string | null; children: number };
export type FlagInput = {
  key?: string;
  name: string;
  description: string;
  enabled: boolean;
  group: string | null;
  rolloutPercent: number;
  environments: string[];
  includeEmails: string;
  includeDomains: string[];
  excludeEmails: string;
  owner: string;
  removeBy: string;
  protected: boolean;
};
export type Decision = { key: string; name: string; on: boolean; reason: string };

export const flagsPath = (org: string) => at(org, '/flags');
export const createFlag = (org: string, body: FlagInput) => request<{ flag: PortalRecord }>(flagsPath(org), { method: 'POST', body });
export const updateFlag = (org: string, flagId: string, version: number, body: FlagInput) =>
  request<{ flag: PortalRecord }>(`${flagsPath(org)}/${id(flagId)}`, { method: 'PUT', body: { ...body, version } });
export const toggleFlag = (org: string, flagId: string, enabled: boolean, version: number) =>
  request<{ flag: PortalRecord }>(`${flagsPath(org)}/${id(flagId)}/toggle`, { method: 'POST', body: { enabled, version } });
export const deleteFlag = (org: string, flagId: string) => request<null>(`${flagsPath(org)}/${id(flagId)}`, { method: 'DELETE' });
export const exportFlags = (org: string) => request<unknown>(`${flagsPath(org)}/export`);
export const importFlags = (org: string, file: unknown) =>
  request<{ created: number; updated: number; skipped: string[] }>(`${flagsPath(org)}/import`, { method: 'POST', body: file });
export const evaluateFlags = (org: string, body: { email: string; environment: string }) =>
  request<{ decisions: Decision[] }>(`${flagsPath(org)}/evaluate`, { method: 'POST', body });

// ---- Domains and DNS ----

export type Level = 'expired' | 'critical' | 'soon' | 'healthy' | 'unknown';
export type ExpiryRow = { id: string; name: string | null; expiresOn: string | null; daysLeft: number | null; level: Level; autoRenew: boolean; renewWarning: boolean; live?: Live | null };
export type Expiry = { today: string; domains: ExpiryRow[]; certificates: ExpiryRow[] };
export const expiryPath = (org: string) => at(org, '/expiry');
export type CertificateCheck = { checked: number; changed: number; skipped: number; failed: Array<{ host: string; why: string }> };
export const checkCertificates = (org: string, find: boolean) => request<CertificateCheck>(at(org, '/certificates/check'), { method: 'POST', body: { find } });

export type PairState = 'matched' | 'missing-staging' | 'missing-production' | 'value-differs';
export type Pair = {
  id: string;
  type: string;
  name: string;
  host: string;
  stagingName: string;
  stagingHost: string;
  productionValues: string[];
  stagingValues: string[];
  ttl: number | null;
  state: PairState;
  fixable: boolean;
};
export type Compare = {
  productionCount: number;
  stagingCount: number;
  matched: number;
  missingStaging: number;
  missingProduction: number;
  differs: number;
  inSync: boolean;
  pairedTypes: string[];
  pairs: Pair[];
  types: Array<{ type: string; total: number; production: number; staging: number }>;
};
export type Staging = { domains: Array<{ id: string; domain: string | null }>; domain?: { id: string; domain: string }; compare: Compare | null };
export const stagingPath = (org: string, domain: string) => at(org, `/dns/staging${domain ? `?domain=${id(domain)}` : ''}`);
export const syncAllStaging = (org: string, domain: string) => request<{ hosts: number }>(at(org, '/dns/staging/sync-all'), { method: 'POST', body: { domain } });
export const syncStaging = (org: string, body: { domain: string; type: string; name: string }) =>
  request<{ updated: number; created: number; removed: number }>(at(org, '/dns/staging/sync'), { method: 'POST', body });

export type Route = { id: string; domain: string; location: string; target: string; host: string | null; port: number | null; tls: boolean };
export const routesPath = (org: string) => at(org, '/dns/routes');

// ---- Rate limits ----

export type RuleInput = {
  name: string;
  description: string;
  enabled: boolean;
  mode: string;
  priority: number;
  surface: string;
  app: string;
  channel: string;
  audience: string;
  operations: string;
  operationType: string;
  paths: string;
  methods: string[];
  keyBy: string;
  algorithm: string;
  limit: number;
  windowSeconds: number;
  burst: number;
  blockSeconds: number;
  exemptRoles: string[];
  exemptIps: string;
  message: string;
  notifyTeam: boolean;
};
export const createRule = (org: string, body: RuleInput) => request<{ rule: PortalRecord }>(at(org, '/rate-limits/rules'), { method: 'POST', body });
export const updateRule = (org: string, ruleId: string, version: number, body: RuleInput) =>
  request<{ rule: PortalRecord }>(at(org, `/rate-limits/rules/${id(ruleId)}`), { method: 'PUT', body: { ...body, version } });

export type TestRequest = { channel: string; surface: string; app: string; operation: string; path: string; method: string; ip: string; userId: string; roles: string[] };
export type RuleTrace = { id: string; name: string; matches: boolean; exempt: boolean; key: string | null; mode: string; skipped: string | null };
export type TestAnswer = { outcome: 'off' | 'allow-listed' | 'block-listed' | 'counted' | 'unlimited'; message: string; rules: RuleTrace[] };
export const testRequest = (org: string, body: TestRequest) => request<TestAnswer>(at(org, '/rate-limits/test'), { method: 'POST', body });

export type Step = { at: number; allowed: boolean; cooling: boolean; count: number; remaining: number; retryAfter: number };
export type Simulation = { monitor: boolean; allowed: number; refused: number; steps: Step[] };
export const simulateRule = (org: string, body: { ruleId: string; offsets: number[] }) =>
  request<Simulation>(at(org, '/rate-limits/simulate'), { method: 'POST', body });

export type System = { surface: string; app: string; breaches: number; blocked: number; ruleCount: number; lastBlockedAt: string | null; requests: number; refused: number };
export type LimitTally = { name: string; requests: number; refused: number; watched: number };
export type LimitStats = { total: LimitTally; hours: Array<{ at: string; requests: number; refused: number }>; callers: LimitTally[]; rules: LimitTally[] };
export const limitStatsPath = (org: string) => at(org, '/rate-limits/stats');
export const switchRule = (org: string, ruleId: string, enabled: boolean, version: number) =>
  request<{ rule: PortalRecord }>(at(org, `/rate-limits/rules/${id(ruleId)}/switch`), { method: 'POST', body: { enabled, version } });
export const deleteRule = (org: string, ruleId: string) => request<null>(at(org, `/rate-limits/rules/${id(ruleId)}`), { method: 'DELETE' });
export const liftAll = (org: string) => request<{ lifted: number; left: number }>(at(org, '/blocked/lift-all'), { method: 'POST' });
export const systemsPath = (org: string) => at(org, '/rate-limits/systems');
export const liftBlock = (org: string, clientId: string) => request<{ client: PortalRecord }>(at(org, `/blocked/${id(clientId)}/lift`), { method: 'POST' });

// ---- Settings ----

export type RateLimitSettings = { enabled: boolean; monitorOnly: boolean; exemptRoles: string[]; allowIps: string; blockIps: string; defaultMessage: string; headers: boolean; logBlocks: boolean; logDays: number; alertAfter: number; portals: boolean };
export type AuthSettings = { jwtExpiresIn: string | null; jwtNoExpiry: boolean };
export type DeletionSettings = { retentionDays: number; places: string[]; autoComplete: boolean; pageTitle: string; pageIntro: string };
export type SignInSettings = { keepDays: number; logDays: number; exceptionHours: number };
export type BackupSettings = { enabled: boolean; frequency: 'daily' | 'weekly'; timeOfDay: string; weekday: number; keepLast: number; utcOffset: string };
export type StatusPageSettings = { title: string; intro: string; acceptReports: boolean; acceptSubscribers: boolean };
export type ReleaseSettings = { recipients: string[]; auto: boolean };
export type BuildSettings = { enabled: boolean; channelId: string; channelName: string; problemChannelId: string; problemChannelName: string; events: string[] };
export type NoteTakerRules = {
  off: boolean; offPortals: string[]; names: Record<string, string>; maxActive: number; maxMinutes: number; maxQueue: number;
  audioRetentionHours: number; transcriptRetentionDays: number; segmentSeconds: number; aloneMinutes: number;
  cpuLimit: number; memoryLimit: number; diskLimit: number; defaultLanguage: string; consentMessage: string;
};
export type NoteTakerHealth = {
  service: { configured: boolean; reachable: boolean; active?: number; max?: number; why?: string };
  /** Meetings by state: open ones, and those of the last 24 hours. */
  now: Record<string, number>; lastDay: Record<string, number>;
  failures: Record<string, number>; costUsd: number;
};
export type NoteTaker = {
  settings: NoteTakerRules; health: NoteTakerHealth | null; heardAt: string | null; fresh: boolean; paused: string;
  server: { cpu: number; memory: number; disk: number | null } | null; portals: Array<{ id: string; name: string }>; history: Line[];
};
export const noteTakerPath = (org: string) => at(org, '/note-taker');
/** Days before something ends that people hear of it, and who hears; nobody named: the owners and admins. */
export type ItSettings = { warnDays: number; tell: string[] };
export type Settings = {
  builds: BuildSettings;
  'rate-limits': RateLimitSettings;
  authentication: AuthSettings;
  deletions: DeletionSettings;
  'sign-ins': SignInSettings;
  backups: BackupSettings;
  installers: InstallerRule;
  'note-taker': NoteTakerRules;
  'status-page': StatusPageSettings;
  releases: ReleaseSettings;
  it: ItSettings;
};
/** The sections the person may see: an organization gets its own, the platform team all of them. */
export type SettingsAnswer = { settings: Partial<Settings>; canManage: boolean };
export const settingsPath = (org: string) => at(org, '/settings');
export const saveSettings = <K extends keyof Settings>(org: string, section: K, body: Settings[K]) =>
  request<{ settings: Settings }>(`${settingsPath(org)}/${section}`, { method: 'PUT', body });

export type TokenInfo = { hasToken: boolean; createdAt: string | null; lastUsedAt: string | null; token?: string };
export const tokenPath = (org: string) => at(org, '/table-token');
export const rotateToken = (org: string) => request<TokenInfo>(tokenPath(org), { method: 'POST' });
export const revokeToken = (org: string) => request<TokenInfo>(tokenPath(org), { method: 'DELETE' });
export const tableUrl = (org: string, module: string) => `/api/tech/table/${id(org)}/${id(module)}`;

/** One line of what happened to something: who did what, and when. */
export type Line = { id: string; what: string; by: string; at: string };

// ---- Account deletions ----

export type DeletionRow = PortalRecord & { daysRemaining: number | null };
export type Deletions = { items: DeletionRow[]; retentionDays: number; autoComplete: boolean; canManage: boolean };
export type Place = { name: string; done: boolean; by: string | null; at: string | null };
/** What other portals said they keep about somebody: how many records of one list, and how many of them are in its bin. */
export type Holding = { portal: string; list: string; count: number; deleted: number; url: string | null };
export type DeletionDetail = {
  request: DeletionRow;
  places: Place[];
  traces: Array<{ what: string; count: number }>;
  elsewhere: { since: string | null; items: Holding[] };
  /** What no portal can remove. */
  stays: string[];
  history: Line[];
  canManage: boolean;
};
export const deletionsPath = (org: string) => at(org, '/deletions');
export const deletionPath = (org: string, requestId: string) => `${deletionsPath(org)}/${id(requestId)}`;
export const deletionPagePath = (org: string) => `${deletionsPath(org)}/page`;
export const requestDeletion = (org: string, body: { email: string; name: string; reason: string; channel: string }) =>
  request<{ request: PortalRecord }>(deletionsPath(org), { method: 'POST', body });
export type DeletionStep = 'complete' | 'reject' | 'cancel' | 'schedule';
export const stepDeletion = (org: string, requestId: string, step: DeletionStep, body: object) =>
  request<unknown>(`${deletionPath(org, requestId)}/${step}`, { method: step === 'schedule' ? 'PUT' : 'POST', body });
export const tickPlace = (org: string, requestId: string, place: string, done: boolean) =>
  request<unknown>(`${deletionPath(org, requestId)}/places`, { method: 'POST', body: { place, done } });

// ---- Backups ----

export type BackupSummary = {
  enabled: boolean;
  lastRunAt: string | null;
  lastDueAt: string | null;
  nextRunAt: string | null;
  due: boolean;
  keepLast: number;
  toExpire: number;
  byStatus: Record<string, number>;
  completedSizeMb: number;
  canManage: boolean;
};
export const backupSummaryPath = (org: string) => at(org, '/backups/summary');
export const pruneBackups = (org: string) => request<{ expired: number }>(at(org, '/backups/prune'), { method: 'POST' });

// ---- Runtime health ----

type Tally = { errors: number; crashes: number; warnings: number };
export type Runtime = {
  hours: number;
  since: string;
  until: string;
  totals: Tally & { events: number };
  apps: Array<Tally & { app: string; lastAt: string }>;
  routes: Array<{ page: string; failures: number; lastAt: string; lastMessage: string }>;
  operations: Array<{ operation: string; failures: number; lastAt: string; lastMessage: string }>;
  trend: { bucket: 'hour' | 'day'; points: Array<Tally & { at: string }> };
  deployments: Array<{ id: string; release: string | null; environment: string | null; date: string }>;
};
export const runtimePath = (org: string, hours: number) => at(org, `/runtime?hours=${hours}`);

// ---- Package updates ----

export type PackageRow = PortalRecord & { grade: string; stale: boolean };
/** One package that projects declare differently. */
export type Drift = { package: string; registry: string; ranges: Array<{ range: string; projects: string[] }> };
export type PackageReport = {
  counts: Record<string, number>;
  projects: Array<{ project: string; total: number; outdated: number; major: number }>;
  drift: Drift[];
  items: PackageRow[];
};
export const packagesPath = (org: string) => at(org, '/packages');
export const refreshPackages = (org: string) => request<{ checked: number; changed: number; unanswered: number }>(`${packagesPath(org)}/refresh`, { method: 'POST' });
export const importPackages = (org: string, body: { project: string; text: string }) =>
  request<{ found: number; added: number; updated: number; removed: number }>(`${packagesPath(org)}/import`, { method: 'POST', body });

// ---- Verifications ----

/** `over`: the exception was approved, and its time is up. */
export type Verifications = { items: Array<PortalRecord & { over?: boolean }>; canManage: boolean; me: string };
export const verificationsPath = (org: string) => at(org, '/verifications');
export const decideVerification = (org: string, requestId: string, body: { approve: boolean; note: string }) =>
  request<{ request: PortalRecord }>(`${verificationsPath(org)}/${id(requestId)}/decide`, { method: 'POST', body });

// ---- Sign-in log ----

export type SignInPage = {
  items: PortalRecord[];
  total: number;
  page: number;
  pageSize: number;
  stats: { today: number; failedToday: number; people: number; waiting: number };
  keepDays: number;
};
export type SignInDetail = {
  signIn: PortalRecord;
  ip: string | null;
  latitude: number | null;
  longitude: number | null;
  accuracy: number | null;
  others: PortalRecord[];
  seen: Line[];
};
export const signInsPath = (org: string, query: Record<string, string>) => {
  const said = Object.entries(query).filter(([, v]) => v);
  return `${at(org, '/sign-ins')}?${new URLSearchParams(said).toString()}`;
};
export const signInPath = (org: string, signInId: string) => at(org, `/sign-ins/${id(signInId)}`);
export const signInLooksPath = (org: string) => at(org, '/sign-ins/seen');

// ---- Problem reports ----

export type ReportSummary = { open: number; investigating: number; urgent: number; newToday: number; services: Array<{ name: string; count: number }> };
export type ReportDetail = { report: PortalRecord; similar: PortalRecord[]; history: Line[] };
export const reportSummaryPath = (org: string) => at(org, '/reports/summary');
export const reportPath = (org: string, reportId: string) => at(org, `/reports/${id(reportId)}`);
export const moveReport = (org: string, reportId: string, body: { status: string; severity: string; resolution: string; version: number }) =>
  request<unknown>(reportPath(org, reportId), { method: 'PUT', body });
export const makeFromReport = (org: string, reportId: string, what: 'incident' | 'issue') => request<unknown>(`${reportPath(org, reportId)}/${what}`, { method: 'POST' });

// ---- DNS records as the internet answers them ----

export type DnsSeen = { id: string; host: string; type: string; value: string; state: string; seen: string[]; error: string | null };
export type DnsLive = { items: DnsSeen[]; counts: Record<string, number>; checkedAt: string | null };
export type DnsFound = { type: string; name: string; value: string; ttl: number | null; priority: number | null };
export const dnsLivePath = (org: string) => at(org, '/dns/live');
export const checkDns = (org: string) => request<DnsLive>(dnsLivePath(org), { method: 'POST' });
const dnsFoundPath = (org: string) => at(org, '/dns/found');
export const findDns = (org: string, domain: string) => request<{ domain: string; items: DnsFound[] }>(`${dnsFoundPath(org)}?domain=${id(domain)}`);
export const addDns = (org: string, domain: string, records: DnsFound[]) =>
  request<{ added: number; left: string[] }>(dnsFoundPath(org), { method: 'POST', body: { domain, records } });

// ---- Environments ----

export type EnvCell = { id: string; present: boolean; required: boolean; managed?: boolean; secret: boolean; rotatedOn: string | null };
export type EnvMatrix = {
  environments: string[];
  services: string[];
  missing: number;
  rows: Array<{ service: string; name: string; cells: Record<string, EnvCell> }>;
};
export const environmentsPath = (org: string) => at(org, '/environments');
export const importKeys = (org: string, body: { service: string; environment: string; names: string[]; present: boolean }) =>
  request<{ added: number; already: number; managed?: number }>(`${environmentsPath(org)}/names`, { method: 'POST', body });
export const compareKeys = (org: string, environment: string) =>
  request<{ added: number; nowSet: number; nowMissing: number }>(`${environmentsPath(org)}/server`, { method: 'POST', body: { environment } });

// ---- The machine and its database ----

export type Room = { used: number; total: number; percent: number };
export type Reading = {
  readable: true;
  days: number;
  now: { cores: number; cpu: number; load: number[]; memory: Room; swap: Room; disk: Room | null; upSeconds: number | null; system: string | null };
  levels: Record<'cpu' | 'memory' | 'disk' | 'load', { usual: number; peak: number }>;
  points: Array<{ at: string; cpu: number; memory: number; disk: number; load: number }>;
  advice: Array<{ tone: 'error' | 'warning' | 'info' | 'success'; text: string }>;
};
export type ServerInfo = Reading | { readable: false };
export const serverPath = (org: string, days: number) => at(org, `/server?days=${days}`);

type Pace = { requests: number; failed: number; averageMs: number; p95Ms: number; longestMs: number };
/** What the portals answered: together, over time, and each of them. */
export type Traffic = { total: Pace; points: Array<Pace & { at: string }>; portals: Array<Pace & { name: string }> };
export const trafficPath = (org: string, days: number) => at(org, `/server/traffic?days=${days}`);

/** Sizes in bytes; `parts` are the collections of a database, the indexes of a collection. Null where this portal may not ask. */
export type Measured = { name: string; parts: number | null; records: number | null; data: number | null; stored: number | null; indexes: number | null };
export type DatabaseInfo = {
  health: { answers: boolean; ms: number; version: string | null; upSeconds: number | null; connections: { current: number; available: number } | null };
  disk: Room | null;
  own: string;
  chosen: string;
  databases: Measured[];
  collections: Measured[];
  collectionCount: number;
};
export const databasePath = (org: string, name: string) => at(org, `/database${name ? `?name=${id(name)}` : ''}`);

// ---- Secrets (the server's keys, platform admins only) ----

export type SecretRow = { id: string; name: string; source: string; service: string; fingerprint: string; length: number; note: string | null };
export type SecretReveal = { name: string; source: string; by: string; at: string | null };
export type SecretList = { configured: boolean; writtenAt?: string | null; secrets: SecretRow[]; reveals: SecretReveal[] };

export const secretsPath = (org: string) => at(org, '/secrets');
export const revealSecret = (org: string, secretId: string) =>
  request<{ id: string; name: string; source: string; value: string }>(`${secretsPath(org)}/${id(secretId)}/reveal`, { method: 'POST' });

// ---------- payments (Razorpay, platform admins only) ----------

export type PaymentSettings = {
  /** The server has PAYMENTS_KEY, so secrets can be stored. */
  configured: boolean;
  provider: 'razorpay';
  enabled: boolean;
  keyId: string;
  mode: string;
  keySecretSet: boolean;
  webhookSecretSet: boolean;
  keySecretHint: string | null;
  webhookUrl: string;
  updatedAt: string | null;
  updatedBy: string | null;
  version: number | null;
};
export type PaymentInput = { keyId: string; keySecret?: string; webhookSecret?: string; enabled: boolean };
export const paymentsPath = (org: string) => at(org, '/payments');
export const savePayments = (org: string, body: PaymentInput) => request<PaymentSettings>(paymentsPath(org), { method: 'PUT', body });

// ---- Status page, monitors and incidents ----

/** One line of an incident's timeline; the public page has only the first three. */
export type Update = { status: string; message: string; at: string; id?: string; by?: string; edited?: boolean };
export type PageIncident = { title: string; severity: string; status: string; impact: string | null; services: string[] | null; startedAt: string | null; resolvedAt: string | null; updates: Update[] };
export type PageService = { name: string; group: string | null; description: string | null; state: string; uptime: number | null; days: Array<number | null> };
export type PublicStatus = {
  title: string;
  intro: string;
  acceptReports: boolean;
  acceptSubscribers: boolean;
  overall: string;
  checkedAt: string | null;
  services: PageService[];
  open: PageIncident[];
  past: PageIncident[];
  maintenance: Array<{ title: string; details: string | null; services: string[] | null; startsAt: string; endsAt: string; status: string }>;
};
/** Where a public page is online. */
export type PageLink = { url: string; createdAt: string };
export type StatusDesk = { link: PageLink | null; subscribers: number; page: PublicStatus; open: Array<{ incident: PortalRecord; updates: Update[] }>; quiet: number; canManage: boolean };
export const statusPath = (org: string) => at(org, '/status');
export const statusLinkPath = (org: string) => at(org, '/status/link');
/** Puts a public page online at a new address, or takes it offline. */
export const publishPage = (path: string) => request<unknown>(path, { method: 'POST' });
export const withdrawPage = (path: string) => request<null>(path, { method: 'DELETE' });

export type Subscriber = { id: string; email: string; confirmed: boolean; askedAt: string };
export const subscribersPath = (org: string) => at(org, '/status/subscribers');
export const removeSubscriber = (org: string, who: string) => request<null>(`${subscribersPath(org)}/${id(who)}`, { method: 'DELETE' });
/** An email Tech asked Communications to send, and how that went. */
export type Mail = { id: string; to: string; subject: string; status: string; error: string | null; by: string; at: string };
export const incidentMailsPath = (org: string, incidentId: string) => at(org, `/status/mails/${id(incidentId)}`);

type Certificate = { issuer: string | null; validTo: string; daysLeft: number };
export type MonitorState = {
  up: boolean | null;
  since: string | null;
  checkedAt: string | null;
  status: number | null;
  ms: number;
  error: string | null;
  certificate: Certificate | null;
};
export type MonitorRow = PortalRecord & {
  state: MonitorState;
  uptime: { day: number | null; week: number | null; month: number | null; quarter: number | null };
  averageMs: number | null;
  days: Array<number | null>;
};
export type Check = { at: string; ok: boolean; ms: number; status: number | null; error: string | null };
export type MonitorDetail = { monitor: MonitorRow; checks: Check[]; incidents: PortalRecord[] };
export const monitorsPath = (org: string) => at(org, '/monitors');
export const monitorPath = (org: string, monitorId: string) => `${monitorsPath(org)}/${id(monitorId)}`;
export const checkMonitor = (org: string, monitorId: string) => request<MonitorDetail>(`${monitorPath(org, monitorId)}/check`, { method: 'POST' });

export type Timeline = { incident: PortalRecord; updates: Update[] };
export const timelinePath = (org: string, incidentId: string) => at(org, `/incidents/${id(incidentId)}/updates`);
export const postUpdate = (org: string, incidentId: string, body: { status: string; message: string }) =>
  request<Timeline>(timelinePath(org, incidentId), { method: 'POST', body });
export const rewordUpdate = (org: string, incidentId: string, updateId: string, text: string) =>
  request<unknown>(`${timelinePath(org, incidentId)}/${id(updateId)}`, { method: 'PUT', body: { message: text } });
export const removeUpdate = (org: string, incidentId: string, updateId: string) =>
  request<unknown>(`${timelinePath(org, incidentId)}/${id(updateId)}`, { method: 'DELETE' });

// ---- Errors and releases ----

export type DayCount = { day: string; count: number };
export type ErrorSummary = { open: number; newToday: number; cameBack: number; today: number; usual: number; days: DayCount[] };
export type ErrorDetail = { error: PortalRecord; days: DayCount[] };
export const errorsPath = (org: string, errorId: string) => at(org, `/errors/${id(errorId)}`);
/** Words for a coding assistant about one error, or about all open ones. */
export const fixPrompt = (org: string, errorId?: string) =>
  request<{ text: string; errors: number; open: number }>(at(org, `/errors/fix-prompt${errorId ? `?id=${id(errorId)}` : ''}`));
export const errorSummaryPath = (org: string) => at(org, '/errors/summary');
export const triageError = (org: string, errorId: string, body: { status?: string; assignee?: string; version: number }) =>
  request<unknown>(errorsPath(org, errorId), { method: 'PUT', body });
export const sendError = (org: string, errorId: string, to: 'issue' | 'bug') => request<unknown>(`${errorsPath(org, errorId)}/${to}`, { method: 'POST' });

export type ReleaseRow = {
  id: string;
  release: string;
  name: string | null;
  environment: string;
  status: string;
  smokeTest?: string | null;
  services?: string[] | null;
  startedAt?: string | null;
  finishedAt?: string | null;
  runUrl?: string | null;
  releaseDate: string;
  before: number;
  after: number;
  worse: boolean;
  began: Array<{ id: string; title: string; status: string }>;
};
export const comparePath = (org: string) => at(org, '/releases/compare');

// ---- What the internet says about a domain ----

export type Live = {
  checkedAt: string;
  status: number | null;
  error: string | null;
  certificate: Certificate | null;
  registryEnds: string | null;
  registrar: string | null;
  registryError: string | null;
  registration?: Registration | null;
};
/** Somebody a registration names, as far as the registry shows them. */
export type RegistryContact = { role: string; name: string | null; company: string | null; email: string | null; phone: string | null; address: string | null; hidden: boolean };
/** `private`: null when the registry names nobody. `after`: where a registration stands once its last day has passed. */
export type Registration = {
  states: string[]; locked: boolean; transferProtected: boolean; deleteProtected: boolean; private: boolean | null; after: string | null; signed: boolean | null;
  contacts: RegistryContact[]; nameservers: string[]; registeredOn: string | null; changedOn: string | null;
};
export const checkDomains = (org: string) => request<{ checked: number }>(at(org, '/domains/check'), { method: 'POST' });

// ---- API keys ----

export type ApiKey = { id: string; name: string; use: string; hint: string; createdBy: string; createdAt: string; lastUsedAt: string | null; revokedAt: string | null };
export const keysPath = (org: string) => at(org, '/keys');
export const createKey = (org: string, body: { name: string; use: string }) => request<ApiKey & { key: string }>(keysPath(org), { method: 'POST', body });
export const revokeKey = (org: string, keyId: string) => request<null>(`${keysPath(org)}/${id(keyId)}`, { method: 'DELETE' });

// ---- dashapp's own portals (platform admins only) ----

export type PortalHealthRow = {
  id: string;
  name: string;
  url: string;
  ms: number;
  state: string;
  error: string | null;
  /** "maintenance" or "coming-soon" while it is closed. */
  mode?: string | null;
  database?: string | null;
  events?: string | null;
  cache?: { status: string; hits?: number; misses?: number } | null;
};
export const portalsPath = (org: string) => at(org, '/portals');

export type RouteFailures = { total: number; messages: Array<{ message: string; failures: number; lastAt: string }>; latest: PortalRecord[] };
export const failuresPath = (org: string, hours: number, of: 'page' | 'operation', name: string) => at(org, `/runtime/failures?hours=${hours}&${of}=${id(name)}`);

export type PlanRow = { key: string; name: string; does: string; changes: string[] };
export const previewImport = (org: string, file: unknown) => request<{ plan: PlanRow[] }>(`${flagsPath(org)}/import?preview=true`, { method: 'POST', body: file });

// ---- The portals that are closed for a while ----

export type PortalMode = { portal: string; name: string; mode: string; message: string; startsAt?: string | null; endsAt?: string | null; by?: string; at?: string | null; now: boolean };
export const modesPath = (org: string) => at(org, '/portal-modes');
export const saveMode = (org: string, portal: string, body: object) => request<unknown>(`${modesPath(org)}/${id(portal)}`, { method: 'PUT', body });

// ---- The code before the server's keys ----

export type Unlock = { on: boolean; openUntil: string | null; minutes: number; history: Line[] };
export const unlockPath = (org: string) => `${secretsPath(org)}/unlock`;
export const askUnlockCode = (org: string) => request<{ ask: string; minutes: number }>(`${unlockPath(org)}/code`, { method: 'POST' });
export const unlock = (org: string, body: { ask: string; code: string; on?: boolean }) => request<unknown>(unlockPath(org), { method: 'POST', body });

// ---- What goes wrong inside DashApp itself ----

export type OwnErrors = {
  total: number;
  days: Array<{ day: string; count: number }>;
  portals: Array<{ name: string; page: number; server: number }>;
  top: Array<{ id: string; portal: string; side: string; name: string; message: string; page: string; release: string; count: number; last: string }>;
};
export const ownErrorsPath = (org: string, span: number) => at(org, `/runtime/own?days=${span}`);

export type JobStatus = 'ok' | 'running' | 'waiting' | 'failing' | 'overdue' | 'stalled';
export type ScheduledJob = {
  id: string; portal: string; job: string; own: boolean; about?: string | null; status: JobStatus;
  runs: number | null; failures: number; consecutive: number | null; lastOk: string | null; lastFailure: string | null;
  lastError: string | null; lastSeconds: number | null; next: string | null;
};
export type ScheduledJobs = { days: number; problems: number; jobs: ScheduledJob[] };
export const scheduledJobsPath = (org: string, span: number) => at(org, `/runtime/jobs?days=${span}`);
export const runJob = (org: string, job: string) => request<unknown>(at(org, '/runtime/jobs'), { method: 'POST', body: { id: job } });

// ---- Apps in stores ----

export type StoreApp = { id: string; name: string; platform: string; identifier: string; storeUrl: string | null; minimumVersion: string | null; notice: string };
export type AppRelease = { id: string; version: string; number: number; track: string; state: string; percent: number; notes: string; why: string; by: string; at: string; changedAt: string };
export type AppRow = StoreApp & { latest: string | null; devices: number; outdated: number; running: AppRelease | null };
export type AppBuild = {
  id: string; version: string; number: number; environment: string; status: string; by: string; at: string;
  identifier: string | null; commit: string | null; url: string | null; signingExpires: string | null; notes: string | null;
};
export type Installs = {
  days: number; devices: number; outdated: number; blocked: number; noticed: number; latest: string | null;
  versions: Array<{ version: string; count: number; update: string }>;
  systems: Array<{ name: string; count: number }>;
};
export type AppDetail = { app: StoreApp; installs: Installs; builds: AppBuild[]; releases: AppRelease[]; history: Line[]; canManage: boolean };
export type Plan = { build: string; track: string; notes: string };
export type Checked = { verdict: string; checks: Array<{ key: string; label: string; state: string; detail: string }> };
export const appsPath = (org: string) => at(org, '/apps');
export const appPath = (org: string, app: string) => `${appsPath(org)}/${id(app)}`;
export const saveApp = (org: string, app: string | null, body: object) => request<{ app: StoreApp }>(app ? appPath(org, app) : appsPath(org), { method: app ? 'PUT' : 'POST', body });
export const removeApp = (org: string, app: string) => request<null>(appPath(org, app), { method: 'DELETE' });
export const addBuild = (org: string, app: string, body: object) => request<unknown>(`${appPath(org, app)}/builds`, { method: 'POST', body });
export const checkRelease = (org: string, app: string, body: Plan) => request<Checked>(`${appPath(org, app)}/check`, { method: 'POST', body });
export const startRelease = (org: string, app: string, body: Plan & { accept: boolean; confirm: string }) => request<unknown>(`${appPath(org, app)}/releases`, { method: 'POST', body });
export const moveRelease = (org: string, app: string, release: string, body: object) => request<unknown>(`${appPath(org, app)}/releases/${id(release)}`, { method: 'PUT', body });

// ---- Release notes by email ----

export type ReleaseNotes = { release: PortalRecord; recipients: string[]; mails: Mail[]; canManage: boolean };
export type NotesDraft = { notes: string; by: string; why?: string };
export const notesPath = (org: string, release: string) => at(org, `/releases/${id(release)}/notes`);
export const draftNotes = (org: string, release: string, body: { commits: string; ai: boolean }) => request<NotesDraft>(`${notesPath(org, release)}/draft`, { method: 'POST', body });
export const sendNotes = (org: string, release: string, body: object) => request<{ sent: number }>(`${notesPath(org, release)}/send`, { method: 'POST', body });

// ---- Build and release messages to Slack ----

export type SlackChannel = { id: string; name: string; private: boolean; member: boolean };
export type BuildEvent = { key: string; label: string; problem: boolean };
export type BuildPost = { id: string; event: string; title: string; channel: string; status: string; error: string | null; by: string; at: string };
export type BuildsOverview = { settings: BuildSettings; events: BuildEvent[]; posts: BuildPost[] };
export const buildsPath = (org: string) => at(org, '/builds');
export const slackChannelsPath = (org: string) => at(org, '/builds/channels');
export const testBuildMessage = (org: string) => request<{ sent: boolean }>(at(org, '/builds/test'), { method: 'POST' });

// ---- DNS records at the provider, through the connection in Integrations ----

export type ManagedDomain = { id: string; domain: string; reachable: boolean; allowed: boolean };
export type ManagedDomains = { connected: boolean; message: string | null; domains: ManagedDomain[] };
export type ProviderRecord = { id: string; type: string; name: string; relative: string; content: string; ttl: number | null; proxied: boolean | null; priority: number | null; listed: boolean };
export type ProviderRecords = { domain: string; records: ProviderRecord[]; nameservers: string[] };
export type RecordDraft = { id?: string; type: string; name: string; content: string; ttl?: number | null; proxied?: boolean | null; priority?: number | null };
export type DnsChange = { action: 'save' | 'delete'; record?: RecordDraft; id?: string; confirm?: boolean; reason?: string };
export type DnsPreview = { domain: string; action: string; before: Record<string, unknown> | null; after: Record<string, unknown> | null; warnings: string[] };
export type DnsDone = { done: boolean; domain: string; action: string; before: Record<string, unknown> | null; after: Record<string, unknown> | null };
export type DnsHistoryLine = { id: string; action: string; reason: string; by: string; via: string; ok: boolean; error: string | null; at: string; before: Record<string, unknown> | null; after: Record<string, unknown> | null };
export const managedDnsPath = (org: string) => at(org, '/dns/manage');
export const providerRecordsPath = (org: string, domain: string) => at(org, `/dns/manage/${id(domain)}/records`);
export const dnsHistoryPath = (org: string, domain: string) => at(org, `/dns/manage/${id(domain)}/history`);
export const previewDnsChange = (org: string, domain: string, body: DnsChange) => request<DnsPreview>(at(org, `/dns/manage/${id(domain)}/preview`), { method: 'POST', body });
export const applyDnsChange = (org: string, domain: string, body: DnsChange) => request<DnsDone>(at(org, `/dns/manage/${id(domain)}/apply`), { method: 'POST', body });
export type DnsMoveInput = { from: string; to: string; confirm?: boolean; reason?: string };
export type DnsMovePlan = { domain: string; copy: Array<{ type: string; relative: string; content: string }>; left: Array<{ type: string; name: string; content: string; why: string }>; nameservers: string[]; steps: string[] };
export type DnsMoved = { domain: string; copied: number; failed: Array<{ type: string; name: string; error: string }>; nameservers: string[]; steps: string[] };
export const planDnsMove = (org: string, domain: string, body: DnsMoveInput) => request<DnsMovePlan>(at(org, `/dns/move/${id(domain)}/plan`), { method: 'POST', body });
export const applyDnsMove = (org: string, domain: string, body: DnsMoveInput) => request<DnsMoved>(at(org, `/dns/move/${id(domain)}/apply`), { method: 'POST', body });

// ---- Apps in the stores ----

export type CheckItem = { key: string; label: string; state: string; detail: string; fix: string };
export type StoreRow = {
  id: string; name: string; platform: string; store: string; identifier: string; version: string | null; storeState: string; liveVersion: string;
  lastSent: string | null; lastSentVersion: string | null; blockers: CheckItem[]; warnings: number; error: string; readAt: string;
};
export type StoreSettings = {
  countries: string; territories: string[]; distribution: string; repo: string; path: string; ref: string;
  contactFirstName: string; contactLastName: string; contactEmail: string; contactPhone: string;
};
export type StoreListing = {
  locale: string; title: string; subtitle: string; shortDescription: string; description: string; keywords: string; promotionalText: string;
  whatsNew: string; screenshots: string[]; icon: string; featureGraphic: string; by: string; at: string; pushedAt: string | null;
};
export type StoreReview = { id: string; version: string; build: number; status: string; steps: Array<{ key: string; status: string; detail: string }>; by: string; at: string };
export type StoreDetail = {
  app: { id: string; name: string; platform: string; identifier: string }; settings: StoreSettings; error: string; readAt: string;
  checklist: CheckItem[]; listings: StoreListing[]; reviews: StoreReview[]; canManage: boolean;
};
type Said = { message: string };

export const storeStatusPath = (org: string, refresh = false) => at(org, `/stores/status${refresh ? '?refresh=true' : ''}`);
export const storePath = (org: string, app: string, refresh = false) => `${appPath(org, app)}/store${refresh ? '?refresh=true' : ''}`;
export const saveStoreSettings = (org: string, app: string, body: object) => request<{ settings: StoreSettings }>(storePath(org, app), { method: 'PUT', body });
export const pushCountries = (org: string, app: string) => request<Said>(`${storePath(org, app)}/availability`, { method: 'POST' });
const listingPath = (org: string, app: string, locale: string) => `${storePath(org, app)}/listings/${id(locale)}`;
export const saveListing = (org: string, app: string, locale: string, body: object) =>
  request<{ listing: StoreListing }>(listingPath(org, app, locale), { method: 'PUT', body });
export const removeListing = (org: string, app: string, locale: string) => request<null>(listingPath(org, app, locale), { method: 'DELETE' });
export const pushListing = (org: string, app: string) => request<Said>(`${storePath(org, app)}/listings/push`, { method: 'POST' });
export const syncFiles = (org: string, app: string) => request<Said>(`${storePath(org, app)}/assets-sync`, { method: 'POST' });
export const sendToReview = (org: string, app: string, build: string) =>
  request<Said & { review: StoreReview }>(`${storePath(org, app)}/review`, { method: 'POST', body: { build } });
