/** The logs, dashboards, sending rules and ready-made templates (server/src/desk.rs) and the shapes they answer with. */
import { moduleListQuery, orgApi, recordApi, request, withQuery, type FileValue, type PortalRecord, type TableQuery } from '@dashapp/platform-ui';
import type { Variable } from './api.ts';
import type { WaButton } from './WhatsappBubble.tsx';

const enc = encodeURIComponent;

// ---- Logs ----

/** Is a message with this status handed to Integrations? One that carries a code is `sending` instead of `queued`. */
export const onItsWay = (status: unknown) => status === 'queued' || status === 'sending';

export type LogPage = { items: PortalRecord[]; total: number; page: number; pageSize: number; counts: Record<string, number> };
/** What a log page always asks for: filter fields, exact texts and the window it was logged in. */
export type LogScope = { filters: Record<string, string>; exact: Record<string, string>; from: string; to: string };

export function logPath(org: string, module: string, scope: LogScope, query: TableQuery): string {
  const params = new URLSearchParams(moduleListQuery(query));
  for (const [k, v] of Object.entries(scope.filters)) if (v) params.set(`f.${k}`, v);
  for (const [k, v] of Object.entries(scope.exact)) if (v) params.set(`eq.${k}`, v);
  if (scope.from) params.set('from', scope.from);
  if (scope.to) params.set('to', scope.to);
  return withQuery(`${orgApi(org)}/logs/${enc(module)}`, params.toString());
}

/** The newest messages of one Slack channel: its name or ID is a text, which only the logs can match exactly. */
export const slackMessagesPath = (org: string, channel: string) =>
  withQuery(`${orgApi(org)}/logs/slack-messages`, new URLSearchParams({ 'eq.channel': channel, sort: 'createdAt', dir: 'desc', pageSize: '100' }).toString());

export type DeleteAnswer = { deleted: number; kept: number; remaining: number };
export const deleteRows = (org: string, module: string, body: { ids?: string[]; before?: string; channel?: string }) =>
  request<DeleteAnswer>(`${orgApi(org)}/logs/${enc(module)}/delete`, { method: 'POST', body });

export type RetryAnswer = { queued: number; held: number; refused: number; items: Array<{ id: string; status: string; reason: string }> };
export const retryMessages = (org: string, ids: string[]) => request<RetryAnswer>(`${orgApi(org)}/messages/retry`, { method: 'POST', body: { ids } });

export type CancelAnswer = { cancelled: number; refused: number; items: Array<{ id: string; status: string; reason: string }> };
/** Stops messages that did not go out yet. */
export const cancelMessages = (org: string, ids: string[]) => request<CancelAnswer>(`${orgApi(org)}/messages/cancel`, { method: 'POST', body: { ids } });

export type Step = { state: string; label: string; at: string | null; detail: string };
export type Advice = { code: string; title: string; advice: string };
/**
 * `hidden`: what stands in place of the text of a message that carries a code or a private link. `tookMs`: how long it
 * took from the queue to the provider.
 */
export type Delivery = { timeline: Step[]; failure: Advice | null; retryBlock: string | null; hidden?: string | null; tookMs?: number | null; message: PortalRecord };
export const deliveryPath = (org: string, id: string) => `${orgApi(org)}/messages/${enc(id)}/delivery`;

// ---- Writing a message ----

export type Channel = 'email' | 'sms' | 'whatsapp';
export type TemplateOffer = { id: string; name: string; channel: string; language: string; category: string; header: string; variables: Array<{ key: string; sample: string; description: string }> };
export type ComposeOptions = { templates: TemplateOffer[]; fragments: Array<{ id: string; name: string; general: boolean }> };
/** What the server takes (compose.rs); what is left out is empty. */
export type ComposeBody = {
  channel: Channel;
  to: string;
  template?: string;
  approved?: string;
  vars?: Record<string, string>;
  category?: string;
  subject?: string;
  body?: string;
  fragment?: string;
  cc?: string;
  bcc?: string;
  replyTo?: string;
  /** The connection it goes out through; empty for the default one. */
  connection?: string;
  files?: FileValue[];
  mediaUrl?: string;
  sendAt?: string;
};
export type EmailLook = { subject: string; html: string };
export type ChatLook = { text: string; header: string; headerText: string; footer: string; buttons: WaButton[]; mediaUrl: string };
export type ComposeCheck = {
  ready: boolean;
  errors: Record<string, string>;
  warnings: string[];
  /** How many people were named, and how many of them have not opted out. */
  people: number;
  reach: number;
  duplicates: number;
  wrong: string[];
  optedOut: string[];
  category: string;
  cost: number | null;
  /** How many more fit in the daily limit; null without one. */
  room: number | null;
  sendAt: string | null;
  preview: EmailLook | ChatLook;
};
export const composePath = (org: string) => `${orgApi(org)}/compose`;
export const checkMessage = (org: string, body: ComposeBody) => request<ComposeCheck>(`${composePath(org)}/check`, { method: 'POST', body });
export const sendMessage = (org: string, body: ComposeBody) =>
  request<{ ids: string[]; counts: Record<string, number>; sendAt: string | null }>(`${composePath(org)}/send`, { method: 'POST', body });

/** A template as the WhatsApp provider has it. */
export type ProviderTemplate = {
  id: string;
  name: string;
  language: string;
  category: string;
  status: string;
  reason: string;
  header: string;
  headerText: string;
  body: string;
  footer: string;
  buttons: WaButton[];
  variables: string[];
  connection: string;
  provider: string;
  updatedAt: string;
};
export type Catalogue = { items: ProviderTemplate[]; counts: Record<string, number> };
export const cataloguePath = (org: string, status: string, search: string) => withQuery(`${orgApi(org)}/whatsapp/catalogue`, new URLSearchParams({ status, q: search }).toString());

// ---- Notices sent by email ----

export type NoticeRule = {
  kind: string;
  group: string;
  label: string;
  about: string;
  enabled: boolean;
  version: number;
  updatedBy: string | null;
  updatedAt: string | null;
  template: string;
  /** The organization's own template with that name, if it has one. */
  templateId: string | null;
  templateActive: boolean;
};
export type NoticePreview = { kind: string; label: string; template: string; own: boolean; subject: string; html: string; stopped: string | null };
export const noticesPath = (org: string) => `${orgApi(org)}/notices`;
export const noticePreviewPath = (org: string, kind: string) => `${noticesPath(org)}/${enc(kind)}/preview`;
export const saveNotice = (org: string, kind: string, body: { version: number; enabled: boolean }) =>
  request<{ items: NoticeRule[] }>(`${noticesPath(org)}/${enc(kind)}`, { method: 'PUT', body });

// ---- Dashboards ----

export type Health = { channel: string; name: string; kind: 'stuck' | 'failing'; count: number; since: string | null; reason: string; advice: string };
export type Counts = { total: number; sent: number; delivered: number; read: number; failed: number; skipped: number; waiting: number; cost: number };
export type Keyed = Counts & { key: string };
export type Traffic = {
  channel: string;
  from: string;
  to: string;
  days: number;
  totals: Counts;
  previous: Counts;
  daily: Array<Counts & { date: string }>;
  channels: Keyed[];
  categories: Keyed[];
  templates: Keyed[];
  failures: Array<Advice & { count: number }>;
  targets: Array<{ channel: string; goal: number; sent: number }>;
  others: Record<'slack' | 'otp' | 'calls', { total: number; failed: number }> | null;
  alerts: Health[];
};
export const trafficPath = (org: string, channel: string, from: string, to: string) =>
  `${orgApi(org)}/traffic?channel=${enc(channel)}&from=${enc(from)}&to=${enc(to)}`;

// ---- Sending rules ----

export type Rules = {
  paused?: boolean;
  pauseReason?: string;
  dailyCap?: number;
  personWeeklyCap?: number;
  monthlyTarget?: number;
  rateMarketing?: number;
  rateUtility?: number;
  rateAuthentication?: number;
  rateService?: number;
};
export type ChannelRules = { channel: string; name: string; version: number; updatedBy: string | null; updatedAt: string | null; rules: Rules; held: number; sentToday: number };
export const rulesPath = (org: string) => `${orgApi(org)}/sending-rules`;
export const saveRules = (org: string, channel: string, version: number, rules: Rules) =>
  request<{ items: ChannelRules[]; released: number }>(`${rulesPath(org)}/${enc(channel)}`, { method: 'PUT', body: { version, rules } });

// ---- One-time codes ----

export type CodeLimits = Record<'length' | 'minutes' | 'wait' | 'tries' | 'resends' | 'perHour', number> & { template: string; templateLanguage: string };
export type CodeRules = { rules: CodeLimits; version: number; updatedBy: string | null; updatedAt: string | null };
export const codeRulesPath = (org: string) => `${orgApi(org)}/otp/rules`;
export const saveCodeRules = (org: string, body: { version: number; rules: CodeLimits }) => request<CodeRules>(codeRulesPath(org), { method: 'PUT', body });
export const sendCode = (org: string, body: { channel: string; identifier: string; purpose: string }) =>
  request<{ record: PortalRecord }>(`${orgApi(org)}/otp/send`, { method: 'POST', body });

// ---- Ready-made templates, fragments, the AI writer, test messages ----

export type Starter = { name: string; channel: string; category: string; description: string; id: string | null; changed: boolean };
export type Library = { items: Starter[]; fragment: { key: string; id: string | null; changed: boolean } };
export const libraryPath = (org: string) => `${orgApi(org)}/library`;
export const installStarters = (org: string, names: string[]) => request<{ added: string[] }>(libraryPath(org), { method: 'POST', body: { names } });
export const resetToOriginal = (org: string, kind: 'templates' | 'fragments', id: string) =>
  request<PortalRecord>(`${libraryPath(org)}/${kind}/${enc(id)}/reset`, { method: 'POST', body: {} });
export const connectFragment = (org: string, id: string, templates: string[]) =>
  request<{ added: string[]; removed: string[]; failed: string[] }>(`${libraryPath(org)}/fragments/${enc(id)}/connect`, { method: 'POST', body: { templates } });
export const draftEmail = (org: string, body: { instruction: string; category: string; subject: string; body: string }) =>
  request<{ subject: string; body: string; variables: Variable[] }>(`${libraryPath(org)}/draft`, { method: 'POST', body });
export const sendTestMessage = (org: string, id: string, body: { to: string; vars: Record<string, string> }) =>
  request<{ record: PortalRecord }>(`${libraryPath(org)}/templates/${enc(id)}/test-message`, { method: 'POST', body });

/** Removes a template or fragment (the engine checks the version it was read at). */
export const removeRecord = (org: string, module: string, record: PortalRecord) =>
  request<void>(withQuery(recordApi(org, module, record.id), `version=${record.version}`), { method: 'DELETE' });
