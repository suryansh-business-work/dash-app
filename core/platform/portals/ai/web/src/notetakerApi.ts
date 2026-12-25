/** The Note Taker's own API (`/api/o/:org/notetaker/...`) and the shapes it answers with. */
import { request } from '@dashapp/platform-ui';

export type ActionItem = { text: string; owner: string; due: string; done: boolean };

export type Notes = {
  summary: string;
  decisions: string[];
  actionItems: ActionItem[];
  blockers: string[];
  requirements: string[];
  objections: string[];
  commitments: string[];
  followUps: string[];
  completedWork: string[];
  outputs: string[];
};

/** The lists of the notes, in the order they are shown, with the words people read. */
export const NOTE_LISTS = [
  ['decisions', 'Decisions'], ['requirements', 'Requirements'], ['objections', 'Objections'], ['commitments', 'Commitments'],
  ['completedWork', 'Completed work'], ['outputs', 'Outputs'], ['blockers', 'Blockers'], ['followUps', 'Follow-ups'],
] as const satisfies ReadonlyArray<readonly [Exclude<keyof Notes, 'summary' | 'actionItems'>, string]>;

export type Linked = { portal: string; module: string; id: string; label: string };

export type Meeting = {
  id: string;
  version: number;
  title: string;
  status: string;
  scheduledAt: string | null;
  language: string;
  use: string;
  owner: string;
  linked: Linked | null;
  hasLink: boolean;
  notesStatus: string;
  transcriptFrom: string;
  durationSeconds: number;
  startedAt: string | null;
  endedAt: string | null;
  failureCode: string | null;
  failureReason: string | null;
  canChange: boolean;
  /** Somebody else's meeting that its owner shared with this person. */
  sharedWithMe: boolean;
  createdAt: string;
  updatedAt: string;
};

/** Who may read a meeting besides its owner and the admins. `sharedWith` is empty for people who cannot change the sharing. */
export type Sharing = { enabled: boolean; canShare: boolean; max: number; sharedWithMe: boolean; sharedWith: string[] };

export type MeetingDetail = Meeting & {
  sharing: Sharing;
  meetUrl: string | null;
  guests: string[];
  consent: { given: boolean; by: string | null; at: string | null };
  joinAttempts: number;
  stopRequested: boolean;
  segmentsTotal: number;
  segmentsDone: number;
  transcriptLines: number;
  transcriptPurgedAt: string | null;
  transcriptDays: number;
  notesError: string | null;
  reviewedBy: string | null;
  reviewedAt: string | null;
  admittedAt: string | null;
  actions: string[];
  notes: Notes | null;
  active: boolean;
};

export type Counts = { upcoming: number; live: number; completed: number; failed: number };
export type MeetingPage = { items: Meeting[]; total: number; page: number; pageSize: number; counts: Counts };

export type Line = { seg: number; n: number; startMs: number | null; endMs: number | null; speaker: string; text: string };
export type TranscriptPage = { items: Line[]; total: number; page: number; pageSize: number; purgedAt: string | null; from: string };
/** One name on the transcript, with what it said. `share` is in percent of the time named speakers spoke. */
export type Speaker = { name: string; lines: number; words: number; seconds: number; share: number };
export type Speakers = { items: Speaker[]; unnamed: Speaker; lines: number; renamed: number };
export type Step = { at: string; action: string; by: string; note: string };
/** Where the notes were sent by a standing rule, or will be. */
export type Delivery = {
  id: string;
  rule: string | null;
  channel: string;
  to: string;
  status: string;
  due: string | null;
  sentAt: string | null;
  attempts: number;
  error: string | null;
  link: string | null;
  canCancel: boolean;
  canRetry: boolean;
};
export type ExportedFile = { fileName: string; mime: string; content: string };

export type NotetakerSettings = {
  enabled: boolean;
  botName: string;
  defaultLanguage: string;
  consentMessage: string;
  consentWords: string;
  maxMinutes: number;
  segmentSeconds: number;
  aloneMinutes: number;
  maxQueue: number;
  audioRetentionHours: number;
  transcriptRetentionDays: number;
  viewerEmails: string[];
  allowSharing: boolean;
  /** Meetings of the calendars connected in Integrations are joined without anybody booking them. */
  calendarJoin: boolean;
  workerConfigured: boolean;
};

/** A connected calendar: whose meetings it holds, how many the next day has, and what is wrong with it. */
export type CalendarAccount = { id: string; name: string; owner: string | null; meetings: number; problem: string | null };
export type Calendars = { at: string | null; error: string | null; accounts: CalendarAccount[]; setup: string };

export type Choice = { value: string; label: string };
export type NotetakerOptions = { uses: Choice[]; languages: Choice[]; defaultLanguage: string; enabled: boolean; botName: string; workerConfigured: boolean };

export type Booking = {
  title: string;
  meetUrl?: string;
  scheduledAt?: string;
  language?: string;
  use?: string;
  consent?: boolean;
  linked?: Linked;
  guests?: string[];
  transcript?: { text: string; name?: string };
};

const api = (org: string) => `/api/o/${encodeURIComponent(org)}/notetaker`;
const meetingPart = (org: string, id: string, part = '') => `${api(org)}/meetings/${encodeURIComponent(id)}${part}`;

export const optionsPath = (org: string) => `${api(org)}/options`;
export const calendarsPath = (org: string) => `${api(org)}/calendars`;
export const settingsPath = (org: string) => `${api(org)}/settings`;
export const meetingPath = (org: string, id: string) => meetingPart(org, id);
export const activityPath = (org: string, id: string) => meetingPart(org, id, '/activity');
export const speakersPath = (org: string, id: string) => meetingPart(org, id, '/speakers');
export const deliveriesPath = (org: string, id: string) => meetingPart(org, id, '/deliveries');

const asked = (values: Record<string, string | number>) =>
  Object.entries(values).filter(([, v]) => v !== '').map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&');

export const readMeetings = (org: string, values: Record<string, string | number>, signal?: AbortSignal) =>
  request<MeetingPage>(`${api(org)}/meetings?${asked(values)}`, { signal });
/** A page (0-based) of the words of a meeting, only the lines with `q` when it is given. */
export const transcriptPath = (org: string, id: string, values: Record<string, string | number>) => `${meetingPart(org, id, '/transcript')}?${asked(values)}`;

export const bookMeeting = (org: string, body: Booking) => request<MeetingDetail>(`${api(org)}/meetings`, { method: 'POST', body });
/** join, stop, cancel, retry, regenerate or review. */
export const meetingAction = (org: string, id: string, action: string) => request<MeetingDetail>(meetingPart(org, id, `/${action}`), { method: 'POST', body: {} });
export const removeMeeting = (org: string, id: string) => request<{ ok: boolean }>(meetingPart(org, id), { method: 'DELETE' });
export const saveNotes = (org: string, id: string, notes: Notes) => request<MeetingDetail>(meetingPart(org, id, '/notes'), { method: 'PUT', body: notes });
export const addWords = (org: string, id: string, body: { text: string; name?: string }) => request<MeetingDetail>(meetingPart(org, id, '/transcript'), { method: 'POST', body });
export const removeWords = (org: string, id: string) => request<MeetingDetail>(meetingPart(org, id, '/transcript'), { method: 'DELETE' });
export const exportMeeting = (org: string, id: string, format: 'markdown' | 'text', transcript: boolean) =>
  request<ExportedFile>(`${meetingPart(org, id, '/export')}?format=${format}&transcript=${transcript ? 1 : 0}`);
export const saveSharing = (org: string, id: string, emails: string[]) => request<Sharing>(meetingPart(org, id, '/sharing'), { method: 'PUT', body: { emails } });
/** Gives a speaker another name on every line of the meeting. */
export const renameSpeaker = (org: string, id: string, from: string, to: string) => request<Speakers>(speakersPath(org, id), { method: 'PUT', body: { from, to } });
/** Sends a delivery again, or stops one that still waits. */
export const changeDelivery = (org: string, id: string, delivery: string, action: 'retry' | 'cancel') =>
  request<{ items: Delivery[] }>(deliveriesPath(org, id), { method: 'POST', body: { delivery, action } });
export const readCalendars = (org: string) => request<Calendars>(calendarsPath(org), { method: 'POST' });
export const saveNotetakerSettings = (org: string, body: Record<string, unknown>) => request<NotetakerSettings>(settingsPath(org), { method: 'PUT', body });
