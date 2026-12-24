/** What the lead's Meetings tab and the Note Taker page share: how a meeting's status and notes read, and the link to the meeting in the AI portal. */
import { formatDateTime, StatusChip, usePortal, type Tone } from '@dashapp/platform-ui';
import OpenInNew from '@mui/icons-material/OpenInNew';
import Button from '@mui/material/Button';
import { USES, type MeetingItem } from './meetingsApi.ts';

const STATUS: Record<string, { label: string; tone: Tone }> = {
  waiting: { label: 'Waiting for the note taker', tone: 'warn' },
  accepted: { label: 'Accepted', tone: 'info' },
  scheduled: { label: 'Scheduled', tone: 'info' },
  joining: { label: 'Joining', tone: 'info' },
  live: { label: 'Live', tone: 'good' },
  recording: { label: 'Live', tone: 'good' },
  completed: { label: 'Done', tone: 'good' },
  failed: { label: 'Failed', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'bad' },
};

const words = (s: string) => (s ? s.charAt(0).toUpperCase() + s.slice(1).replace(/-/g, ' ') : 'Unknown');

export function MeetingStatus({ item }: Readonly<{ item: MeetingItem }>) {
  const s = STATUS[item.status];
  return <StatusChip label={s?.label ?? words(item.status)} tone={s?.tone ?? 'neutral'} />;
}

/** Where the notes of a meeting stand: nothing, waiting for a person to review them, or reviewed. */
export function notesLabel(item: MeetingItem): { label: string; tone: Tone } {
  if (item.kind === 'request' || item.bucket === 'upcoming' || item.bucket === 'live') return { label: 'No notes yet', tone: 'neutral' };
  if (item.bucket === 'failed') return { label: 'No notes', tone: 'neutral' };
  return item.reviewed ? { label: 'Notes reviewed', tone: 'good' } : { label: 'Notes to review', tone: 'warn' };
}

export const kindLabel = (use: string) => USES.find((u) => u.value === use)?.label ?? '';

/** The time a meeting is about, or what it waits for. */
export function whenText(item: MeetingItem): string {
  if (item.scheduledAt) return formatDateTime(item.scheduledAt);
  return item.kind === 'request' ? 'Joins as soon as it can' : 'No time';
}

/** A link to the meeting in the AI portal; nothing when the organization does not use that portal. */
export function OpenInAi({ item }: Readonly<{ item: MeetingItem }>) {
  const { org } = usePortal();
  if (!item.url || !org.portals.includes('ai')) return null;
  return <Button size="small" href={item.url} target="_blank" rel="noopener noreferrer" startIcon={<OpenInNew fontSize="small" />}>Open in the AI portal</Button>;
}
