/** The team's meetings a note taker joined (`/api/o/:org/tech/meetings`): their shapes and the rules of the form that sends one. */
import { request, rules, y, type Tone } from '@dashapp/platform-ui';
import { techPath } from './api.ts';

/** What a meeting is about: an incident, a release, an issue, or (module `meetings`) nothing but itself. */
export type About = { module: string; id: string; label: string };
export type MeetingRow = {
  id: string; title: string; status: string; startsAt: string; use: string; by: string; about: About; hasNotes: boolean;
  /** Action items not done yet. */
  openItems: number;
  /** The whole meeting in the Note Taker. */
  url: string;
};
/** `sent` waits for the Note Taker's answer. */
export type MeetingRequest = {
  id: string; title: string; startsAt: string; use: string; state: 'sent' | 'booked' | 'refused'; error: string; by: string; at: string; label: string; url: string | null;
};
export type MeetingList = { items: MeetingRow[]; requests: MeetingRequest[]; openItems: number };
export type ActionItem = { index: number; text: string; owner: string; due: string; done: boolean; tickedBy: string; issue: string | null };
export type MeetingNotes = { summary: string; decisions: string[]; actionItems: ActionItem[]; followUps: string[]; blockers: string[]; reviewedBy: string };
export type MeetingPage = { meeting: MeetingRow; notes: MeetingNotes | null };

export const KINDS = [
  { value: 'general', label: 'General' }, { value: 'standup', label: 'Standup' }, { value: 'interview', label: 'Interview' },
  { value: 'sales', label: 'Sales' }, { value: 'support', label: 'Support' },
];
export const LANGUAGES = [
  { value: 'mixed', label: 'Mixed languages' }, { value: 'auto', label: 'Detect it' }, { value: 'hi', label: 'Hindi' }, { value: 'en', label: 'English' },
];
export const kindLabel = (use: string) => KINDS.find((k) => k.value === use)?.label ?? use;

/** How far a meeting has come, as the Note Taker tells it. */
export const STATUSES: Record<string, { label: string; tone: Tone }> = {
  scheduled: { label: 'Scheduled', tone: 'info' }, queued: { label: 'Waiting to join', tone: 'info' }, joining: { label: 'Joining', tone: 'info' },
  'waiting-admission': { label: 'Waiting to be let in', tone: 'warn' }, recording: { label: 'Recording', tone: 'warn' },
  processing: { label: 'Writing notes', tone: 'info' }, completed: { label: 'Done', tone: 'good' }, failed: { label: 'Failed', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
};

const base = (org: string) => `${techPath(org)}/meetings`;
/** The meetings; with `about`, only those about one record. */
export const meetingsPath = (org: string, about?: { module: string; id: string }) => (about ? `${base(org)}?about=${encodeURIComponent(`${about.module}:${about.id}`)}` : base(org));
export const meetingPath = (org: string, id: string) => `${base(org)}/${encodeURIComponent(id)}`;

export type SendInput = { title: string; meetUrl: string; scheduledAt?: string; language?: string; use: string; consent: boolean; about?: { module: string; id: string } };
export const sendNoteTaker = (org: string, body: SendInput) => request<{ request: MeetingRequest }>(base(org), { method: 'POST', body });
export const tickAction = (org: string, id: string, index: number, done: boolean) =>
  request<MeetingPage>(`${meetingPath(org, id)}/actions/${index}`, { method: 'POST', body: { done } });
export const makeIssue = (org: string, id: string, index: number) => request<MeetingPage & { issue: string }>(`${meetingPath(org, id)}/actions/${index}/issue`, { method: 'POST' });

/** `https://meet.google.com/abc-defg-hij`, with what follows a `?` allowed. */
const MEET = /^https:\/\/meet\.google\.com\/[a-z]{3}-[a-z]{4}-[a-z]{3}(?:[?#].*)?$/;
const TOLD = 'Tick this when everyone was told.';
export const sendSchema = y.object({
  title: rules.text(120).required('Give the meeting a name.'),
  meetUrl: y.string().trim().required('Paste the Google Meet link.').matches(MEET, 'Use a Google Meet link, like https://meet.google.com/abc-defg-hij.'),
  scheduledAt: y.string().ensure(),
  use: y.string().oneOf(KINDS.map((k) => k.value)).required('Choose the kind of meeting.'),
  language: y.string().ensure(),
  consent: y.boolean().oneOf([true], TOLD).required(TOLD),
});
