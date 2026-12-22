/** Pieces every Marketing page shares: loading and error states, empty text, labels and status chips. */
import { ApiError, errorMessage, FormField, formatValue, listQuery, moduleApi, notifyError, notifySuccess, StatusChip, useApi, usePortal, withQuery, type FormOption, type Module, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { Page } from './api.ts';

export function Loading() {
  return (
    <Box sx={{ display: 'flex', justifyContent: 'center', py: 4 }}>
      <CircularProgress size={28} aria-label="Loading" />
    </Box>
  );
}

/** A load that failed, with a way to try again. */
export function Problem({ error, retry }: Readonly<{ error: Error; retry?: () => void }>) {
  return (
    <Alert severity="error" action={retry && <Button color="inherit" size="small" onClick={retry}>Try again</Button>}>
      {error.message}
    </Alert>
  );
}

export function Empty({ children }: Readonly<{ children: ReactNode }>) {
  return <Typography variant="body2" color="text.secondary" sx={{ py: 2 }}>{children}</Typography>;
}

/** A module of this portal's definition. */
export function useModule(id: string): Module {
  const { definition } = usePortal();
  const m = definition.modules.find((x) => x.id === id);
  if (!m) throw new Error(`The ${id} module is missing from the definition`);
  return m;
}

export const NETWORKS: Record<string, string> = {
  instagram: 'Instagram', facebook: 'Facebook', threads: 'Threads', youtube: 'YouTube', linkedin: 'LinkedIn', x: 'X',
};
export const networkName = (n: unknown): string => (typeof n === 'string' ? NETWORKS[n] ?? n : '—');

const STATUS: Record<string, { label: string; tone: Tone }> = {
  draft: { label: 'Draft', tone: 'neutral' },
  'pending-approval': { label: 'Waiting for approval', tone: 'warn' },
  pending: { label: 'Waiting', tone: 'warn' },
  scheduled: { label: 'Scheduled', tone: 'info' },
  queued: { label: 'Publishing', tone: 'info' },
  published: { label: 'Published', tone: 'good' },
  failed: { label: 'Failed', tone: 'bad' },
  removing: { label: 'Being deleted', tone: 'info' },
  removed: { label: 'Deleted at the network', tone: 'neutral' },
  approved: { label: 'Approved', tone: 'good' },
  'changes-requested': { label: 'Changes requested', tone: 'warn' },
  rejected: { label: 'Rejected', tone: 'bad' },
  active: { label: 'Active', tone: 'good' },
  paused: { label: 'Paused', tone: 'warn' },
  replied: { label: 'Replied', tone: 'good' },
  'opted-out': { label: 'Opted out', tone: 'neutral' },
  done: { label: 'Done', tone: 'good' },
  open: { label: 'Open', tone: 'warn' },
  spam: { label: 'Spam', tone: 'neutral' },
  completed: { label: 'Completed', tone: 'good' },
  partial: { label: 'Partly done', tone: 'warn' },
  running: { label: 'Running', tone: 'info' },
  waiting: { label: 'Waiting', tone: 'info' },
  asking: { label: 'Waits for approval', tone: 'warn' },
  sending: { label: 'Being sent', tone: 'info' },
  skipped: { label: 'Skipped', tone: 'neutral' },
  sent: { label: 'Sent', tone: 'good' },
  idea: { label: 'Idea', tone: 'neutral' },
  live: { label: 'Live', tone: 'good' },
  ended: { label: 'Ended', tone: 'neutral' },
  ready: { label: 'Ready', tone: 'good' },
  posted: { label: 'Posted', tone: 'info' },
  retired: { label: 'Retired', tone: 'neutral' },
  planned: { label: 'Draft', tone: 'neutral' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
  archived: { label: 'Archived', tone: 'neutral' },
  new: { label: 'New', tone: 'info' },
  added: { label: 'Added', tone: 'good' },
  left: { label: 'Left out', tone: 'neutral' },
};

export function Status({ value }: Readonly<{ value: unknown }>) {
  const s = typeof value === 'string' ? STATUS[value] : undefined;
  return <StatusChip label={s?.label ?? (typeof value === 'string' && value ? value : '—')} tone={s?.tone ?? 'neutral'} />;
}

/** What AI took, in dollars: more decimals for a few thousandths. */
export const usd = (v: number): string => '$' + v.toFixed(v < 0.01 ? 4 : 2);

/** "3 people", "1 person". */
export const plural = (n: number, one: string, many: string): string => `${formatValue(n, 'number')} ${n === 1 ? one : many}`;

/** Choices for a select, from names by value. */
export const choices = (all: Record<string, string> | ReadonlyArray<readonly [string, string]>): FormOption[] =>
  (Array.isArray(all) ? all as ReadonlyArray<readonly [string, string]> : Object.entries(all)).map(([value, label]) => ({ value, label }));

/** The hours of a day, for a pick list: "9:00". */
export const HOURS: FormOption[] = Array.from({ length: 24 }, (_, h) => ({ value: String(h), label: `${h}:00` }));

/** Today as YYYY-MM-DD on the viewer's clock. */
export function today(now = new Date()): string {
  const d = new Date(now.getTime() - now.getTimezoneOffset() * 60_000);
  return d.toISOString().slice(0, 10);
}

export function addDays(day: string, n: number): string {
  const d = new Date(`${day}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + n);
  return d.toISOString().slice(0, 10);
}

/** An instant as the `datetime-local` input wants it, on the viewer's clock; '' when there is none. */
export function localInput(iso: string): string {
  const at = new Date(iso).getTime();
  return Number.isNaN(at) ? '' : new Date(at - new Date(at).getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

/** What a `datetime-local` input holds, as an instant; '' stays ''. */
export const instant = (local: string): string => (local ? new Date(local).toISOString() : '');

/** A pick list of a module's records: a campaign, an audience, a sequence. */
export function RecordSelect({ module, value, onChange, label, none, error, helperText }: Readonly<{
  module: string;
  value: string;
  onChange: (id: string) => void;
  label: string;
  /** The choice that stands for nothing ("No campaign"); without it something has to be picked. */
  none?: string;
  error?: string;
  helperText?: string;
}>) {
  const { org } = usePortal();
  const { titleField } = useModule(module);
  const all = useApi<Page>(withQuery(moduleApi(org.slug, module), listQuery({ pageSize: 100 })));
  const items = all.data?.items ?? [];
  const problem = error ?? all.error?.message;
  return (
    <TextField select label={label} value={items.some((i) => i.id === value) ? value : ''} onChange={(e) => onChange(e.target.value)} error={Boolean(problem)} helperText={problem ?? helperText} fullWidth>
      {none && <MenuItem value="">{none}</MenuItem>}
      {items.map((i) => <MenuItem key={i.id} value={i.id}>{String(i.values[titleField])}</MenuItem>)}
    </TextField>
  );
}

/** `RecordSelect` as a field of the form around it. */
export function FormRecord({ name, hint, ...props }: Readonly<{ name: string; hint?: string; module: string; label: string; none?: string }>) {
  return <FormField<string> name={name}>{({ value, onChange, error }) => <RecordSelect {...props} value={value} onChange={onChange} error={error} helperText={hint} />}</FormField>;
}

/** Runs one piece of work at a time: says it worked, or why not, and answers whether it did. */
export function useRun(): [boolean, (work: () => Promise<unknown>, done?: string) => Promise<boolean>] {
  const [busy, setBusy] = useState(false);
  const run = async (work: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    try {
      await work();
      if (done) notifySuccess(done);
      return true;
    } catch (e) {
      // Work without a form has no field to show a problem under.
      const fields = e instanceof ApiError ? Object.values(e.fields) : [];
      notifyError(fields.length > 0 ? `${fields.join('. ')}.` : errorMessage(e));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return [busy, run];
}
