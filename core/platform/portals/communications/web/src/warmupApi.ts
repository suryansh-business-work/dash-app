/** The email warm-up: its routes and the shapes they answer with (server/src/warmup). */
import { orgApi, request, type Tone, withQuery } from '@dashapp/platform-ui';

export type Status = 'warming' | 'ready' | 'needs-recovery' | 'paused' | 'error';
export const STATUS: Record<Status, [string, Tone]> = {
  warming: ['Warming up', 'info'],
  ready: ['Ready', 'good'],
  'needs-recovery': ['Needs recovery', 'warn'],
  paused: ['Paused', 'neutral'],
  error: ['Sign in again', 'bad'],
};

export type Plan = {
  startPerDay: number;
  rampPerDay: number;
  maxPerDay: number;
  replyRate: number;
  weekdaysOnly: boolean;
  windowStart: string;
  windowEnd: string;
  timezone: string;
  label: string;
  languages: string[];
  pauseFailureRate: number;
  tag: string;
  updatedAt: string;
};
export type PlanInput = Omit<Plan, 'tag' | 'updatedAt'>;

export type WarmMailbox = {
  id: string;
  email: string;
  kind: 'gmail' | 'smtp';
  enabled: boolean;
  status: Status;
  health: number | null;
  startedAt: string | null;
  day: number;
  todayQuota: number;
  maxPerDay: number | null;
  replyRate: number | null;
  languages: string[];
  lastError: string;
  lastErrorAt: string;
  sent7d: number;
  inbox7d: number;
  spam7d: number;
  replies7d: number;
  /** The connection in Integrations, and (Gmail only) what it may do for the warm-up; null when that could not be told. */
  connection: string;
  warmup: WarmupState | null;
};
export type Pool = { items: WarmMailbox[]; most: number; plan: Plan };

/** What a Gmail mailbox may do for the warm-up: it gave the permission (ready), never did (off) or has to again (reauthorize). */
export type WarmupState = 'off' | 'ready' | 'reauthorize';
export const WARMUP: Record<WarmupState, [string, Tone]> = {
  ready: ['Allowed for warm-up', 'good'],
  off: ['Not allowed for warm-up yet', 'neutral'],
  reauthorize: ['Needs permission, authorize again', 'warn'],
};

export type Account = { id: string; name: string; address: string; warmup: WarmupState | null };
export type Accounts = { gmail: Account[]; senders: Account[]; note: string };

export type Blocklist = { name: string; listed: boolean; checked: boolean };
export type Domain = {
  domain: string;
  score: number | null;
  /** The score of the look before (sending domains only). */
  before?: number | null;
  checkedAt: string | null;
  fixes: string[];
  spf?: { ok: boolean; record: string | null };
  dkim?: { ok: boolean; selector: string | null };
  dmarc?: { ok: boolean; policy: string; record: string | null };
  mx?: { ok: boolean; hosts: string[] };
  blocklists?: Blocklist[];
};

export type Domains = { items: Domain[] };

export type Dashboard = {
  mailboxes: { total: number; most: number; enabled: number; averageHealth: number | null; byStatus: Record<Status, number> };
  week: { sent: number; replies: number; failed: number; skipped: number; inbox: number; promotions: number; otherTab: number; spam: number; notFound: number; waiting: number };
  chart: Array<{ date: string; sent: number; replies: number; spam: number }>;
  days: number;
  domains: Domain[];
  plan: Plan;
};

export type Placement = 'pending' | 'inbox' | 'promotions' | 'other-tab' | 'spam' | 'not-found';
export type LogRow = {
  id: string;
  kind: 'send' | 'reply';
  fromEmail: string;
  toEmail: string;
  subject: string;
  status: 'sent' | 'failed' | 'skipped';
  error: string;
  placement: Placement;
  opened: boolean;
  rescued: boolean;
  important: boolean;
  replied: boolean;
  sentAt: string | null;
  checkedAt: string | null;
};
export type LogPage = { items: LogRow[]; total: number; page: number; pageSize: number };
export type RunReport = { sent: number; failed: number; skipped: number; found: number; rescued: number; replies: number; paused: number };

export const warmupPath = (org: string, rest = '') => `${orgApi(org)}/warmup${rest}`;
const id = encodeURIComponent;
const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });

export const dashboardPath = (org: string, days: number) => warmupPath(org, `/dashboard?days=${days}`);
export const poolPath = (org: string) => warmupPath(org, '/mailboxes');
export const accountsPath = (org: string) => warmupPath(org, '/accounts');
export const planPath = (org: string) => warmupPath(org, '/plan');
export const domainsPath = (org: string) => warmupPath(org, '/domains');
export const logPath = (org: string, query: Record<string, string>) => withQuery(warmupPath(org, '/logs'), new URLSearchParams(query).toString());

export const joinPool = (org: string, body: { connection: string; kind: string }) => post<WarmMailbox>(poolPath(org), body);
/** Where the provider's sign-in page is. */
export type Going = { id: string; url: string };
/** Signs a Gmail mailbox in again, asking for the warm-up's permission at once. */
export const authorizeAccount = (org: string, connection: string) => post<Going>(`${accountsPath(org)}/${id(connection)}/authorize`);
/** Another Gmail mailbox for the pool, signed in through the app of the one named `like`. */
export const connectGmail = (org: string, body: { like: string; name: string }) => post<Going>(accountsPath(org), body);
export const switchMailbox = (org: string, mailbox: string, on: boolean) => post<WarmMailbox>(`${poolPath(org)}/${id(mailbox)}/${on ? 'enable' : 'disable'}`);
export const runMailbox = (org: string, mailbox: string) => post<RunReport>(`${poolPath(org)}/${id(mailbox)}/run`);
export const leavePool = (org: string, mailbox: string) => request<{ removed: boolean }>(`${poolPath(org)}/${id(mailbox)}`, { method: 'DELETE' });
export const saveLimits = (org: string, mailbox: string, body: { maxPerDay: number | null; replyRate: number | null; languages: string[] }) =>
  request<WarmMailbox>(`${poolPath(org)}/${id(mailbox)}`, { method: 'PUT', body });
export const savePlan = (org: string, body: PlanInput) => request<Plan>(planPath(org), { method: 'PUT', body });
export const renewTag = (org: string) => post<Plan>(`${planPath(org)}/tag`);
export const checkDomain = (org: string, domain: string) => post<Domain>(`${domainsPath(org)}/check`, { domain });
