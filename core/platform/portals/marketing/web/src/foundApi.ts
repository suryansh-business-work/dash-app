/** The routes of the contacts somebody found, before they are contacts, and the shapes the Marketing server answers with. */
import { orgApi, request } from '@dashapp/platform-ui';

const enc = encodeURIComponent;

/** How well somebody fits, what to write to them, and who did. */
export type Outreach = { fit: number | null; why: string; first: string; reminder: string; written: Array<{ at: number; by: string }>; /** When a reminder is due; 0 for none. */ due: number };
export type FoundContact = {
  id: string; name: string; email: string; phone: string; company: string; city: string; handle: string; network: string; website: string; about: string; url: string; source: string;
  search: string; owner: string; status: string; note: string; contact: string; outreach: Outreach;
  /** The contact somebody already is, when they are on the list as new. */
  same?: { id: string; name: string; email: string; phone: string; company: string } | null;
};
export type FoundList = {
  items: FoundContact[]; total: number; page: number; pageSize: number; counts: Record<string, number>; connected: string[]; manager: boolean;
};
export type FoundAsk = { status: string; source: string; owner: string; q: string; page: number; view: string; sort: string };

/** The list with only what is asked for in the address. */
export function foundPath(org: string, ask: FoundAsk): string {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(ask)) if (value) query.set(key, String(value));
  return `${orgApi(org)}/found-contacts?${query}`;
}

export type FoundSearch = { source: string; what: string; area: string; owner: string };
export const findContacts = (org: string, body: FoundSearch) => request<{ added: number; again: number }>(`${orgApi(org)}/found-contacts/search`, { method: 'POST', body });

export type FoundEdit = { name: string; email: string; phone: string; company: string; city: string; website: string; owner: string };
export const editFound = (org: string, id: string, body: FoundEdit) => request<FoundContact>(`${orgApi(org)}/found-contacts/${enc(id)}`, { method: 'PUT', body });
/** Looks for an email address and a phone number on their website. */
export const readWebsite = (org: string, id: string) => request<FoundContact & { learned: string[] }>(`${orgApi(org)}/found-contacts/${enc(id)}/read`, { method: 'POST', body: {} });

/** AI says how well they fit and drafts what to write; at most ten at once. */
export const judgeFound = (org: string, ids: string[], about: string) => request<{ done: number }>(`${orgApi(org)}/found-contacts/judge`, { method: 'POST', body: { ids, about } });
/** Notes that the person who asks wrote to them. */
export const wroteTo = (org: string, id: string) => request<FoundContact>(`${orgApi(org)}/found-contacts/${enc(id)}/written`, { method: 'POST', body: {} });

export type Decision = 'add' | 'leave' | 'restore' | 'owner';
export type DecideInput = { ids: string[]; action: Decision; audience?: string; tags?: string[]; passOn?: boolean; note?: string; owner?: string };
export type DecideAnswer = { done: number; failed: number; results: Array<{ id: string; ok: true; result: string } | { id: string; ok: false; error: string }> };
export const decideFound = (org: string, body: DecideInput) => request<DecideAnswer>(`${orgApi(org)}/found-contacts/decide`, { method: 'POST', body });

/** A detail a contact lacks that another record of the same person tells. */
export type MissingDetail = { contact: string; name: string; field: 'email' | 'phone' | 'handle'; value: string; from: string };
export const missingPath = (org: string) => `${orgApi(org)}/missing-details`;
export const decideMissing = (org: string, items: MissingDetail[], action: 'take' | 'leave') =>
  request<{ done: number; failed: string[] }>(`${missingPath(org)}/decide`, { method: 'POST', body: { action, items: items.map(({ contact, field, value }) => ({ contact, field, value })) } });
