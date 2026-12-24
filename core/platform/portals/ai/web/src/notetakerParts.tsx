/** Small pieces the Note Taker pages share: status chips and how times and lengths read. */
import { StatusChip, useApi, usePortal, type Tone } from '@dashapp/platform-ui';
import { optionsPath, type NotetakerOptions } from './notetakerApi.ts';

const STATUS: Record<string, { label: string; tone: Tone }> = {
  scheduled: { label: 'Scheduled', tone: 'info' },
  queued: { label: 'Waiting to join', tone: 'warn' },
  joining: { label: 'Joining', tone: 'info' },
  'waiting-admission': { label: 'Waiting to be let in', tone: 'warn' },
  recording: { label: 'Recording', tone: 'good' },
  processing: { label: 'Writing notes', tone: 'info' },
  completed: { label: 'Completed', tone: 'good' },
  failed: { label: 'Failed', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
};

export function MeetingStatus({ status }: Readonly<{ status: string }>) {
  const s = STATUS[status] ?? { label: status, tone: 'neutral' as const };
  return <StatusChip label={s.label} tone={s.tone} />;
}

const NOTES: Record<string, { label: string; tone: Tone }> = {
  generating: { label: 'Notes being written', tone: 'info' },
  ready: { label: 'Notes ready', tone: 'good' },
  failed: { label: 'Notes failed', tone: 'bad' },
};

/** Nothing is said while there are no notes yet. */
export function NotesStatus({ status }: Readonly<{ status: string }>) {
  const s = NOTES[status];
  return s ? <StatusChip label={s.label} tone={s.tone} /> : null;
}

/** "25 min" or "1 h 5 min"; a dash while nothing was recorded. */
export function lengthOf(seconds: number): string {
  if (seconds <= 0) return '—';
  const min = Math.max(1, Math.round(seconds / 60));
  return min < 60 ? `${min} min` : `${Math.floor(min / 60)} h ${min % 60} min`;
}

const two = (n: number) => String(n).padStart(2, '0');

/** The time of a line from the start of the meeting: "0:05" or "1:02:05". */
export function clock(ms: number | null): string {
  if (ms === null) return '';
  const total = Math.floor(ms / 1000);
  const hours = Math.floor(total / 3600);
  const rest = `${hours ? two(Math.floor((total % 3600) / 60)) : Math.floor((total % 3600) / 60)}:${two(total % 60)}`;
  return hours ? `${hours}:${rest}` : rest;
}

/** What the organization offers when a meeting is booked, and whether the recording service is there. */
export function useNotetakerOptions() {
  const { org } = usePortal();
  return useApi<NotetakerOptions>(optionsPath(org.slug));
}
