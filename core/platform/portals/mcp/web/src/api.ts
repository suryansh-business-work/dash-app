/** The MCP portal's API, as its pages use it. */
import { orgApi, request, withQuery } from '@dashapp/platform-ui';

export type ConnectPortal = { id: string; name: string; summary: string; url: string; problem: string | null };
export type ConnectInfo = { portals: ConnectPortal[]; readOnly: boolean; days: number[] };

export type Connection = {
  id: string; name: string; kind: 'app' | 'token'; person: string; portals: string[]; access: 'read' | 'write';
  status: 'active' | 'expired' | 'revoked'; expiresAt: string | null; returnsTo?: string | null; endedBy?: string | null; endedWhy?: string | null;
  createdAt: string; lastUsedAt: string | null; mine: boolean;
};
export type ConnectionPage = { items: Connection[]; total: number; all: boolean };

export type Share = {
  id: string; name: string; partner: string; sharedBy: string; sharedByName?: string; portal: string; tools: string[]; access: 'read' | 'write';
  status: 'waiting' | 'active' | 'declined' | 'expired' | 'revoked'; days: number; offerEndsAt: string | null; allowedAt?: string | null; expiresAt: string | null;
  endedBy?: string | null; endedWhy?: string | null; createdAt: string; lastUsedAt: string | null; mine: boolean;
};
export type SharePage = { items: Share[]; total: number; all: boolean };
/** What the outsider's page shows of a shared connector. */
export type OfferedTool = { name: string; about: string; kind: 'read' | 'write' };
export type Offer = {
  name: string; partner: string; org: string; by: { name: string; email: string }; portal: { id: string; name: string | null; summary: string | null };
  tools: OfferedTool[]; access: 'read' | 'write'; days: number; status: Share['status']; offerEndsAt: string | null; expiresAt: string | null;
};
export type Allowed = { status: 'active' | 'declined'; url?: string; expiresAt?: string };

export type Schema = {
  type?: string | string[]; description?: string; enum?: unknown[]; properties?: Record<string, Schema>; required?: string[];
  items?: Schema; anyOf?: Schema[]; default?: unknown; $ref?: string; $defs?: Record<string, Schema>;
};
export type Tool = { name: string; description: string; inputSchema: Schema; kind: 'read' | 'write' | 'confirm'; managers: boolean; generic: boolean };
export type ToolList = { common: Tool[]; portals: Array<{ id: string; name: string; tools: Tool[]; at: string | null }> };

export type Call = {
  id: string; at: string; portal: string; person: string; client: string | null; connection: string | null; tool: string; kind: string | null;
  module: string | null; reason: string | null; error: string | null; ok: boolean; operator: boolean; ms: number;
};
export type CallPage = { items: Call[]; total: number; page: number; pageSize: number; all: boolean; keptDays: number };

/** `read` and `written` are about how many tokens the AI app's model read and wrote in the `measured` calls. */
type Count = { calls: number; failed: number; ms: number; measured: number; read: number; written: number; cost: number | null };
export type Named = Count & { name: string };
export type Usage = {
  days: number; total: Count & { people: number }; perDay: Array<Count & { day: string }>; tools: Array<Named & { portal: string }>;
  people: Named[]; portals: Named[]; clients: Named[]; currency: string; all: boolean;
};

export type Rules = {
  enabled: boolean; readOnly: boolean; portals: string[] | null; blockedTools: string[]; who: 'admins' | 'everyone'; perHour: number;
  trustedHosts: string[]; version: number; savedBy: string | null; savedAt: string | null;
};

export type PromptPart = { text: string } | { value: string; fallback: string | null };
export type Prompt = { id: string; name: string; about: string; portal: string | null; own: boolean; parts: PromptPart[] };
export type PromptList = { items: Prompt[]; manage: boolean };

export type CoveredPortal = {
  id: string; name: string; at: string | null; tools: number; read: number; write: number; confirm: number; managers: number; off: number;
  unclear: Array<{ tool: string; explained: boolean; values: string[] }>;
};
export type CoverageReport = { common: number; portals: CoveredPortal[] };

export type Guard = { mode: 'block' | 'warn' | 'off'; version: number; savedBy: string | null; savedAt: string | null };

export type Prices = { input: number | null; output: number | null; currency: string; version: number; savedBy: string | null; savedAt: string | null };

export type Asking = {
  app: { name: string; place: string }; portal: { id: string; name: string; summary: string }; person: { email: string; name: string };
  write: boolean; orgs: Array<{ slug: string; name: string; role: string; problem: string | null; readOnly: boolean }>; days: number;
};

/** A path of the portal's API with the filled parts of `query`. */
export function api(org: string, path: string, query: Record<string, string | number> = {}): string {
  const filled = Object.entries(query).filter(([, v]) => v !== '').map(([k, v]): [string, string] => [k, String(v)]);
  return withQuery(`${orgApi(org)}/mcp/${path}`, new URLSearchParams(filled).toString());
}

export const endConnection = (org: string, id: string) => request<Connection>(api(org, `connections/${encodeURIComponent(id)}/revoke`), { method: 'POST' });
export type NewToken = { name: string; portals: string[]; write: boolean; days: number };
export const makeToken = (org: string, body: NewToken) => request<{ connection: Connection; token: string }>(api(org, 'tokens'), { method: 'POST', body });
export type NewShare = { name: string; partner: string; portal: string; tools: string[]; days: number };
export const makeShare = (org: string, body: NewShare) => request<{ share: Share; link: string }>(api(org, 'shares'), { method: 'POST', body });
export const stopShare = (org: string, id: string) => request<Share>(api(org, `shares/${encodeURIComponent(id)}/revoke`), { method: 'POST' });
export const decideShare = (body: { code: string; allow: boolean }) => request<Allowed>('/api/shared/decision', { method: 'POST', body });
export const saveRules = (org: string, body: Omit<Rules, 'savedBy' | 'savedAt'>) => request<Rules>(api(org, 'settings'), { method: 'PUT', body });
export const savePrices = (org: string, body: Omit<Prices, 'savedBy' | 'savedAt'>) => request<Prices>(api(org, 'prices'), { method: 'PUT', body });
export const saveGuard = (org: string, body: { mode: Guard['mode']; version: number }) => request<Guard>(api(org, 'guard'), { method: 'PUT', body });
export const decide = (body: { request: Record<string, string>; allow: boolean; org: string; write: boolean }) => request<{ redirect: string }>('/api/oauth/decision', { method: 'POST', body });

/** The name of a portal, or its id when the list does not have it. */
export const portalName = (portals: ReadonlyArray<{ id: string; name: string }> | undefined, id: string) => portals?.find((p) => p.id === id)?.name ?? id;
