/** What the IT register's pages ask the server for (`server/src/it.rs`, `it_desk.rs`). */
import { displayValue, orgApi, usePortal, type Field, type FormOption, type Module, type PortalRecord, refTitle, type Tone, useApi } from '@dashapp/platform-ui';

export const itPath = (org: string, path: string) => `${orgApi(org)}/tech/it/${path}`;

export type Holding = PortalRecord;
export type ItemPage = { record: PortalRecord; holdings: Holding[]; canManage: boolean };
export type RequestLine = { module: string; id: string; title: string; status: string; kind: string; by: string; at: string; version: number; urgent?: boolean };
export type Person = { email: string; name: string; jobTitle: string; department: string; status: string; joins: string; leaves: string };
type Held = { id: string; title: string; kind: string };
export type Ending = { kind: string; module: string; id: string; name: string; on: string; daysLeft: number; owner: string; note: string | null };
type Cost = { currency: string; cost: number };
export type Desk = {
  waiting: RequestLine[]; joiners: Array<Person & { missing: string[]; holds: Held[] }>; leavers: Array<Person & { holds: Held[] }>; ending: Ending[]; warnDays: number;
  costs: { months: Cost[]; vendors: Array<Cost & { vendor: string }> };
  figures: { days: number; devices: Record<string, number>; repairs: Array<{ severity: string; count: number; hours: number | null }>; accessHours: number | null };
  canManage: boolean;
};
export type PersonPage = {
  email: string; about: Person | null; holdings: Holding[]; requests: RequestLine[]; issues: Array<{ id: string; title: string; status: string }>; missing: string[]; canManage: boolean;
};

export const ITEMS = ['it-assets', 'it-licences', 'it-apps'] as const;
/** The words for one kind of thing somebody can have. */
export const WORDS: Record<string, { give: string; back: string; none: string; what: string }> = {
  'it-assets': { give: 'Give it to somebody', back: 'Take it back', none: 'Nobody has had this device yet.', what: 'Devices are given and taken back here, so you always see who had one before.' },
  'it-licences': { give: 'Give a seat', back: 'Take the seat back', none: 'Nobody has a seat yet.', what: 'What you pay for, how many seats are left, and when it renews.' },
  'it-apps': { give: 'Note who has access', back: 'Access is taken away', none: 'Nobody has access yet.', what: 'Tools outside DashApp. People ask for access under Access requests.' },
};

/** The steps out of a state, and the word on the button; `why`: a reason has to be given. `boss`: only owners and admins. */
type Step = { to: string; label: string; why?: boolean; boss?: boolean; asker?: boolean };
const DECIDE: Step[] = [{ to: 'approved', label: 'Approve', boss: true }, { to: 'rejected', label: 'Reject', boss: true, why: true }];
const BACK: Step = { to: 'withdrawn', label: 'Take the request back', asker: true };
const NEXT: Record<string, Record<string, Step[]>> = {
  'it-access': { approved: [{ to: 'done', label: 'It is done', boss: true }] },
  'it-purchases': { approved: [{ to: 'ordered', label: 'Ordered', boss: true }], ordered: [{ to: 'received', label: 'Received' }] },
  'it-changes': { approved: [{ to: 'done', label: 'It worked' }, { to: 'failed', label: 'It failed', why: true }, { to: 'rolled-back', label: 'Rolled back', why: true }] },
};
export const REQUESTS = Object.keys(NEXT);

export function stepsOf(module: string, status: string, boss: boolean, mine: boolean): Step[] {
  const all = [...(status === 'requested' ? DECIDE : NEXT[module]![status] ?? []), ...(status === 'requested' || status === 'approved' ? [BACK] : [])];
  return all.filter((s) => (s.boss ? boss : s.asker ? boss || mine : true));
}

export const STATES: Record<string, { label: string; tone: Tone }> = {
  requested: { label: 'Asked', tone: 'warn' }, approved: { label: 'Approved', tone: 'info' }, rejected: { label: 'Rejected', tone: 'bad' }, withdrawn: { label: 'Taken back', tone: 'neutral' },
  ordered: { label: 'Ordered', tone: 'info' }, received: { label: 'Received', tone: 'good' }, done: { label: 'Done', tone: 'good' }, failed: { label: 'Failed', tone: 'bad' },
  'rolled-back': { label: 'Rolled back', tone: 'bad' },
};

export const ENDS: Record<string, string> = {
  warranty: 'Warranty', licence: 'Licence', cloud: 'Cloud resource', domain: 'Domain', certificate: 'Certificate', access: 'Access', weakness: 'Weakness to fix',
};
export const daysText = (n: number) => (n === 0 ? 'Today' : n === 1 ? 'Tomorrow' : n < 0 ? `${-n} days over` : `In ${n} days`);
export const hoursText = (n: number | null) => (n === null ? '—' : n < 48 ? `${n} hours` : `${Math.round(n / 24)} days`);

/** One of the register's modules. */
export const useModule = (id: string): Module => usePortal().definition.modules.find((m) => m.id === id)!;
/** The values of a record a person reads, without the empty ones. */
export function facts(fields: readonly Field[], r: PortalRecord): Array<[string, string]> {
  const filled = fields.filter((f) => ![null, undefined, ''].includes(r.values[f.key] as null));
  return filled.map((f) => [f.label, f.type === 'ref' ? refTitle(r, f.key) : displayValue(f, r.values[f.key])]);
}

/** Everybody who can hold something, by email, with their names. */
export function usePeople(): FormOption[] {
  const { org } = usePortal();
  const { data } = useApi<{ items: Array<{ email: string; name: string }> }>(itPath(org.slug, 'people'));
  return (data?.items ?? []).map((p) => ({ value: p.email, label: p.name ? `${p.name} (${p.email})` : p.email }));
}
