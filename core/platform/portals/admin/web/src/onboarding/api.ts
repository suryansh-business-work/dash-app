/** What the pages for partners joining ask the server. */
import { orgApi, request, withQuery } from '@dashapp/platform-ui';

export type Kind = 'application' | 'document' | 'service' | 'support';
export type Brief = {
  id: string; version: number; kind: Kind; status: string; email: string; partner: string; owner: string; createdAt: string; since: string;
  decidedAt: string | null; late: boolean; number: string; title: string; name: string; company: string; about: string;
};
export type Queue = { items: Brief[]; total: number; pageSize: number; todo: Record<Kind, number> };
export type Check = { key: string; label: string; required: boolean; by: string | null };
export type Review = Brief & {
  thread: Array<{ from: string; by: string; text: string; at: string }>;
  answers: Array<{ label: string; value: string }>;
  files: Array<{ id: string; name: string }>;
  filesAt: string; phone: string; consentAt: string; consentText: string; note: string; reason: string; aboutLabel: string | null; mine: boolean;
  history: Array<{ at: string; by: string; did: string; text: string }>;
  checklist: Check[]; matches: Array<{ id: string; name: string; status: string }>; before: Brief[];
};
export type Act = { action: string; version: number; text?: string; key?: string; done?: boolean; partner?: string };
export type Figures = {
  days: number; came: number; stages: Record<string, number>; approvedPercent: number | null; hoursToDecide: number | null; late: number;
  kinds: Array<{ label: string; count: number }>; byDay: Array<{ day: string; count: number }>;
  meetings: { total: number; left: number; items: Array<{ at: string; what: string; name: string; status: string }> };
};
export type Question = { key: string; label: string; type: string; required: boolean; options: string[]; help: string };
export type Item = { key: string; label: string; required: boolean };
export type Settings = {
  open: boolean; area: boolean; word: string; words: string; title: string; intro: string; consent: string; questions: Question[]; filesHint: string;
  papers: Item[]; checklist: Item[]; reapplyDays: number; answerDays: number; meetings: string; version: number; kinds: Array<{ value: string; label: string }>; page: string;
};

const base = (org: string) => `${orgApi(org)}/admin`;
export const settingsPath = (org: string) => `${base(org)}/partner-settings`;
export const casePath = (org: string, id: string) => `${base(org)}/partner-cases/${encodeURIComponent(id)}`;
export const queuePath = (org: string, query: Record<string, string>) => withQuery(`${base(org)}/partner-cases`, new URLSearchParams(Object.entries(query).filter(([, v]) => v)).toString());
export const figuresPath = (org: string, days: string) => withQuery(`${base(org)}/partner-cases/figures`, new URLSearchParams({ days, tz: Intl.DateTimeFormat().resolvedOptions().timeZone }).toString());
export const act = (org: string, id: string, body: Act) => request<Review>(casePath(org, id), { method: 'POST', body });
export const saveSettings = (org: string, body: unknown) => request<Settings>(settingsPath(org), { method: 'PUT', body });
