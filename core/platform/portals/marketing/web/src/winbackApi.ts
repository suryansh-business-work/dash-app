/** The win-back desk's routes, and the team's workload, as the Marketing server answers them. */
import { orgApi, request } from '@dashapp/platform-ui';
import { tzOffset } from './api.ts';
import type { DecideAnswer } from './foundApi.ts';

export type CallNote = { id: string; outcome: string; text: string; by: string; createdAt: string };
export type Inactive = {
  id: string; contact: string | null; name: string; email: string; phone: string; city: string;
  /** Null when no portal ever saw them; `days` then counts since they are known. */
  lastSeen: string | null; days: number; visits: number; spent: number;
  /** Why they come on no list. */
  held: string | null;
  calls: number; lastCall: CallNote | null;
};
export type Desk = { items: Inactive[]; total: number; page: number; pageSize: number; days: number };
export type DeskAsk = { days: number; called: string; everyone: boolean; q: string; page: number };

const base = (org: string) => `${orgApi(org)}/winback`;
/** Makes contacts of the customers other portals tell of who are none yet, 500 at a time. */
export const bringCustomers = (org: string) => request<{ made: number; leftOut: number; left: number }>(`${base(org)}/contacts`, { method: 'POST', body: {} });
export const deskPath = (org: string, a: DeskAsk) =>
  `${base(org)}?${new URLSearchParams({ days: String(a.days), called: a.called, everyone: String(a.everyone), q: a.q, page: String(a.page) })}`;
export const callsPath = (org: string, id: string) => `${base(org)}/${encodeURIComponent(id)}/calls`;
export const writeCall = (org: string, id: string, body: { outcome: string; text: string }) => request<CallNote>(callsPath(org, id), { method: 'POST', body });
export const putOnList = (org: string, ids: string[], audience: string) => request<DecideAnswer>(`${base(org)}/audience`, { method: 'POST', body: { ids, audience } });

export type Load = { email: string; tasks: number; overdue: number; approvals: number; comments: number; chats: number; followUps: number; all: number };
export const workloadPath = (org: string) => `${orgApi(org)}/workload?tz=${tzOffset()}`;
