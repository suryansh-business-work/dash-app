/** The Developers portal's own API (keys, clients, webhooks, docs, health and figures) and the shapes it answers with. */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';
import type { ApiEndpoint } from './apiReference.ts';

/** What a key may do with the records of each portal; a portal that is not in it is closed. `write` reads too. */
export type RecordAccess = Record<string, 'read' | 'write'>;
export type KeyInput = { name: string; client: string | null; scopes: string[]; expiresOn: string | null; notes: string; records: RecordAccess };
export type Issued = { key: PortalRecord; secret: string };
export type Rotated = Issued & { previous: PortalRecord };

export type ClientInput = {
  name: string; owner: string; contactEmail: string; environment: string; scopes: string[]; rateLimit: number; notes: string; expiresOn: string | null;
};
export type WebhookInput = { name?: string; url?: string; events?: string[]; status?: 'active' | 'paused'; version?: number };
export type WebhookSecret = { webhook: PortalRecord; secret: string };
export type WebhookTest = { ok: boolean; delivery: string; statusCode: number | null; durationMs: number; error: string | null; response: string };

export type RequestStats = {
  from: string;
  to: string;
  total: number;
  failed: number;
  errorRate: number | null;
  avgMs: number | null;
  p95Ms: number | null;
  byOutcome: Array<{ outcome: string; count: number }>;
  perDay: Array<{ day: string; total: number; failed: number }>;
};

// ---- What the API can do ----

export type Scope = { id: string; label: string; about: string };
export type ApiFault = { status: number; code: string; about: string };
export type EventModule = { id: string; name: string; all: string; events: Array<{ type: string; label: string }> };
export type EventPortal = { id: string; name: string; modules: EventModule[] };
export type ModelField = { key: string; label: string; type: string; options?: string[] };
export type ModelPortal = { id: string; name: string; modules: Array<{ id: string; name: string; titleField: string; fields: ModelField[] }> };
export type Catalogue = {
  origin: string; base: string; header: string; endpoints: ApiEndpoint[]; scopes: Scope[]; recordScopes: Scope[]; errors: ApiFault[]; events: EventPortal[]; model: ModelPortal[];
};
export type EndpointTest = {
  id: string; title: string; method: string; path: string; ok: boolean; status: number; ms: number; error: string | null; correlationId: string; response?: string;
};
export type EndpointTests = { items: EndpointTest[]; passed: number; failed: number };

// ---- Health ----

export type HealthState = 'ok' | 'warning' | 'failing' | 'idle' | 'off';
export type HealthCard = { id: string; kind: string; name: string; state: HealthState; lastAt: string | null; error: string | null; calls24h?: number; failed24h?: number };
export type Backlog = { pending: number; retrying: number; dead: number; delivered24h: number };
export type HealthPage = { channels: HealthCard[]; clients: HealthCard[]; webhooks: HealthCard[]; backlog: Backlog };
export type SetupCheck = { group: string; name: string; result: 'pass' | 'warn' | 'fail'; detail: string; section: string };
export type SetupChecks = { checks: SetupCheck[]; pass: number; warn: number; fail: number };

const post = <T>(path: string, body?: unknown) => request<T>(path, { method: 'POST', body });
const one = (org: string, what: string, id: string) => `${orgApi(org)}/${what}/${encodeURIComponent(id)}`;

export const createKey = (org: string, body: KeyInput) => post<Issued>(`${orgApi(org)}/keys`, body);
export const rotateKey = (org: string, id: string) => post<Rotated>(`${one(org, 'keys', id)}/rotate`);
export const revokeKey = (org: string, id: string) => post<{ key: PortalRecord }>(`${one(org, 'keys', id)}/revoke`);
export const setKeyAccess = (org: string, id: string, body: { records: RecordAccess; version: number }) => request<{ key: PortalRecord }>(`${one(org, 'keys', id)}/records`, { method: 'PUT', body });

export const createClient = (org: string, body: ClientInput) => post<Issued & { client: PortalRecord }>(`${orgApi(org)}/clients`, body);
export const changeClient = (org: string, id: string, body: ClientInput & { version: number }) => request<{ client: PortalRecord }>(one(org, 'clients', id), { method: 'PUT', body });
export const setClientStatus = (org: string, id: string, status: string) => post<{ client: PortalRecord }>(`${one(org, 'clients', id)}/status`, { status });

export const createWebhook = (org: string, body: WebhookInput) => post<WebhookSecret>(`${orgApi(org)}/webhooks`, body);
export const changeWebhook = (org: string, id: string, body: WebhookInput) => request<{ webhook: PortalRecord }>(one(org, 'webhooks', id), { method: 'PUT', body });
export const deleteWebhook = (org: string, id: string) => request<null>(one(org, 'webhooks', id), { method: 'DELETE' });
export const newWebhookSecret = (org: string, id: string) => post<WebhookSecret>(`${one(org, 'webhooks', id)}/secret`);
export const testWebhook = (org: string, id: string) => post<WebhookTest>(`${one(org, 'webhooks', id)}/test`);
export const retryDelivery = (org: string, id: string) => post<{ id: string; status: string }>(`${one(org, 'deliveries', id)}/retry`);

export const cataloguePath = (org: string) => `${orgApi(org)}/api/catalogue`;
export const testEndpoint = (org: string, id: string, params: Record<string, string>) => post<EndpointTest>(`${orgApi(org)}/api/test`, { id, params });
export const testEveryEndpoint = (org: string) => post<EndpointTests>(`${orgApi(org)}/api/test-all`);

export const healthPath = (org: string) => `${orgApi(org)}/health`;
export const runChecks = (org: string) => post<SetupChecks>(`${orgApi(org)}/health/checks`);
export const statsPath = (org: string, days: number) => `${orgApi(org)}/requests/stats?days=${days}`;

/** Today in the viewer's time zone, as YYYY-MM-DD. */
export function localToday(now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const list = (v: unknown): string[] => (Array.isArray(v) ? (v as string[]) : []);
/** The access to records a key has now. */
export const accessOf = (key: PortalRecord): RecordAccess => Object.fromEntries([
  ...list(key.values.readPortals).map((p) => [p, 'read'] as const),
  ...list(key.values.writePortals).map((p) => [p, 'write'] as const),
]);
