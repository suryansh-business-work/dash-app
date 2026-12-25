/** Pieces every Tech page shares: loading and error states, empty lines, status chips and the module a page embeds. */
import { DayBars, formatDateTime, ModuleSection, notifyError, notifySuccess, ScrollBox, Stat, StatusChip, useApi, useOrgStream, usePortal, type AnyForm, type RecordEvent, type Tone, MoreFields } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { Line, Mail } from './api.ts';
import Stack from '@mui/material/Stack';

export function Loading() {
  return (
    <Box sx={{ display: 'flex', justifyContent: 'center', py: 4 }}>
      <CircularProgress size={28} aria-label="Loading" />
    </Box>
  );
}

/** A load that failed, with a way to try again. */
export function Problem({ error, retry }: Readonly<{ error: Error; retry: () => void }>) {
  return (
    <Alert severity="error" action={<Button color="inherit" size="small" onClick={retry}>Try again</Button>}>
      {error.message}
    </Alert>
  );
}

const NONE: readonly string[] = [];

/**
 * What a path answers, once it did; until then the progress, or the problem with a way to try again. `live`: the
 * modules whose changes, by anyone, load it again.
 */
export function Loaded<T>({ path, live = NONE, children }: Readonly<{ path: string; live?: readonly string[]; children: (data: T, reload: () => void) => ReactNode }>) {
  const { data, error, reload } = useApi<T>(path);
  useOrgStream({ record: (e) => { if (live.includes((e as RecordEvent).module)) reload(); } }, { onResync: reload });
  if (data) return <>{children(data, reload)}</>;
  return error ? <Problem error={error} retry={reload} /> : <Loading />;
}

/** A plain table: its name, the heads of its columns, and one list of cells per row. */
export function Rows({ label, head, rows, empty }: Readonly<{ label: string; head: string[]; rows: Array<{ key: string; cells: ReactNode[] }>; empty: string }>) {
  if (rows.length === 0) return <Empty>{empty}</Empty>;
  return (
    <ScrollBox label={label}>
      <Table aria-label={label}>
        <TableHead><TableRow>{head.map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
        <TableBody>
          {rows.map((r) => <TableRow key={r.key}>{r.cells.map((c, i) => <TableCell key={head[i]}>{c}</TableCell>)}</TableRow>)}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/** Figures side by side: two in a row on a phone, four on a desk. */
export function Stats({ items }: Readonly<{ items: Array<[label: string, value: ReactNode, hint?: string]> }>) {
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
      {items.map(([label, value, hint]) => <Stat key={label} label={label} value={value} hint={hint} />)}
    </Box>
  );
}

/** A share of time as it is written: 99.95%, or a dash while nothing is known. */
export const percent = (v: number | null) => (v === null ? '—' : `${Number(v.toFixed(2))}%`);

/** One block a day, the colour saying how much of it was fine; a grey one was not checked. */
export function UptimeBars({ label, days }: Readonly<{ label: string; days: ReadonlyArray<number | null> }>) {
  const ago = (i: number) => (i === days.length - 1 ? 'Today' : `${days.length - 1 - i} days ago`);
  const color = (v: number | null) => (v === null ? 'action.disabled' : v >= 99.9 ? 'success.main' : v >= 95 ? 'warning.main' : 'error.main');
  return (
    <DayBars
      label={label} height={28}
      bars={days.map((v, i) => ({ key: String(i), text: `${ago(i)}: ${v === null ? 'not checked' : percent(v)}`, parts: [{ value: 1, color: color(v) }] }))}
    />
  );
}

/** Runs one thing a button does: `busy` meanwhile, then says it worked or why it did not. */
export function useAct() {
  const [busy, setBusy] = useState(false);
  const act = async (run: () => Promise<unknown>, done: string) => {
    setBusy(true);
    try {
      await run();
      notifySuccess(done);
    } catch (e) {
      notifyError(message(e));
    } finally {
      setBusy(false);
    }
  };
  return { busy, act };
}

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];
/** A size as people read it, up to terabytes. */
export function byteText(bytes: number) {
  const step = Math.min(UNITS.length - 1, Math.floor(Math.log2(Math.max(bytes, 1)) / 10));
  return `${Number((bytes / 1024 ** step).toFixed(1))} ${UNITS[step]}`;
}

export const copy = async (text: string) => {
  await navigator.clipboard.writeText(text);
};

/** `website`: a field people never see; only robots fill it in. */
export function RobotTrap({ form }: Readonly<{ form: AnyForm }>) {
  return <Box aria-hidden sx={{ position: 'absolute', left: -9999 }}><input {...form.register('website')} tabIndex={-1} autoComplete="off" /></Box>;
}

export function Empty({ children }: Readonly<{ children: ReactNode }>) {
  return <Typography variant="body2" color="text.secondary" sx={{ py: 2 }}>{children}</Typography>;
}

/** What happened to something, newest first. */
export function History({ lines, empty }: Readonly<{ lines: Line[]; empty: string }>) {
  if (lines.length === 0) return <Empty>{empty}</Empty>;
  return (
    <Box component="ul" aria-label="History" sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {lines.map((l) => (
        <Box component="li" key={l.id} sx={{ py: 0.75 }}>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{l.what}</Typography>
          <Typography variant="caption" color="text.secondary">{formatDateTime(l.at)} · {l.by}</Typography>
        </Box>
      ))}
    </Box>
  );
}

/** Emails about one thing: to whom, and whether they went out. */
export function Mails({ mails, empty }: Readonly<{ mails: Mail[]; empty: string }>) {
  return (
    <Rows
      label="Emails" head={['To', 'Subject', 'State', 'When']} empty={empty}
      rows={mails.map((m) => ({
        key: m.id,
        cells: [m.to, m.subject, <div key="s"><Status value={m.status} /><Typography variant="caption" color="text.secondary" component="div">{m.error}</Typography></div>, formatDateTime(m.at)],
      }))}
    />
  );
}

const TONES: Record<string, { label: string; tone: Tone }> = {
  expired: { label: 'Expired', tone: 'bad' },
  critical: { label: 'Renew now', tone: 'bad' },
  soon: { label: 'Renew soon', tone: 'warn' },
  healthy: { label: 'Healthy', tone: 'good' },
  unknown: { label: 'No date', tone: 'neutral' },
  matched: { label: 'In sync', tone: 'good' },
  'missing-staging': { label: 'No staging', tone: 'warn' },
  'missing-production': { label: 'No production', tone: 'warn' },
  'value-differs': { label: 'Differs', tone: 'bad' },
  pending: { label: 'Waiting', tone: 'warn' },
  approved: { label: 'Approved', tone: 'good' },
  rejected: { label: 'Rejected', tone: 'bad' },
  completed: { label: 'Deleted', tone: 'good' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
  blocked: { label: 'Blocked', tone: 'bad' },
  lifted: { label: 'Lifted', tone: 'neutral' },
  major: { label: 'Major', tone: 'bad' },
  minor: { label: 'Minor', tone: 'warn' },
  patch: { label: 'Patch', tone: 'info' },
  'up-to-date': { label: 'Up to date', tone: 'good' },
  internal: { label: 'Internal', tone: 'neutral' },
  open: { label: 'Open', tone: 'bad' },
  resolved: { label: 'Resolved', tone: 'good' },
  ignored: { label: 'Ignored', tone: 'neutral' },
  investigating: { label: 'Investigating', tone: 'bad' },
  identified: { label: 'Identified', tone: 'warn' },
  monitoring: { label: 'Monitoring', tone: 'info' },
  operational: { label: 'Works', tone: 'good' },
  degraded: { label: 'Some trouble', tone: 'warn' },
  partial: { label: 'Partly down', tone: 'bad' },
  down: { label: 'Down', tone: 'bad' },
  ok: { label: 'Fine', tone: 'good' },
  maintenance: { label: 'Planned work', tone: 'info' },
  scheduled: { label: 'Planned', tone: 'info' },
  'in-progress': { label: 'In progress', tone: 'warn' },
  released: { label: 'Released', tone: 'good' },
  'rolled-back': { label: 'Rolled back', tone: 'bad' },
  paused: { label: 'Paused', tone: 'neutral' },
  waiting: { label: 'Not checked yet', tone: 'neutral' },
  create: { label: 'New', tone: 'good' },
  update: { label: 'Changes', tone: 'warn' },
  nothing: { label: 'Same', tone: 'neutral' },
  passed: { label: 'Passed', tone: 'good' },
  failed: { label: 'Failed', tone: 'bad' },
  skipped: { label: 'Not run', tone: 'neutral' },
  dismissed: { label: 'Dismissed', tone: 'neutral' },
  low: { label: 'Low', tone: 'neutral' },
  medium: { label: 'Medium', tone: 'info' },
  high: { label: 'High', tone: 'warn' },
  urgent: { label: 'Critical', tone: 'bad' },
  over: { label: 'Time is up', tone: 'neutral' },
  matches: { label: 'As written', tone: 'good' },
  differs: { label: 'Different', tone: 'bad' },
  missing: { label: 'Not there', tone: 'bad' },
  queued: { label: 'On its way', tone: 'info' },
  sent: { label: 'Sent', tone: 'good' },
  retrying: { label: 'Trying again', tone: 'warn' },
  submitted: { label: 'At the store', tone: 'info' },
  'rolling-out': { label: 'Rolling out', tone: 'warn' },
  live: { label: 'Live', tone: 'good' },
  halted: { label: 'Halted', tone: 'bad' },
  built: { label: 'Built', tone: 'good' },
  pass: { label: 'Fine', tone: 'good' },
  warn: { label: 'Look first', tone: 'warn' },
  stop: { label: 'Stops it', tone: 'bad' },
  closed: { label: 'Closed', tone: 'bad' },
  'coming-soon': { label: 'Coming soon', tone: 'info' },
  none: { label: 'Newest', tone: 'good' },
  available: { label: 'Can update', tone: 'warn' },
  required: { label: 'Must update', tone: 'bad' },
  proxied: { label: 'Behind a proxy', tone: 'info' },
  unseen: { label: 'No answer', tone: 'warn' },
};

export function Status({ value }: Readonly<{ value: unknown }>) {
  const s = typeof value === 'string' ? TONES[value] : undefined;
  return <StatusChip label={s?.label ?? (typeof value === 'string' && value ? value : '—')} tone={s?.tone ?? 'neutral'} />;
}

/** The records of one of this portal's modules, as its module section shows them, under a page's own panels. */
export function EmbeddedModule({ module, title }: Readonly<{ module: string; title?: string }>) {
  const { definition } = usePortal();
  const m = definition.modules.find((x) => x.id === module);
  return m ? <ModuleSection module={m} title={title ?? m.name} /> : null;
}

/** An instant as a `datetime-local` input wants it, on the viewer's clock; '' when there is none. */
export function localInput(iso: string | null | undefined): string {
  if (!iso) return '';
  const at = new Date(iso);
  return new Date(at.getTime() - at.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

/** What such an input holds, as an instant; '' stays ''. */
export const instant = (local: string) => (local ? new Date(local).toISOString() : '');

export const message = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong. Try again.');

/** A closed group of fields a form can be saved without. */
export function More({ title, children, open }: Readonly<{ title: string; children: ReactNode; open?: boolean }>) {
  return <MoreFields title={title} defaultExpanded={open}><Stack spacing={2.5}>{children}</Stack></MoreFields>;
}
