/** What the states of an identity document and the lines of its log are called. */
import { StatusChip, type Tone } from '@dashapp/platform-ui';
import type { Paper } from './api.ts';

const STATUS: Record<string, [string, Tone]> = {
  asked: ['Asked for', 'warn'], sent: ['In review', 'info'], approved: ['Approved', 'good'], rejected: ['Rejected', 'bad'],
  again: ['Send it again', 'warn'], withdrawn: ['Taken back', 'neutral'], erased: ['Erased', 'neutral'],
};

export const statusWord = (of: Paper) => STATUS[of.status]![0];

export function PaperStatus({ of }: Readonly<{ of: Paper }>) {
  const [label, tone] = STATUS[of.status]!;
  return (
    <>
      <StatusChip label={label} tone={tone} />
      {of.late && <StatusChip label="Late" tone="bad" />}
      {of.expired && <StatusChip label="Ended" tone="bad" />}
    </>
  );
}

export const WHAT: Record<string, string> = {
  asked: 'Asked for it', sent: 'Sent it', limit: 'Sent too many in a day', withdrew: 'Took it back', approved: 'Approved it', rejected: 'Rejected it', again: 'Asked for it again',
  'saw-number': 'Opened the full number', 'saw-file': 'Opened a file', erased: 'Erased it', moved: 'Now signs in with another address',
};
