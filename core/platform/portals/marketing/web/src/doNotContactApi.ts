/** The do-not-contact list, as the Marketing server answers it. */
import { orgApi, request } from '@dashapp/platform-ui';

export type Blocked = {
  id: string; channel: string; address: string; reason: string; source: string; note: string; lifted: boolean; createdAt: string; updatedAt: string;
  history: Array<{ at: string; by: string; what: string }>;
};
export type BlockedPage = {
  items: Blocked[]; total: number; page: number; pageSize: number; counts: Record<string, number>;
  /** What the whole address in the search stands for; `why` is null when marketing may write to it. */
  asked: { address: string; channel: string; why: string | null } | null;
};
export type BlockedAsk = { q: string; why: string; lifted: boolean; page: number };
export type AddedAnswer = { added: number; already: number; bad: number; badOnes: string[] };

const base = (org: string) => `${orgApi(org)}/do-not-contact`;
export const blockedPath = (org: string, a: BlockedAsk) => `${base(org)}?${new URLSearchParams({ q: a.q, why: a.why, lifted: String(a.lifted), page: String(a.page) })}`;
export const addBlocked = (org: string, body: { addresses: string; why: string; note: string; fromFile: boolean }) => request<AddedAnswer>(base(org), { method: 'POST', body });
export const changeBlocked = (org: string, id: string, body: { note?: string; lifted?: boolean }) => request<Blocked>(`${base(org)}/${encodeURIComponent(id)}`, { method: 'POST', body });
