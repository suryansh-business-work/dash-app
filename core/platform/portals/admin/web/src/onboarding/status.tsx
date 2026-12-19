/** What the kinds and states of a request are called. */
import { StatusChip, type Tone } from '@dashapp/platform-ui';
import type { Kind } from './api.ts';

export const KINDS: Record<Kind, string> = { application: 'Application', document: 'Document', service: 'Extra service', support: 'Question' };
export const STATUS: Record<string, [string, Tone]> = {
  open: ['New', 'info'], 'in-review': ['In review', 'info'], waiting: ['Waits for them', 'warn'], approved: ['Approved', 'good'],
  declined: ['Declined', 'bad'], closed: ['Answered', 'good'], withdrawn: ['Taken back', 'neutral'],
};
export function Status({ of }: Readonly<{ of: string }>) {
  const [label, tone] = STATUS[of]!;
  return <StatusChip label={label} tone={tone} />;
}
