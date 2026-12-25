/** Pieces every Finance page shares: loading and error states, status chips, a date range, the queue of records waiting for a decision and the full log of a module. */
import { canManage, Card, dates, errorMessage, fileUrl, ModuleSection, notifyError, notifySuccess, RevealNumber, ScrollBox, Stat, StatusChip, useApi, usePortal, type FileValue, type PortalRecord, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button, { type ButtonProps } from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { createContext, useContext, useEffect, type ReactNode } from 'react';
import { accountNumber, financeApi, listPath, str, type RecordPage } from './api.ts';

// Loading, error and empty states are the shared kit's; re-exported so the pages keep importing them from here.
import { Empty, Loading, Problem } from '@dashapp/platform-ui';

export { Empty, Loading, Problem };

const STATUS: Record<string, [string, Tone]> = {
  pending: ['Pending', 'warn'], submitted: ['Submitted', 'info'], approved: ['Approved', 'good'], rejected: ['Rejected', 'bad'],
  paid: ['Paid', 'good'], failed: ['Failed', 'bad'], success: ['Successful', 'good'], refunded: ['Refunded', 'neutral'],
  'partially-refunded': ['Part refunded', 'info'], 'partially-approved': ['Part approved', 'good'], processing: ['Processing', 'info'],
  queued: ['Queued', 'warn'], reversed: ['Reversed', 'bad'], open: ['Open', 'warn'], closed: ['Closed', 'neutral'],
  requested: ['Requested', 'warn'], 'awaiting-release': ['Awaiting release', 'warn'], released: ['Released', 'good'], returned: ['Sent back', 'bad'], withdrawn: ['Taken back by HR', 'neutral'],
  booked: ['Booked', 'info'], damaged: ['Damaged', 'bad'], cancelled: ['Cancelled', 'neutral'],
  partial: ['Partly paid back', 'info'], full: ['Paid back', 'good'], draft: ['Draft', 'neutral'], sent: ['Sent', 'info'],
  'partially-paid': ['Part paid', 'info'], overdue: ['Overdue', 'bad'], dropped: ['Dropped', 'neutral'],
  waiting: ['To pay', 'warn'], held: ['Held', 'neutral'], completed: ['Paid', 'good'], verified: ['Verified', 'good'],
  unsent: ['Not sent', 'warn'], unpaid: ['To pay', 'warn'], active: ['Active', 'good'], paused: ['Paused', 'warn'], ended: ['Ended', 'neutral'], 'in-wallet': ['In the wallet', 'good'], 'by-hand': ['Settled by hand', 'neutral'],
};

export function Status({ value }: Readonly<{ value: unknown }>) {
  const s = typeof value === 'string' ? STATUS[value] : undefined;
  return s ? <StatusChip label={s[0]} tone={s[1]} /> : <StatusChip label={typeof value === 'string' && value ? value : '—'} />;
}

/** Owners and admins of the organization make the money decisions; members see the queues read-only. */
export function useManager(): boolean {
  const { session, org } = usePortal();
  return canManage(session, org);
}

const Rights = createContext(true);
/** Says to everything inside whether this person may change things (`custom.tsx` asks the server). */
export const RightsProvider = Rights.Provider;
/** False for a member who may only read Finance (the Read-only people page). The server refuses their changes too. */
export const useMayWrite = () => useContext(Rights);

/** A button that changes something: someone who may only read does not get it. */
export function WriteButton(props: ButtonProps) {
  return useMayWrite() ? <Button size="small" color="inherit" {...props} /> : null;
}

/** Why a member sees the queues without their buttons; someone who may only read already knows. */
export function ReadOnlyNote() {
  if (!useMayWrite()) return null;
  return <Alert severity="info">Only an owner or admin of the organization can make these decisions.</Alert>;
}

/** The first day of this month to today. */
export function thisMonth(): { from: string; to: string } {
  const today = dates.todayKey();
  return { from: `${today.slice(0, 7)}-01`, to: today };
}

export function RangePicker({ from, to, onChange }: Readonly<{ from: string; to: string; onChange: (next: { from: string; to: string }) => void }>) {
  const day = (label: string, value: string, set: (v: string) => void) => (
    <TextField label={label} type="date" size="small" value={value} onChange={(e) => set(e.target.value)} slotProps={{ inputLabel: { shrink: true } }} sx={{ flex: '1 1 150px', maxWidth: 220 }} />
  );
  return (
    <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
      {day('From', from, (v) => onChange({ from: v, to }))}
      {day('To', to, (v) => onChange({ from, to: v }))}
    </Stack>
  );
}

type Answer<T> = { data: T | null; error: Error | null; reload: () => void };

/** What the server answered, or that it is still on its way, or why it did not come. Keeps the last answer while a new one loads. */
export function Loaded<T>({ from, children }: Readonly<{ from: Answer<T>; children: (data: T) => ReactNode }>) {
  if (from.data) return children(from.data);
  return from.error ? <Problem error={from.error} retry={from.reload} /> : <Loading />;
}

/** Loads the answer again whenever `tick` grows (after a change made elsewhere on the page). */
export function useTick(tick: number, reload: () => void) {
  useEffect(() => {
    if (tick) reload();
  }, [tick, reload]);
}

/** Does `work`, says `done`, then runs `after`; a refusal is said instead. */
export async function attempt(work: () => Promise<unknown>, done: string, after: () => void) {
  try {
    await work();
    notifySuccess(done);
    after();
  } catch (error) {
    notifyError(errorMessage(error));
  }
}

/** A record's files, each opening in a new tab. */
export function FileLinks({ files, empty = 'No file.' }: Readonly<{ files: readonly FileValue[]; empty?: string }>) {
  const { org } = usePortal();
  if (files.length === 0) return <Empty>{empty}</Empty>;
  return files.map((f) => <Link key={f.id} sx={{ display: 'block', py: 0.5 }} href={fileUrl(org.slug, f.id)} target="_blank" rel="noreferrer">{f.name}</Link>);
}

/** Headline figures beside each other: label, value and what it counts. */
export function Tiles({ items }: Readonly<{ items: Array<[label: string, value: ReactNode, hint?: string]> }>) {
  return (
    <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(min(150px, 100%), 1fr))' }}>
      {items.map(([label, value, hint]) => <Stat key={label} label={label} value={value} hint={hint} />)}
    </Box>
  );
}

/** A column of `Rows`: what it is called and what it shows of a row. */
export type Cell<T> = { label: string; value: (row: T) => ReactNode; align?: 'right' };
export type Column = Cell<PortalRecord>;

/** A small table of rows with an action each; says `empty` when there are none. */
export function Rows<T>({ label, rows, columns, keyOf, empty, action }: Readonly<{
  label: string; rows: readonly T[]; columns: ReadonlyArray<Cell<T>>; keyOf: (row: T) => string; empty: string; action?: (row: T) => ReactNode;
}>) {
  if (rows.length === 0) return <Empty>{empty}</Empty>;
  return (
    <ScrollBox label={label}>
      <Table size="small" aria-label={label}>
        <TableHead>
          <TableRow>
            {columns.map((c) => <TableCell key={c.label} align={c.align}>{c.label}</TableCell>)}
            {action && <TableCell />}
          </TableRow>
        </TableHead>
        <TableBody>
          {rows.map((r) => (
            <TableRow key={keyOf(r)}>
              {columns.map((c) => <TableCell key={c.label} align={c.align}>{c.value(r)}</TableCell>)}
              {action && <TableCell align="right">{action(r)}</TableCell>}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/**
 * Records of `module` in one status, for a decision: a table with an action per row. Raising `tick` reloads it
 * (after a decision moved a record out of the status).
 */
export function Queue({ title, module, status, columns, empty, action, tick = 0 }: Readonly<{
  title: string;
  module: string;
  status: string;
  columns: Column[];
  empty: string;
  action?: (r: PortalRecord) => ReactNode;
  tick?: number;
}>) {
  const { org } = usePortal();
  const list = useApi<RecordPage>(listPath(org.slug, module, { status }));
  useTick(tick, list.reload);
  return (
    <Card title={title}>
      <Loaded from={list}>{(d) => <Rows label={title} rows={d.items} columns={columns} keyOf={(r) => r.id} empty={empty} action={action} />}</Loaded>
    </Card>
  );
}

/** Modules whose new records go through `POST /finance/new/:module` (they start undecided; decisions use the review routes). */
export const INTAKE_MODULES: readonly string[] = ['payouts', 'withdrawals', 'failed-payments', 'rentals'];

/** Where a withdrawal or transfer pays to: the UPI ID, or the bank account with its number behind a Reveal button. */
export function PaysTo({ record: r, module }: Readonly<{ record: PortalRecord; module: 'withdrawals' | 'transfers' }>) {
  const { org } = usePortal();
  const v = r.values;
  if (str(v.method) === 'upi') return <Typography variant="body2">UPI {str(v.upiId)}</Typography>;
  return (
    <Typography variant="body2" component="div">
      {[str(v.accountHolder), str(v.ifsc)].filter(Boolean).join(', ')}, account <RevealNumber masked={str(v.accountNumber)} reveal={() => accountNumber(org.slug, module, r.id)} />
    </Typography>
  );
}

/** Every record of a module (the log): search, filters, detail, edit, as the engine's module page; without edit for someone who may only read. */
export function Log({ module, title, level }: Readonly<{ module: string; title: string; level?: 1 }>) {
  const { definition, org } = usePortal();
  const m = definition.modules.find((x) => x.id === module);
  const createUrl = INTAKE_MODULES.includes(module) ? `${financeApi(org.slug)}/new/${encodeURIComponent(module)}` : undefined;
  const writes = useMayWrite();
  if (!m) return null;
  return writes ? <ModuleSection module={m} title={title} level={level} createUrl={createUrl} /> : <ModuleSection module={{ ...m, writes: 'extension' }} title={title} level={level} />;
}

/** "+12.5%" / "−3%" for a change on the previous period. */
export const deltaText = (pct: number | undefined): string | undefined =>
  pct === undefined ? undefined : `${pct >= 0 ? '+' : '−'}${Math.abs(pct)}% on the previous period`;

/** A list of label and amount rows with a bar for each, largest first. */
export function Bars({ rows, format, label }: Readonly<{ rows: Array<{ key: string; total: number }>; format: (n: number) => string; label: string }>) {
  const max = Math.max(...rows.map((r) => r.total), 0);
  if (rows.length === 0) return <Empty>Nothing in this period.</Empty>;
  return (
    <Stack spacing={1} aria-label={label}>
      {rows.map((r) => (
        <Box key={r.key}>
          <Box sx={{ display: 'flex', justifyContent: 'space-between' }}>
            <Typography variant="body2">{r.key}</Typography>
            <Typography variant="body2">{format(r.total)}</Typography>
          </Box>
          <Box sx={{ height: 6, borderRadius: 3, bgcolor: 'action.hover' }}>
            <Box sx={{ height: 6, borderRadius: 3, bgcolor: 'primary.main', width: `${max > 0 ? (r.total / max) * 100 : 0}%` }} />
          </Box>
        </Box>
      ))}
    </Stack>
  );
}
