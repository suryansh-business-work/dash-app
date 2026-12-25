/** Campaigns: who a message goes to, what it says, how it went (`/o/:org/campaigns/...`). */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';
import { tzOffset } from '../api.ts';

const enc = encodeURIComponent;
const base = (org: string) => `${orgApi(org)}/campaigns`;
const one = (org: string, id: string) => `${base(org)}/${enc(id)}`;
const query = (q: string, page: number) => `&page=${page}${q ? `&q=${enc(q)}` : ''}`;

/** The channels the portal sends itself; the others are plans and results kept by hand. */
export const sends = (channel: unknown): boolean => channel === 'email' || channel === 'whatsapp';

export type Figures = { reached: number; opened: number; clicked: number; unsubscribed: number; failed: number; openRate: number; clickRate: number; converted: number; conversionRate: number; revenue: number };
export type CampaignCard = { id: string; name: string; channel: string; status: string; scheduledAt: string | null; error: string | null; recipients: number | null };
export type Dashboard = {
  from: string;
  to: string;
  totals: Figures;
  previous: Figures;
  campaigns: number;
  channels: Array<Figures & { channel: string }>;
  days: Array<Figures & { day: string }>;
  /** Opens and clicks by weekday (Monday first) and hour. */
  heat: number[][];
  best: Array<Figures & { id: string; name: string; channel: string }>;
  running: CampaignCard[];
  upcoming: CampaignCard[];
  attention: CampaignCard[];
  drafts: CampaignCard[];
};
export const dashboardPath = (org: string, from: string, to: string) => `${base(org)}/dashboard?from=${from}&to=${to}&tz=${tzOffset()}`;

export type Reason = { reason: string; count: number };
export type Detail = {
  campaign: PortalRecord;
  counts: Record<string, number>;
  leftOut: Reason[];
  failures: Reason[];
  links: Array<{ url: string; clicks: number; people: number }>;
  /** Link buttons of the WhatsApp template that open the same address for everybody; no clicks: nobody counts them. */
  buttons: Array<{ text: string; url: string; clicks: number | null }>;
  /** Where and on what it was opened or pressed: device, system, browser and country, the most common first. */
  facts: Record<string, Array<{ value: string; count: number }>>;
  days: Array<{ day: string; opens: number; clicks: number }>;
  /** The 24 hours of the day on the organization's clock. */
  hours: Array<{ opens: number; clicks: number }>;
  machineOpens: number;
  quietNow: boolean;
};
export const detailPath = (org: string, id: string) => `${one(org, id)}/detail`;

export type Hand = { exclude: string[]; include: string[]; leaveOut: string[]; /** The own kind of email it is, by key. */ kind?: string };
export type Reached = { id: string; name: string | null; email: string | null; phone: string | null; company: string | null; reason: string | null; added: boolean };
export type AudienceCheck = { reached: number; leftOut: number; reasons: Reason[]; items: Reached[]; total: number; page: number; pageSize: number; hand: Hand };
export const peoplePath = (org: string, id: string, show: string, q: string, page: number) => `${one(org, id)}/people?show=${show}${query(q, page)}`;
export const saveHand = (org: string, id: string, hand: Hand) => request<AudienceCheck>(`${one(org, id)}/people`, { method: 'PUT', body: hand });

export type Preview = {
  contact: string | null;
  name: string | null;
  to: string | null;
  subject: string;
  preheader: string;
  body: string;
  mediaUrl: string | null;
  problems: Record<string, string>;
  /** Errors stop the launch; warnings only say what may cost readers. */
  checks: Array<{ level: 'error' | 'warning'; field: string; text: string }>;
  fields: Array<{ key: string; label: string }>;
};
export const previewPath = (org: string, id: string, contact: string) => `${one(org, id)}/preview${contact ? `?contact=${enc(contact)}` : ''}`;

export type Person = {
  id: string;
  contact: string;
  name: string | null;
  email: string | null;
  phone: string | null;
  status: string;
  reason: string | null;
  sentAt: string | null;
  openedAt: string | null;
  clickedAt: string | null;
  unsubscribedAt: string | null;
  repliedAt: string | null;
  opens: number;
  clicks: number;
  conversions: number;
  revenue: number;
};
export type People = { items: Person[]; total: number; page: number; pageSize: number };
export const recipientsPath = (org: string, id: string, which: string, q: string, page: number) => `${one(org, id)}/recipients?which=${which}${query(q, page)}`;
export const csvPath = (org: string, id: string, which: string) => `${one(org, id)}/recipients.csv?which=${which}`;
export type Happening = { kind: string; detail: string | null; device: string | null; at: string };
export const eventsPath = (org: string, recipient: string) => `${orgApi(org)}/campaign-people/${enc(recipient)}/events`;
export type History = { items: Array<Person & { campaign: string; campaignName: string; channel: string; at: string }>; reached: number; opened: number; clicked: number };
export const historyPath = (org: string, contact: string) => `${orgApi(org)}/contacts/${enc(contact)}/campaigns`;

const post = <T>(path: string, body: unknown) => request<T>(path, { method: 'POST', body });
export type Action = 'launch' | 'pause' | 'resume' | 'cancel' | 'retry' | 'withdraw';
export const act = (org: string, id: string, action: Action) => post<{ campaign: PortalRecord }>(`${one(org, id)}/do/${action}`, {});
export const duplicate = (org: string, id: string) => post<{ campaign: PortalRecord }>(`${one(org, id)}/duplicate`, {});
export const submit = (org: string, id: string, reviewer: string, note: string) => post<unknown>(`${one(org, id)}/submit`, { reviewer, note });
export const sendTest = (org: string, id: string, to: string[], contact: string) => post<{ sent: string[] }>(`${one(org, id)}/test`, { to, contact });
export const keepAudience = (org: string, id: string, name: string, which: string) => post<{ people: number }>(`${one(org, id)}/audience`, { name, which });

export type Settings = {
  quietOn: boolean;
  quietFrom: number;
  quietTo: number;
  offset: number;
  emailPerMinute: number;
  whatsappPerMinute: number;
  cap: number;
  capDays: number;
  testAddresses: string[];
  utm: boolean;
  /** Days after a click in which an order, payment or lead counts, and which of them do. */
  attributionDays: number;
  conversionSources: string[];
  version: number;
};
export const settingsPath = (org: string) => `${base(org)}/settings`;
export const saveSettings = (org: string, body: Settings) => request<Settings>(settingsPath(org), { method: 'PUT', body });

/** What a campaign brought. */
export type Conversions = {
  items: Array<{ id: string; source: string; label: string; name: string; amount: number; at: string }>;
  total: number; revenue: number; days: number; sources: string[]; perPerson: number | null; perBudget: number | null;
};
export const conversionsPath = (org: string, id: string) => `${one(org, id)}/conversions`;

/** "a@x.com, b@x.com" or one a line, as a list. */
export const addresses = (s: string): string[] => s.split(/[\s,;]+/).filter(Boolean);

// ---- Follow-up steps and comparing ----
export type StepInput = { group: string; hours?: number; action: string; sequence?: string; name?: string; title?: string; body?: string; link: string };
export type FollowUp = Required<StepInput> & { id: string; status: string; result: string | null; doneAt: string | null };
export const followupsPath = (org: string, id: string) => `${one(org, id)}/followups`;
export const addFollowup = (org: string, id: string, step: StepInput) => post<{ items: FollowUp[] }>(followupsPath(org, id), step);
export const removeFollowup = (org: string, id: string, step: string) => post<{ items: FollowUp[] }>(`${followupsPath(org, id)}/${enc(step)}/remove`, {});

// ---- Going out again by itself ----
export type Plan = { every: number; unit: string; first: string; until: string; newOnly: boolean };
export type Series = { campaign: string; plan: Plan; next: string | null; ended: string; by: string; runs: Array<{ at: string; campaign: string; note: string; ok: boolean }> };
export type SeriesAnswer = { series: Series | null };
export const seriesPath = (org: string, id: string) => `${one(org, id)}/series`;

export type Compared = Figures & { id: string; name: string; channel: string; status: string; sentAt: string | null; delivered: number; deliveredRate: number; unsubscribeRate: number; failedRate: number };
export type Comparison = { items: Compared[]; best: Record<string, string> };
export const comparePath = (org: string, ids: string[]) => `${orgApi(org)}/campaign-compare?ids=${ids.map(enc).join(',')}`;
