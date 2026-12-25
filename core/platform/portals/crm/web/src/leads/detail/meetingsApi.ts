/**
 * The note taker beside leads (`/api/o/:org/crm/leads/:id/meetings`, `/meetings`, `/meeting-requests`) and the people
 * the CRM knows (`/leads/:id/people`, `/people`): their shapes, calls and the rules their forms share with the server.
 */
import { request, y } from '@dashapp/platform-ui';
import { crmPath } from '../../api.ts';

const enc = encodeURIComponent;

export type Bucket = 'upcoming' | 'live' | 'completed' | 'failed';
export type MeetingNotes = {
  summary: string;
  decisions: string[];
  actionItems: Array<{ text: string; owner: string; due: string }>;
  followUps: string[];
  blockers: string[];
};
export type Kept = { note: boolean; noteId: string | null; noteBy: string | null; tasks: Array<{ key: string; reminder: string; by: string }>; everKept: boolean };

/** A meeting of the AI portal, or a request for a note taker that has no meeting yet (`kind: 'request'`). */
export type MeetingItem = {
  kind: 'meeting' | 'request';
  id: string;
  meeting: string;
  title: string;
  status: string;
  bucket: Bucket;
  scheduledAt: string;
  use: string;
  askedBy: string;
  lead: { id: string; name: string };
  notesStatus: string;
  reviewed: boolean;
  reviewedBy: string;
  error: string;
  hasNotes: boolean;
  kept: Kept | null;
  /** The meeting in the AI portal; empty for a request. */
  url: string;
  updatedAt: string;
  /** A request that waited too long for an answer. */
  stale?: boolean;
  notes?: MeetingNotes | null;
};
export type MeetingCounts = { total: number; upcoming: number; live: number; completed: number; failed: number; toReview: number };
export type LeadMeetings = { items: MeetingItem[]; counts: MeetingCounts };
export type MeetingPage = { items: MeetingItem[]; total: number; page: number; pageSize: number; counts: MeetingCounts };

export const USES = [
  { value: 'sales', label: 'Sales call' }, { value: 'general', label: 'General meeting' }, { value: 'standup', label: 'Stand-up' },
  { value: 'interview', label: 'Interview' }, { value: 'support', label: 'Support call' },
] as const;
export const LANGUAGES = [
  { value: 'auto', label: 'Detect the language' }, { value: 'en', label: 'English' }, { value: 'hi', label: 'Hindi' }, { value: 'mixed', label: 'Hindi and English mixed' },
] as const;

export const meetingsPath = (org: string, lead: string) => `${crmPath(org)}/leads/${enc(lead)}/meetings`;
export const keepPath = (org: string, lead: string, meeting: string) => `${meetingsPath(org, lead)}/${enc(meeting)}/keep`;
/** `/meetings?bucket=…` with only what is set. */
export function meetingListPath(org: string, q: { bucket: Bucket; q: string; notes: string; mine: boolean; page: number; pageSize: number }): string {
  const p = new URLSearchParams({ bucket: q.bucket, pageSize: String(q.pageSize) });
  if (q.q.trim()) p.set('q', q.q.trim());
  if (q.notes !== 'all') p.set('notes', q.notes);
  if (q.mine) p.set('mine', 'true');
  if (q.page > 1) p.set('page', String(q.page));
  return `${crmPath(org)}/meetings?${p.toString()}`;
}

export type NoteTakerInput = { title: string; meetUrl: string; scheduledAt: string; language: string; use: string; consent: boolean };
export const sendNoteTaker = (org: string, lead: string, input: NoteTakerInput) => request<MeetingItem>(meetingsPath(org, lead), { method: 'POST', body: input });
export const dismissRequest = (org: string, id: string) => request<{ ok: boolean }>(`${crmPath(org)}/meeting-requests/${enc(id)}`, { method: 'DELETE' });

export type KeepInput = { note: boolean; tasks: Array<{ text: string; dueAt: string }> };
export type Kept2 = { note: { id: string } | null; tasks: Array<{ text: string; reminder: string }>; already: string[]; meeting: MeetingItem };
export const keepNotes = (org: string, lead: string, meeting: string, input: KeepInput) => request<Kept2>(keepPath(org, lead, meeting), { method: 'POST', body: input });

/** The same meeting link the server accepts: a Google Meet address like `https://meet.google.com/abc-defg-hij`. */
const MEET = /^(https?:\/\/)?meet\.google\.com\/[a-z]{3}-[a-z]{4}-[a-z]{3}(\?.*)?$/i;

export const noteTakerSchema = y.object({
  title: y.string().trim().max(200, 'Keep the title under 200 characters').default(''),
  meetUrl: y.string().trim().required('Paste the Google Meet link').matches(MEET, 'Paste the Google Meet link, like https://meet.google.com/abc-defg-hij.'),
  scheduledAt: y.string().default('').test('time', 'Use a date and time, or leave it empty to join now', (v) => v === '' || !Number.isNaN(new Date(v).getTime())),
  language: y.string().default('auto'),
  use: y.string().default('sales'),
  consent: y.boolean().default(false).oneOf([true], 'Tick this once everyone in the meeting knows it is recorded'),
});

/** What the form holds for each action item the person may turn into a task. */
export const keepSchema = y.object({
  note: y.boolean().default(false)
    .test('something', 'Pick the note or at least one task', (note, { parent }) => note || (parent.tasks as Array<{ pick: boolean }>).some((t) => t.pick)),
  tasks: y.array().of(y.object({
    text: y.string().default(''),
    pick: y.boolean().default(false),
    dueAt: y.string().default('').test('due', 'Pick a due date', (v, { parent }) => !parent.pick || v !== ''),
  })).default([]),
});

/** The day an action item's due text names (`2026-12-31`), or '' when it names none. */
export function dueDay(text: string): string {
  const day = /^\d{4}-\d{2}-\d{2}/.exec(text.trim())?.[0] ?? '';
  return day && !Number.isNaN(new Date(day).getTime()) ? day : '';
}

// ---- People the CRM knows ----

export type SignedIn = { app: string; device: string };
export type KnownPerson = {
  key: string; kind: 'team' | 'member' | 'customer' | string; label: string; portal: string; module: string;
  name: string; email: string; phone: string; via: 'email' | 'phone' | 'hand' | string; byHand: boolean;
  /** When another portal last saw them ('' when none told), and the phones they are signed in to an app on. */
  lastSeen: string; devices: SignedIn[];
};
export type KnownPeople = { items: KnownPerson[]; rejected: KnownPerson[] };

export const peoplePath = (org: string, lead: string) => `${crmPath(org)}/leads/${enc(lead)}/people`;
export const findPeople = (org: string, q: string, signal?: AbortSignal) => request<{ items: KnownPerson[] }>(`${crmPath(org)}/people?${new URLSearchParams({ q, limit: '10' }).toString()}`, { signal });
export const setSamePerson = (org: string, lead: string, person: string, same: boolean) => request<KnownPeople>(peoplePath(org, lead), { method: 'PUT', body: { person, same } });
