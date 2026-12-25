/** Sample answers of the Note Taker API for the page tests. */
import type { Counts, Delivery, Line, Meeting, MeetingDetail, MeetingPage, Notes, NotetakerOptions, NotetakerSettings, Sharing, Speaker, Speakers, Step, TranscriptPage } from './notetakerApi.ts';
import { API } from './fixtures.ts';

export const NT = `${API}/notetaker`;

export const notes = (over: Partial<Notes> = {}): Notes => ({
  summary: 'The team agreed to ship on Friday.', decisions: ['Ship on Friday'],
  actionItems: [{ text: 'Send the plan', owner: 'Asha', due: 'Monday', done: false }, { text: 'Book the room', owner: '', due: '', done: true }],
  blockers: [], requirements: [], objections: [], commitments: [], followUps: ['Meet again next week'], completedWork: [], outputs: [], ...over,
});

export const meeting = (over: Partial<Meeting> = {}): Meeting => ({
  id: 'm1', version: 2, title: 'Weekly sync', status: 'completed', scheduledAt: '2026-12-20T09:00:00.000Z', language: 'mixed', use: 'general', owner: 'asha@acme.com',
  linked: null, hasLink: true, notesStatus: 'ready', transcriptFrom: 'bot', durationSeconds: 1800, startedAt: '2026-12-20T09:01:00.000Z', endedAt: '2026-12-20T09:31:00.000Z',
  failureCode: null, failureReason: null, canChange: true, sharedWithMe: false, createdAt: '2026-12-19T09:00:00.000Z', updatedAt: '2026-12-20T09:35:00.000Z', ...over,
});

export const sharing = (over: Partial<Sharing> = {}): Sharing => ({ enabled: true, canShare: true, max: 20, sharedWithMe: false, sharedWith: [], ...over });

export const detail = (over: Partial<MeetingDetail> = {}): MeetingDetail => ({
  ...meeting(), sharing: sharing(), meetUrl: 'https://meet.google.com/abc-defg-hij', guests: [], consent: { given: true, by: 'asha@acme.com', at: '2026-12-19T09:00:00.000Z' }, joinAttempts: 1, stopRequested: false,
  segmentsTotal: 6, segmentsDone: 6, transcriptLines: 120, transcriptPurgedAt: null, transcriptDays: 180, notesError: null, reviewedBy: null, reviewedAt: null,
  admittedAt: '2026-12-20T09:01:30.000Z', actions: ['regenerate', 'review', 'export', 'remove-transcript', 'delete'], notes: notes(), active: false, ...over,
});

export const counts = (over: Partial<Counts> = {}): Counts => ({ upcoming: 2, live: 1, completed: 14, failed: 3, ...over });
export const meetings = (items: Meeting[] = [meeting()], over: Partial<MeetingPage> = {}): MeetingPage => ({ items, total: items.length, page: 0, pageSize: 25, counts: counts(), ...over });

export const line = (over: Partial<Line> = {}): Line => ({ seg: 0, n: 0, startMs: 5000, endMs: 9000, speaker: 'Asha', text: 'We ship on Friday.', ...over });
export const words = (items: Line[] = [line(), line({ n: 1, startMs: 3_725_000, speaker: '', text: 'Fine with me.' })], over: Partial<TranscriptPage> = {}): TranscriptPage => ({
  items, total: items.length, page: 0, pageSize: 100, purgedAt: null, from: 'bot', ...over,
});
export const speaker = (over: Partial<Speaker> = {}): Speaker => ({ name: 'Asha', lines: 14, words: 220, seconds: 330, share: 65, ...over });
export const speakers = (over: Partial<Speakers> = {}): Speakers => ({
  items: [speaker(), speaker({ name: 'Ravi', lines: 8, words: 90, seconds: 175, share: 35 })],
  unnamed: speaker({ name: '', lines: 2, words: 12, seconds: 9, share: 0 }), lines: 24, renamed: 0, ...over,
});
export const steps = (): { items: Step[] } => ({
  items: [
    { at: '2026-12-20T09:35:00.000Z', action: 'notes-ready', by: 'notetaker@system', note: '' },
    { at: '2026-12-20T09:31:00.000Z', action: 'processing', by: 'notetaker@system', note: 'The meeting ended' },
  ],
});

export const delivery = (over: Partial<Delivery> = {}): Delivery => ({
  id: 'd1', rule: 'To the team', channel: 'email', to: 'team@acme.com', status: 'sent', due: '2026-12-20T09:36:00.000Z', sentAt: '2026-12-20T09:37:00.000Z',
  attempts: 1, error: null, link: null, canCancel: false, canRetry: false, ...over,
});

export const options = (over: Partial<NotetakerOptions> = {}): NotetakerOptions => ({
  uses: [{ value: 'general', label: 'General' }, { value: 'sales', label: 'Sales call' }],
  languages: [{ value: 'mixed', label: 'Hindi and English' }, { value: 'en', label: 'English' }], defaultLanguage: 'mixed', enabled: true, botName: 'Note Taker', workerConfigured: true, ...over,
});

export const settings = (over: Partial<NotetakerSettings> = {}): NotetakerSettings => ({
  enabled: true, botName: 'Note Taker', defaultLanguage: 'mixed', consentMessage: '', consentWords: 'This meeting is being recorded to write notes.', maxMinutes: 120, segmentSeconds: 300,
  aloneMinutes: 5, maxQueue: 20, audioRetentionHours: 0, transcriptRetentionDays: 180, viewerEmails: ['hr@acme.com'], allowSharing: true, calendarJoin: false, workerConfigured: true, ...over,
});
