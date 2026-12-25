/** The Logs portal's own API (searching, deleting, figures, alerts, keys, settings) and the shapes it answers with. */
import { orgApi, request, type ColumnFilter, type PortalRecord, type TableQuery, type Tone } from '@dashapp/platform-ui';

export type Named = { name: string; count: number };
export type Monitoring = {
  days: number;
  from: string;
  to: string;
  telemetry: {
    total: number;
    byLevel: Record<string, number>;
    productionErrors: number;
    perDay: Array<{ day: string; error: number; warn: number; info: number; debug: number }>;
    topErrors: Array<{ summary: string; errorName: string; page: string; count: number; lastSeen: string; id: string }>;
    errors: { current: number; previous: number; ratio: number | null };
  };
  messages: Array<{ channel: string; total: number; sent: number; delivered: number; failed: number; cost: number; rate: number | null }>;
  payments: { total: number; captured: number; capturedAmount: number; failed: number; refunded: number; successRate: number | null };
  blocked: { enforced: number; monitored: number; topRules: Named[] };
  events: { total: number; bySource: Named[] };
  /** What other portals told, counted, with the days before. */
  happened: Array<Named & { before: number }>;
  alerts: Array<{ id: string; name: string; watch: string; pattern: string; severity: string; matched: number; raised: number }>;
  /** The same figures of the days before. */
  before: { logs: number; deliveredRate: number | null; messages: number; capturedAmount: number; paymentRate: number | null; blocked: number; events: number };
  targets: Targets;
};

/** What the rate limits did in the last 24 hours. */
export type BlockedStats = {
  at: string; refused: number; watched: number; hours: Array<{ at: string; refused: number; watched: number }>;
  rules: Named[]; callers: Named[]; portals: Named[];
};

/** What the organization aims for; null where it has no target. */
export type Targets = { errorsPerDay: number | null; deliveryRate: number | null; paymentSuccess: number | null; blockedPerDay: number | null };
export type LogSettings = { levels: Record<string, { on: boolean; days: number }>; messageDays: number; messagePrices: MessagePrice[]; targets: Targets };
/** What one message costs; an empty code is every country, an empty category every kind of WhatsApp message without a price of its own. */
export type MessagePrice = { channel: string; countryCode: string; category?: string; price: number };
/** Errors that are the same one. */
export type ErrorState = 'open' | 'resolved' | 'ignored';
export type ErrorGroup = {
  id: string; title: string | null; errorName: string | null; message: string | null; app: string | null; platform: string | null; page: string | null;
  component: string | null; status: ErrorState; note: string | null; count: number; people: number; returns: number; releases: string[];
  environments: string[]; firstSeenAt: string; lastSeenAt: string; statusAt: string | null; statusBy: string | null; againAt: string | null;
  bugAt: string | null; bugBy: string | null;
};
export type ErrorList = { items: ErrorGroup[]; total: number; page: number; pageSize: number; states: Record<ErrorState, number>; apps: string[] };
export type ErrorDetail = ErrorGroup & {
  stack: string | null; days: Array<{ day: string; count: number }>;
  logs: Array<{ id: string; at: string; page: string | null; environment: string | null; release: string | null }>;
};
export type LogKey = { id: string; name: string; may: 'write' | 'read'; ends: string; by: string; createdAt: string; usedAt: string | null; revokedAt: string | null; logs: number; sites: string[] };
export type AlertNow = {
  id: string; name: string; what: string; severity: string; state: 'off' | 'quiet' | 'watching'; minutes: number; rise: boolean; threshold: number;
  count: number; usual: number | null; raisedAt: string | null; channel: string; to: string;
};
export type PaymentTotal = { status: string; count: number; amount: number; fee: number; refunded: number };
/** One page of a search; `at` is when it was counted. */
export type Found = { items: PortalRecord[]; total: number; at: string; totals?: PaymentTotal[] };

export const monitoringPath = (org: string, period: string) => `${orgApi(org)}/monitoring?${period}`;

/** Days of a filter as the moments they start and end for the viewer. */
function inMyZone(filter: ColumnFilter): ColumnFilter {
  const start = (day: string) => new Date(`${day}T00:00:00`).toISOString();
  const end = (day: string) => new Date(`${day}T23:59:59`).toISOString();
  if (filter.op === 'between') return { ...filter, values: [start(filter.values![0]!), end(filter.values![1]!)] };
  return { ...filter, value: filter.op === 'gte' ? start(filter.value!) : end(filter.value!) };
}

const TIMES = new Set(['occurredAt', 'sentAt']);

/** What a table asks for, as the server takes it. */
export const searchBody = (query: Pick<TableQuery, 'search' | 'filters'>) =>
  ({ q: query.search, filters: query.filters.map((f) => (TIMES.has(f.field) ? inMyZone(f) : f)) });

export const searchLogs = (org: string, module: string, query: TableQuery, signal?: AbortSignal) =>
  request<Found>(`${orgApi(org)}/logs/${module}/search`, {
    method: 'POST', signal, body: { ...searchBody(query), sort: query.sort, page: query.page, pageSize: query.pageSize },
  });
export const deleteLogs = (org: string, module: string, body: object) =>
  request<{ deleted: number }>(`${orgApi(org)}/logs/${module}/delete`, { method: 'POST', body });

export const settingsPath = (org: string) => `${orgApi(org)}/log-settings`;
export const saveSettings = (org: string, body: LogSettings) => request<LogSettings>(settingsPath(org), { method: 'PUT', body });
export const blockedPath = (org: string) => `${orgApi(org)}/blocked-stats`;
export const keysPath = (org: string) => `${orgApi(org)}/log-keys`;
export const makeKey = (org: string, body: { name: string; may: string; sites: string[] }) => request<LogKey & { key: string }>(keysPath(org), { method: 'POST', body });
export const revokeKey = (org: string, id: string) => request(`${keysPath(org)}/${id}`, { method: 'DELETE' });
export const alertsPath = (org: string) => `${orgApi(org)}/alerts/now`;
export const testAlert = (org: string, id: string) => request<{ to: string }>(`${orgApi(org)}/alerts/${id}/test`, { method: 'POST', body: {} });

export const importLogs = (org: string, logs: Record<string, unknown>[]) =>
  request<{ created: number; skipped: number }>(`${orgApi(org)}/telemetry/import`, { method: 'POST', body: { dashapp_logs_export: 1, logs } });

const LEVEL_TONE: Record<string, Tone> = { error: 'bad', warn: 'warn', info: 'info', debug: 'neutral' };
const ENV_TONE: Record<string, Tone> = { production: 'bad', staging: 'warn', development: 'neutral' };
const STATUS_TONE: Record<string, Tone> = {
  delivered: 'good', read: 'good', sent: 'info', queued: 'neutral', bounced: 'bad', failed: 'bad',
  pending: 'neutral', skipped: 'warn', cancelled: 'neutral', draft: 'neutral', planned: 'neutral', scheduled: 'neutral', 'pending-approval': 'warn',
  active: 'info', running: 'info', paused: 'warn', completed: 'good', done: 'good',
  captured: 'good', authorized: 'info', created: 'neutral', refunded: 'warn', 'partially-refunded': 'warn', disputed: 'bad',
};

/** The colour of a log's level, environment or status chip. */
export function tone(field: string, value: string): Tone | undefined {
  if (field === 'level') return LEVEL_TONE[value];
  if (field === 'environment') return ENV_TONE[value];
  if (field === 'status') return STATUS_TONE[value];
  if (field === 'mode') return value === 'enforce' ? 'bad' : 'warn';
  return undefined;
}

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');

/** The `?log=<id>` of the address: the log open in the explorer. */
export function openLogId(search = window.location.search): string | null {
  return new URLSearchParams(search).get('log');
}
