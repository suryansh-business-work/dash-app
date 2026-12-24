/** What a note taker can be sent to, the languages it may hear and how far a meeting has come: the same words in every portal that sends one. */
import type { Tone } from './kit/display.tsx';

export const MEETING_KINDS = [
  { value: 'general', label: 'General' }, { value: 'standup', label: 'Standup' }, { value: 'interview', label: 'Interview' },
  { value: 'sales', label: 'Sales' }, { value: 'support', label: 'Support' },
];
export const MEETING_LANGUAGES = [
  { value: 'mixed', label: 'Mixed languages' }, { value: 'auto', label: 'Detect it' }, { value: 'hi', label: 'Hindi' }, { value: 'en', label: 'English' },
];
export const meetingKindLabel = (use: string) => MEETING_KINDS.find((k) => k.value === use)?.label ?? use;

/** How far a meeting has come, as the Note Taker tells it. */
export const MEETING_STATUSES: Record<string, { label: string; tone: Tone }> = {
  scheduled: { label: 'Scheduled', tone: 'info' }, queued: { label: 'Waiting to join', tone: 'info' }, joining: { label: 'Joining', tone: 'info' },
  'waiting-admission': { label: 'Waiting to be let in', tone: 'warn' }, recording: { label: 'Recording', tone: 'warn' },
  processing: { label: 'Writing notes', tone: 'info' }, completed: { label: 'Done', tone: 'good' }, failed: { label: 'Failed', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
};
