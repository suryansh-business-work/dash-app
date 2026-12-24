/** Pieces every Communications page shares: loading and error states, empty lines, ranges, counts and labels. */
import { formatValue, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import type { Bucket } from './api.ts';

// Loading, error and empty states are the shared kit's; re-exported so the pages keep importing them from here.
import { Empty, Loading, Problem } from '@dashapp/platform-ui';

export { Empty, Loading, Problem };

/** On to the provider's page. Only an https address: it comes from another service. */
export function go(url: string) {
  if (!/^https:\/\//i.test(url)) throw new Error('The address of the sign-in page is not safe.');
  window.location.assign(url);
}

/** A choice of windows in days ("1 day", "7 days", "30 days"). */
export function DaysPicker({ value, options, onChange, label = 'Range' }: Readonly<{ value: number; options: number[]; onChange: (days: number) => void; label?: string }>) {
  return (
    <ToggleButtonGroup size="small" exclusive value={value} onChange={(_, v: number | null) => v !== null && onChange(v)} aria-label={label}>
      {options.map((d) => (
        <ToggleButton key={d} value={d}>{d === 1 ? '1 day' : `${d} days`}</ToggleButton>
      ))}
    </ToggleButtonGroup>
  );
}

/** Named counts as bars, largest first (reasons, templates, sources). */
export function BucketBars({ items, label, name = (k) => k }: Readonly<{ items: Bucket[]; label: string; name?: (key: string) => string }>) {
  const most = Math.max(1, ...items.map((i) => i.count));
  return (
    <Stack spacing={0.75} role="list" aria-label={label}>
      {items.map((i) => (
        <Box key={i.key} role="listitem">
          <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 1 }}>
            <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{name(i.key)}</Typography>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{formatValue(i.count, 'number')}</Typography>
          </Stack>
          <Box sx={{ height: 6, borderRadius: 3, bgcolor: 'action.hover' }}>
            <Box sx={{ height: '100%', width: `${(i.count / most) * 100}%`, borderRadius: 3, bgcolor: 'primary.main', opacity: 0.7 }} />
          </Box>
        </Box>
      ))}
    </Stack>
  );
}

export const count = (n: number | null | undefined) => (n === null || n === undefined ? '—' : formatValue(n, 'number'));
export const ms = (v: number | null | undefined) => (v === null || v === undefined ? '—' : `${formatValue(Math.round(v), 'number')} ms`);

/** "2m 05s" for a call's talk time. */
export function duration(seconds: number): string {
  const s = Math.round(seconds);
  if (s < 60) return `${s}s`;
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rest = String(s % 60).padStart(2, '0');
  return h ? `${h}h ${String(m).padStart(2, '0')}m` : `${m}m ${rest}s`;
}

export const CATEGORY_LABELS: Record<string, string> = {
  transactional: 'Transactional',
  authentication: 'Sign-in and security',
  marketing: 'Marketing',
  service: 'Service updates',
  notification: 'Notifications',
  support: 'Support',
  billing: 'Billing',
  legal: 'Legal',
  internal: 'Internal',
  utility: 'Utility',
};
export const categoryLabel = (c: string) => CATEGORY_LABELS[c] ?? c;

const MESSAGE_TONE: Record<string, Tone> = {
  sent: 'good', delivered: 'good', read: 'good', verified: 'good', completed: 'good',
  queued: 'info', sending: 'info', scheduled: 'info', draft: 'neutral', initiated: 'info', ringing: 'info', 'in-progress': 'info',
  held: 'warn', skipped: 'warn', warn: 'warn', error: 'bad', info: 'neutral', expired: 'warn', busy: 'warn', 'no-answer': 'warn', cancelled: 'neutral',
  failed: 'bad',
};
/** The colour of a status, whichever log it is in. */
export const statusTone = (field: string, value: string): Tone | undefined => (field === 'status' || field === 'level' ? MESSAGE_TONE[value] : undefined);
