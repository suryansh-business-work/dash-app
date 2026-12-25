/** The lead page's calls (`/api/o/:org/crm/leads/:id/view`, notes, comms, compose, calls) and their shapes. */
import { request, type EmailStatus, type FileValue, type PortalRecord } from '@dashapp/platform-ui';
import { crmPath, type CustomField, type GroupId, type Shown, type Stage } from '../../api.ts';
import type { Contact, Profile, QualitySummary } from '../api.ts';
import type { KnownPeople } from './meetingsApi.ts';

const enc = encodeURIComponent;

export type HistoryEntry = { from: string; to: string; at: string; by: string; lostReason?: string | null; why?: string };

export type LeadView = {
  lead: PortalRecord;
  contacts: Contact[];
  profile: Profile;
  customValues: Record<string, unknown>;
  fields: CustomField[];
  /** Where the form's built-in details show. */
  groups: Record<GroupId, Shown>;
  stages: Array<Stage & { allowed: boolean }>;
  assignee: { email: string; name: string };
  labels: { leadType: string; priority: string; leadSource: string; platform: string; lostReason: string };
  photoUrl: string | null;
  quality: QualitySummary | null;
  emailStatuses: Record<string, { status: EmailStatus }>;
  history: HistoryEntry[];
  variables: Record<string, string>;
  /** The people of the organization this lead is the same as (told by the other portals). */
  known?: KnownPeople;
  counts: { contacts: number; social: number; services: number; notes: number; communications: number; whatsapp?: number; media?: number; chats?: number; surveys?: number; formResponses?: number; websitePages?: number; meetings?: number };
};

export type CampaignEvent = { id: string; event: 'queued' | 'sent' | 'delivered' | 'opened' | 'clicked' | 'failed'; status: string; channel: string | null; recipient: string | null; subject: string | null; error: string | null; at: string;
  /** How often it was opened and clicked (Marketing campaigns only). */
  opens?: number; clicks?: number;
};
export type Campaign = {
  id: string; name: string; channel: string | null; status: string | null; deleted: boolean; counts: Record<string, number>; events: CampaignEvent[];
  /** One of the CRM's broadcasts, or a campaign of the Marketing portal. */
  source?: 'crm' | 'marketing';
  /** replied or opted-out, when the lead answered this campaign. */
  outcome?: string | null;
  /** The lead reached a won stage after this campaign. */
  converted?: boolean;
  lastAt?: string | null;
};
export type CampaignSummary = {
  campaigns: number; messages: number; sent: number; delivered: number; opened: number; failed: number; queued: number;
  /** Null when there are broadcasts only: they do not track clicks. */
  clicked?: number | null; replied?: number; unsubscribed?: number; conversions?: number; revenue?: number; lastAt?: string | null;
  byChannel?: { channel: string; count: number }[];
};
export type Campaigns = { items: Campaign[]; total?: number; page?: number; pageSize?: number; summary: CampaignSummary };

export type Visit = { id: string; number: string; what: string; kind: string; startsAt: string; status: string; guests: number; result: string; resultNote: string; decidedBy: string };

export type Note = {
  id: string;
  summary: string;
  bodyHtml: string;
  bodyText: string;
  mentions: string[];
  createdBy: string;
  createdAt: string;
  updatedBy: string | null;
  updatedAt: string | null;
  deleted: boolean;
  deletedBy: string | null;
  deletedAt: string | null;
  canChange: boolean;
  version: number;
};
export type ActivityEntry = { id: string; type: string; target: string; summary: string; createdBy: string; createdAt: string };
export type Notes = { logs: Note[]; history: ActivityEntry[]; activity: ActivityEntry[] };
export type NoteInput = { summary: string; bodyHtml: string; bodyText?: string };

export type Segment = { seq: number; speaker: 'AGENT' | 'LEAD' | string; text: string; at?: string | null };
export type CallSummary = {
  status: 'NONE' | 'PENDING' | 'READY' | 'FAILED' | string;
  text: string;
  keyPoints: string[];
  sentiment: string | null;
  outcome: string;
  followUps: string[];
  reminderId: string | null;
  error: string;
  generatedAt: string | null;
};
export type CallStep = { workflow: string; step: string; what: string; note: string; ok: boolean; result: string; at: string };

export type CommLog = {
  id: string;
  type: 'EMAIL' | 'CALL';
  /** INBOUND: the person wrote to us. */
  direction: string;
  lead: string;
  /** Who else got the email. */
  cc?: string;
  /** File names of an email; those of one they sent stay in the mailbox. */
  attachments?: string[];
  providerName: string;
  contactName: string;
  contactValue: string;
  subject: string;
  body: string;
  status: string;
  errorMessage: string;
  record: string | null;
  recordingUrl: string;
  transcript: string;
  transcriptStatus: 'NONE' | 'PENDING' | 'READY' | 'FAILED' | string;
  transcriptSegments: Segment[];
  summary: CallSummary;
  /** What the AI did on a call while it talked. */
  steps?: CallStep[];
  fromNumber: string | null;
  callProvider: string | null;
  costAmount: number | null;
  costCurrency: string | null;
  billedSeconds: number | null;
  /** BROWSER, DEVICE or AI; empty for a call that rings the agent's phone. */
  mode?: string;
  /** Who rings, or that both talk, as long as the carrier or the browser says so. */
  phase?: string | null;
  answeredAt?: string | null;
  /** Said once, by ending a call: why the carrier could not hang up. */
  warning?: string | null;
  /** How long the two talked, once the phone carrier says so. */
  talkSeconds?: number | null;
  hangupCause: string | null;
  muted: boolean;
  onHold: boolean;
  ended: boolean;
  live: boolean;
  createdBy: string;
  createdAt: string;
  updatedAt: string | null;
};
export type CommPage = { items: CommLog[]; total: number; counts: { EMAIL: number; CALL: number } };

export type ComposeTemplate = { id: string; name: string | null; subject: string; audience: string; placeholders: string[]; samples: Record<string, string>; attachments: number };
export type ComposeOptions = {
  templates: ComposeTemplate[];
  variables: Record<string, string>;
  providers: Array<{ id: string; name: string; isDefault: boolean }>;
  to: string[];
  subject: string;
};
/** An email connection of Integrations an email may go through; `reason` says why there is no list. */
export type EmailSenders = { senders: Array<{ id: string; name: string; account: string; isDefault: boolean }>; reason: string | null };
export type Rendered = { subject: string; html: string; errors: string[]; attachments: unknown[] };
export type EmailMode = 'template' | 'text' | 'rich';
export type SendEmail = { to: string; contactName?: string; mode: EmailMode; template?: string; values?: Record<string, string>; subject: string; body: string; provider?: string; cc?: string; files?: string[]; answers?: string; draft?: string };
/** The emails that belong together, oldest first, and whom an answer goes to. */
export type Conversation = { subject: string; to: string; contactName: string; cc: string; messages: CommLog[] };

export type CallProvider = { provider: string; label: string; configured: boolean; fromNumber: string | null; recordingEnabled: boolean; liveTranscription: boolean; supportsHold: boolean; realtimeAi: boolean };
export type CallSetup = { configured: boolean; provider: string; providers: CallProvider[]; fromNumber: string | null; agentNumber: string | null; recordingEnabled: boolean; liveTranscription: boolean; note: string };
export type StartCall = { lead: string; to: string; contactName?: string; agentPhone: string; script?: string; connection?: string; talkFrom?: 'PHONE' | 'BROWSER' };
/** A call connection of Integrations. */
export type CallConnection = { id: string; name: string; provider: string; from: string; recording: boolean; isDefault: boolean };

const lead = (org: string, id: string) => `${crmPath(org)}/leads/${enc(id)}`;

export const viewPath = (org: string, id: string) => `${lead(org, id)}/view`;
export const visitsPath = (org: string, id: string) => `${lead(org, id)}/visits`;
export const campaignsPath = (org: string, id: string, q: { channel?: string; page?: number; pageSize?: number } = {}) => {
  const p = new URLSearchParams();
  if (q.channel) p.set('channel', q.channel);
  if (q.page && q.page > 1) p.set('page', String(q.page));
  if (q.pageSize) p.set('pageSize', String(q.pageSize));
  const s = p.toString();
  return `${lead(org, id)}/campaigns${s ? `?${s}` : ''}`;
};
export const notesPath = (org: string, id: string) => `${lead(org, id)}/notes`;
export const sendersPath = (org: string) => `${crmPath(org)}/email-senders`;
export const composePath = (org: string, id: string) => `${lead(org, id)}/compose`;

export const addNote = (org: string, id: string, input: NoteInput) => request<Note>(notesPath(org, id), { method: 'POST', body: input });
export const changeNote = (org: string, id: string, note: string, input: NoteInput) =>
  request<Note>(`${notesPath(org, id)}/${enc(note)}`, { method: 'PUT', body: input });
export const deleteNote = (org: string, id: string, note: string) => request<Note>(`${notesPath(org, id)}/${enc(note)}`, { method: 'DELETE' });

/** `?lead=…&type=…&search=…` for the communication log. */
export function commsQuery(f: { lead: string; type: '' | 'EMAIL' | 'CALL'; search: string; limit?: number }): string {
  const p = new URLSearchParams();
  p.set('lead', f.lead);
  if (f.type) p.set('type', f.type);
  if (f.search.trim()) p.set('search', f.search.trim());
  p.set('limit', String(f.limit ?? 50));
  return `?${p.toString()}`;
}
export const commsPath = (org: string) => `${crmPath(org)}/comms`;
export const listComms = (org: string, query: string, signal?: AbortSignal) => request<CommPage>(`${commsPath(org)}${query}`, { signal });
export const requestTranscript = (org: string, log: string) => request<CommLog>(`${commsPath(org)}/${enc(log)}/transcript`, { method: 'POST', body: {} });
export const saveTranscript = (org: string, log: string, transcript: string) =>
  request<CommLog>(`${commsPath(org)}/${enc(log)}/transcript`, { method: 'PUT', body: { transcript } });
export const setRecording = (org: string, log: string, url: string) =>
  request<CommLog>(`${commsPath(org)}/${enc(log)}/recording`, { method: 'PUT', body: { url } });
export const summarize = (org: string, log: string, force: boolean) => request<CommLog>(`${commsPath(org)}/${enc(log)}/summary`, { method: 'POST', body: { force } });

export const renderEmail = (org: string, id: string, template: string, values: Record<string, string>, signal?: AbortSignal) =>
  request<Rendered>(`${composePath(org, id)}/preview`, { method: 'POST', body: { template, values }, signal });
export const sendEmail = (org: string, id: string, email: SendEmail) =>
  request<{ ok: boolean; message: string; log: CommLog }>(`${lead(org, id)}/email`, { method: 'POST', body: email });

/** A version of a first email the AI wrote in one tone. */
export type ColdEmail = {
  id: string; tone: string; offer: string; brief: string; subject: string; body: string; by: string; createdAt: string; updatedAt: string; sentAt: string | null;
};
export type ColdEmails = { items: ColdEmail[]; tones: string[] };
export const coldPath = (org: string, id: string) => `${lead(org, id)}/cold-emails`;
const cold = (org: string, id: string, draft: string) => `${coldPath(org, id)}/${enc(draft)}`;
export const writeCold = (org: string, id: string, ask: { offer: string; brief: string; tones: string[] }) => request<ColdEmails>(coldPath(org, id), { method: 'POST', body: ask });
export const saveCold = (org: string, id: string, draft: string, words: { subject: string; body: string }) => request<ColdEmail>(cold(org, id, draft), { method: 'PUT', body: words });
export const rewriteCold = (org: string, id: string, draft: string, wish: string) => request<ColdEmail>(`${cold(org, id, draft)}/rewrite`, { method: 'POST', body: { wish } });
export const removeCold = (org: string, id: string, draft: string) => request<void>(cold(org, id, draft), { method: 'DELETE' });

/** What an email is told of the files that go with it. */
export const idsOf = (files: readonly FileValue[]) => files.map((f) => f.id);
export const conversationPath = (org: string, log: string) => `${crmPath(org)}/comms/${enc(log)}/conversation`;

export const callsPath = (org: string) => `${crmPath(org)}/calls`;
export const callSetup = (org: string) => request<CallSetup>(`${callsPath(org)}/setup`);
export const startCall = (org: string, input: StartCall) => request<{ log: CommLog; call?: PortalRecord; dial?: string }>(callsPath(org), { method: 'POST', body: input });
export const callStatus = (org: string, log: string) => request<CommLog>(`${callsPath(org)}/${enc(log)}`);
export const controlCall = (org: string, log: string, action: 'END' | 'MUTE' | 'UNMUTE' | 'HOLD' | 'RESUME') =>
  request<CommLog>(`${callsPath(org)}/${enc(log)}/control`, { method: 'POST', body: { action } });
export const activeCall = (org: string) => request<{ call: CommLog | null }>(`${callsPath(org)}/active`);

// ---- Pure helpers ----

/** Digits of a number for a `wa.me` link (no plus, no spaces); '' when there are too few. */
export function waDigits(phone: string): string {
  const d = phone.replace(/\D/g, '');
  return d.length >= 7 ? d : '';
}

/** Plain text as the HTML that is sent: escaped, each line break a `<br/>`. */
export function textToHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;').replace(/\r?\n/g, '<br/>');
}

/** A placeholder's starting value: the lead's own, else the template's sample, else the name or email by its slug. */
export function seedValue(key: string, lead: Record<string, string>, samples: Record<string, string>): string {
  if (lead[key]) return lead[key]!;
  if (samples[key]) return samples[key]!;
  const k = key.toLowerCase();
  if (k.includes('email')) return lead.email ?? '';
  if (k.includes('name')) return lead.name ?? '';
  return '';
}

/** `m:ss` (or `h:mm:ss`) of a duration in seconds. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = String(s % 60).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${r}` : `${m}:${r}`;
}

export type Range = 'all' | 'today' | '7d' | '30d';
/** Whether an ISO time falls in the range, counted back from `now`. */
export function inRange(at: string, range: Range, now: Date = new Date()): boolean {
  if (range === 'all') return true;
  const t = new Date(at).getTime();
  if (range === 'today') {
    const start = new Date(now);
    start.setHours(0, 0, 0, 0);
    return t >= start.getTime();
  }
  const days = range === '7d' ? 7 : 30;
  return t >= now.getTime() - days * 86_400_000;
}

/** Notes grouped by local day (newest first), each with its day label key `yyyy-mm-dd`. */
export function byDay<T extends { createdAt: string }>(items: readonly T[]): Array<{ day: string; items: T[] }> {
  const out: Array<{ day: string; items: T[] }> = [];
  for (const it of items) {
    const d = new Date(it.createdAt);
    const day = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
    const last = out[out.length - 1];
    if (last && last.day === day) last.items.push(it);
    else out.push({ day, items: [it] });
  }
  return out;
}

export const CALL_STATUS_LABEL: Record<string, string> = {
  QUEUED: 'Connecting…', INITIATED: 'Connecting…', RINGING: 'Ringing…', IN_PROGRESS: 'In call', COMPLETED: 'Call over',
  NO_ANSWER: 'No answer', BUSY: 'Busy', FAILED: 'Failed',
};
export const CALL_PHASE_LABEL: Record<string, string> = { AGENT_RINGING: 'Your phone rings…', CUSTOMER_RINGING: 'Their phone rings…', TALKING: 'In call' };

// ---- WhatsApp chat with one lead ----

export type WaNumber = { number: string; tail: string; name: string; lastHeardAt: string | null; windowOpen: boolean; closesAt: string | null; optedOut: boolean };
export type WaMessage = {
  id: string; direction: 'IN' | 'OUT'; number: string; text: string; at: string;
  /** The team's messages: how far it got, and why not. */
  status?: string; error?: string | null; template?: string | null; by?: string;
  mediaUrl?: string | null; mediaType?: string | null; kind?: string;
};
export type WaTemplate = { name: string; language: string; status: string; category: string; body: string; variables: number };
export type WaThread = { numbers: WaNumber[]; messages: WaMessage[]; doNotContact: boolean; templates: WaTemplate[] };
export type WaSend = { to: string; mode: 'text' | 'template'; text: string; template: string; language: string; variables: string[]; mediaUrl: string; file: string };
export const whatsappPath = (org: string, lead: string) => `${crmPath(org)}/leads/${enc(lead)}/whatsapp`;
export const sendWhatsapp = (org: string, lead: string, body: WaSend) => request<{ ok: boolean; message: string }>(whatsappPath(org, lead), { method: 'POST', body });
