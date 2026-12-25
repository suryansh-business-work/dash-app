/** The Communications portal's own API (`/api/o/:org/...`, server/src/routes.rs) and the shapes it answers with. */
import type { Design } from './design.ts';
import { moduleApi, orgApi, recordApi, request, type PortalRecord, type RecordPage } from '@dashapp/platform-ui';
import type { Health } from './deskApi.ts';

export type Bucket = { key: string; count: number };

export type EmailDashboard = {
  range_days: number;
  attempts: number;
  recipients: number;
  sent: number;
  skipped: number;
  failed: number;
  partially_refused: number;
  not_delivered_reasons: Bucket[];
  not_delivered_templates: Bucket[];
  repeat_failures: Array<{ address: string; failures: number; last_reason: string; last_failed_at: string | null }>;
  alerts: Health[];
};

export type TemplateUsage = {
  slug: string;
  sent: number;
  skipped: number;
  failed: number;
  total: number;
  last_sent_at: string | null;
  last_attempt_at: string | null;
};

export type Rendered = { html: string; subject: string; errors: string[]; warnings: string[]; variables: string[]; wrapped: boolean };
export type RenderInput = { design?: Design; mjml?: string; body: string; subject: string; fragment: string | null; footerNote: string; vars: Record<string, string> };

export type PreferenceChannel = 'email' | 'whatsapp' | 'sms';

export type CategoryRow = { category: string; opted_out_now: number; opt_outs: number; opt_ins: number };
export type PreferenceSummary = {
  range_days: number;
  people_opted_out: number;
  people_opted_out_all: number;
  opt_outs: number;
  opt_ins: number;
  by_category: CategoryRow[];
  by_source: Bucket[];
};
export type PersonPreferences = {
  email: string;
  channel: string;
  categories: Array<{ category: string; optional: boolean; subscribed: boolean; changedAt: string | null }>;
  history: PortalRecord[];
};
export type PreferenceInput = {
  email: string;
  /** The number a WhatsApp change is about ('' for email). */
  phone: string;
  name: string;
  category: string;
  channel: PreferenceChannel;
  subscribed: boolean;
  origin: string;
  reason: string;
  ref: string;
  note: string;
  /** Send the person an email that says what changed. */
  confirm: boolean;
};

export type OtpDay = {
  date: string;
  total: number;
  verified: number;
  token_verified: number;
  failed: number;
  expired: number;
  retries: number;
  sms: number;
  whatsapp: number;
  email: number;
  voice: number;
};
export type OtpAnalytics = { days: OtpDay[]; total: OtpDay; verify_rate: number | null };

export type ProviderStats = {
  provider: string;
  calls: number;
  answered: number;
  failed: number;
  ai_calls: number;
  talk_seconds: number;
  cost: number;
  currency: string;
  costed_calls: number;
  avg_cost_per_call: number | null;
};
export type Latency = {
  turns: number;
  avg_stt_ms: number | null;
  avg_llm_first_token_ms: number | null;
  avg_tts_first_audio_ms: number | null;
  avg_total_ms: number | null;
  p95_total_ms: number | null;
};
export type CallStats = { days: number; from: string; to: string; providers: ProviderStats[]; aiLatency: Latency };

export type SlackSummary = { total: number; sent: number; failed: number; waiting: number; by_origin: Bucket[] };

const enc = encodeURIComponent;

export const dashboardPath = (org: string, days: number) => `${orgApi(org)}/email/dashboard?days=${days}`;
/** What an email template said before, newest first. */
export type TemplateVersion = { version: number; at: string; by: string; subject: string; body: string; design: string; mjml: string; footerNote: string; fragment: string; variables: string };
export const versionsPath = (org: string, id: string) => `${orgApi(org)}/email/templates/${enc(id)}/versions`;
export const sendingDomainsPath = (org: string) => `${orgApi(org)}/email/domains`;
export const checkSendingDomain = (org: string, domain: string) => request<unknown>(`${sendingDomainsPath(org)}/check`, { method: 'POST', body: { domain } });
export const usagePath = (org: string) => `${orgApi(org)}/email/usage`;
export const preferenceSummaryPath = (org: string, days: number, channel: string) =>
  `${orgApi(org)}/preferences/summary?days=${days}&channel=${enc(channel)}`;
export const personPath = (org: string, email: string, channel: string) =>
  `${orgApi(org)}/preferences/person?email=${enc(email)}&channel=${enc(channel)}`;
export const otpPath = (org: string, start: string, end: string, today: string) =>
  `${orgApi(org)}/otp/analytics?start=${enc(start)}&end=${enc(end)}&today=${enc(today)}`;
export const callStatsPath = (org: string, days: number) => `${orgApi(org)}/calls/stats?days=${days}`;
/** Whether every recorded call is turned into text and a summary by itself. */
export const callWordsPath = (org: string) => `${orgApi(org)}/calls/words`;
export const saveCallWords = (org: string, automatic: boolean) => request<{ automatic: boolean }>(callWordsPath(org), { method: 'PUT', body: { automatic } });
/** The recording of one call as text, with a summary, the mood and the outcome. */
export const writeDownCall = (org: string, id: string) => request<PortalRecord>(`${orgApi(org)}/calls/${enc(id)}/words`, { method: 'POST', body: {} });
export const slackSummaryPath = (org: string) => `${orgApi(org)}/slack/summary`;

/** Every record of a module that matches `filters`, in the module's own order (at most 100: these lists are short). */
export const listPath = (org: string, module: string, filters: Record<string, string>, sort: string) => {
  const params = new URLSearchParams({ pageSize: '100' });
  for (const [k, v] of Object.entries(filters)) params.set(`f.${k}`, v);
  params.set('sort', sort);
  params.set('dir', 'asc');
  return `${moduleApi(org, module)}?${params.toString()}`;
};
export type { RecordPage };

export const render = (org: string, body: RenderInput) => request<Rendered & { body?: string }>(`${orgApi(org)}/email/render`, { method: 'POST', body });
export const sendTest = (org: string, id: string, body: { to: string; vars: Record<string, string> }) =>
  request<{ ok: boolean; message: string; record: PortalRecord; warnings: string[] }>(`${orgApi(org)}/email/templates/${enc(id)}/test`, { method: 'POST', body });
export const recordChange = (org: string, body: PreferenceInput) => request<PortalRecord>(`${orgApi(org)}/preferences`, { method: 'POST', body });

export const createRecord = (org: string, module: string, values: Record<string, unknown>) =>
  request<PortalRecord>(moduleApi(org, module), { method: 'POST', body: { values } });
/** Saves `changes` over the record's values (the engine checks the version it was read at). */
export const updateRecord = (org: string, module: string, record: PortalRecord, changes: Record<string, unknown>) =>
  request<PortalRecord>(recordApi(org, module, record.id), { method: 'PUT', body: { values: { ...record.values, ...changes }, version: record.version } });

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');

/** A template's variables (its JSON list), or none when absent or broken. */
export type Variable = { key: string; description?: string; sample?: string };
export function variablesOf(raw: unknown): Variable[] {
  if (typeof raw !== 'string' || !raw.trim()) return [];
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? v.filter((x): x is Variable => typeof x === 'object' && x !== null && typeof (x as Variable).key === 'string') : [];
  } catch {
    return [];
  }
}

/** A message's stored variables (a JSON object of names and values), or none. */
export function varsOf(raw: unknown): Record<string, string> {
  if (typeof raw !== 'string' || !raw.trim()) return {};
  try {
    const v: unknown = JSON.parse(raw);
    if (typeof v !== 'object' || v === null || Array.isArray(v)) return {};
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, typeof x === 'string' ? x : JSON.stringify(x)]));
  } catch {
    return {};
  }
}

/** Every `{{ name }}` a text uses, once each, in order (the server's rule, for the editor's variable list). */
export function detectVariables(text: string): string[] {
  const seen = new Set<string>();
  for (const m of text.matchAll(/\{\{\s*([A-Za-z0-9_]+)\s*\}\}/g)) seen.add(m[1]!);
  return [...seen];
}
