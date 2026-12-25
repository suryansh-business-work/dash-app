/** Small pieces the campaign pages share. */
import type { Tone } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Person } from './api.ts';

const STATE: Record<string, { label: string; tone: Tone }> = {
  pending: { label: 'Waiting', tone: 'neutral' },
  queued: { label: 'On its way', tone: 'info' },
  sent: { label: 'Sent', tone: 'info' },
  delivered: { label: 'Delivered', tone: 'good' },
  failed: { label: 'Failed', tone: 'bad' },
  skipped: { label: 'Left out', tone: 'warn' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
};

/** The furthest a person got: unsubscribed, bought something, answered, clicked, opened, else what happened to the message. */
export function personState(p: Pick<Person, 'status' | 'openedAt' | 'clickedAt' | 'repliedAt' | 'unsubscribedAt' | 'conversions'>): { label: string; tone: Tone } {
  if (p.unsubscribedAt) return { label: 'Unsubscribed', tone: 'bad' };
  if (p.conversions > 0) return { label: 'Result', tone: 'good' };
  if (p.repliedAt) return { label: 'Replied', tone: 'good' };
  if (p.clickedAt) return { label: 'Clicked', tone: 'good' };
  if (p.openedAt) return { label: 'Opened', tone: 'good' };
  return STATE[p.status]!;
}

/** The server's rates are percentages already. */
export const percent = (n: number): string => `${n}%`;

export const channelName = (c: string): string => (c === 'email' ? 'Email' : 'WhatsApp');

export function Pager({ page, pageSize, total, onPage }: Readonly<{ page: number; pageSize: number; total: number; onPage: (page: number) => void }>) {
  if (total <= pageSize) return null;
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'flex-end' }}>
      <Typography variant="body2" color="text.secondary">{(page - 1) * pageSize + 1}–{Math.min(page * pageSize, total)} of {total.toLocaleString()}</Typography>
      <Button size="small" disabled={page === 1} onClick={() => onPage(page - 1)}>Previous</Button>
      <Button size="small" disabled={page * pageSize >= total} onClick={() => onPage(page + 1)}>Next</Button>
    </Stack>
  );
}
