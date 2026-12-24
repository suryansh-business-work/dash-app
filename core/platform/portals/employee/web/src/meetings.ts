/** The API of meetings a note taker joined (`/api/o/:org/me/meetings`), its shapes and the rules of the form that sends a note taker. */
import { MEETING_KINDS, request, rules, y } from '@dashapp/platform-ui';
import { mePath } from './api.ts';

export type Standup = { yesterday: string[]; today: string[]; blockers: string[] };
export type MeetingRow = {
  id: string; title: string; status: string; scheduledAt: string; use: string;
  /** I sent the note taker. */
  mine: boolean;
  /** Who or what it is about, and that it is about me. */
  about: string; aboutMe: boolean;
  hasNotes: boolean;
  /** Action items given to me that are not done. */
  openItems: number;
  /** The whole meeting in the Note Taker. */
  url: string;
  standup?: Standup | null;
};
/** `sent` waits for the Note Taker's answer. */
export type MeetingRequest = {
  id: string; title: string; scheduledAt: string; use: string; status: 'sent' | 'booked' | 'refused'; error: string;
  meetingId: string; about: string; createdAt: string; url: string | null;
};
export type Person = { email: string; name: string };
export type MeetingList = { items: MeetingRow[]; requests: MeetingRequest[]; openItems: number; people: Person[] };
export type ActionItem = {
  index: number; text: string; owner: string; due: string; done: boolean; mine: boolean; canTick: boolean; doneBy: string; doneAt: string;
};
export type MeetingNotes = {
  summary: string; decisions: string[]; items: ActionItem[]; followUps: string[]; blockers: string[]; reviewedBy: string; meetingAt: string;
};
export type MeetingPage = { meeting: MeetingRow; notes: MeetingNotes | null; standup: Standup | null };

/** The words of a note taker are the same in every portal that sends one. */
export { MEETING_KINDS as KINDS, MEETING_LANGUAGES as LANGUAGES, MEETING_STATUSES as STATUSES, meetingKindLabel as kindLabel } from '@dashapp/platform-ui';

export const meetingsPath = (org: string) => `${mePath(org)}/meetings`;
export const meetingPath = (org: string, id: string) => `${mePath(org)}/meetings/${encodeURIComponent(id)}`;
export const sendNoteTaker = (org: string, body: SendInput) => request<{ request: MeetingRequest }>(meetingsPath(org), { method: 'POST', body });
export const tickItem = (org: string, id: string, index: number, done: boolean) =>
  request<MeetingPage>(`${meetingPath(org, id)}/items/${index}`, { method: 'POST', body: { done } });

export type SendInput = { title: string; meetUrl: string; scheduledAt?: string; language?: string; use: string; consent: boolean; about?: string };

/** `https://meet.google.com/abc-defg-hij`, with what follows a `?` allowed. */
const MEET = /^https:\/\/meet\.google\.com\/[a-z]{3}-[a-z]{4}-[a-z]{3}(?:[?#].*)?$/;
export const sendSchema = y.object({
  title: rules.text(120).required('Give the meeting a name.'),
  meetUrl: y.string().trim().required('Paste the Google Meet link.').matches(MEET, 'Use a Google Meet link, like https://meet.google.com/abc-defg-hij.'),
  scheduledAt: y.string().ensure(),
  use: y.string().oneOf(MEETING_KINDS.map((k) => k.value)).required('Choose the kind of meeting.'),
  language: y.string().ensure(),
  about: y.string().ensure(),
  consent: y.boolean().oneOf([true], 'Tick this when everyone was told.').required('Tick this when everyone was told.'),
});
