/** Pieces every AI page shares: the page about a period, loading and error states, number formats, tables, charts and what is open in the address. */
import {
  canManage, DayBars, errorMessage, formatDateTime, notifyError, notifySuccess, OpenRow, ScrollBox, SectionHeader, StatusChip, TAB_PARAM, TrendChart, useApi, useChoices, usePolling, usePortal, type Tone,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { useSearchParams } from 'react-router-dom';
import type { AllowanceState, Day, Group } from './api.ts';

// Loading, error and empty states are the shared kit's; re-exported so the pages keep importing them from here.
import { Empty, Loading, Problem } from '@dashapp/platform-ui';

export { Empty, Loading, Problem };

/** Shown to members on pages about the whole organization's usage. */
export function AdminsOnly({ what }: Readonly<{ what: string }>) {
  return (
    <Paper variant="outlined" sx={{ p: 3, textAlign: 'center' }}>
      <Typography variant="h2" component="h2" gutterBottom>Only owners and admins see {what}</Typography>
      <Typography variant="body2" color="text.secondary">Ask an owner or admin of this organization if you need it.</Typography>
    </Paper>
  );
}

/** Whether the signed-in person runs this organization (owner, admin or platform admin). */
export function useIsAdmin(): boolean {
  const { session, org } = usePortal();
  return canManage(session, org);
}

export const RANGES = [7, 30, 90] as const;

export function RangePicker({ value, onChange }: Readonly<{ value: number; onChange: (days: number) => void }>) {
  return (
    <ToggleButtonGroup size="small" exclusive value={value} aria-label="Range" onChange={(_, v: number | null) => v && onChange(v)}>
      {RANGES.map((d) => <ToggleButton key={d} value={d}>{`${d} days`}</ToggleButton>)}
    </ToggleButtonGroup>
  );
}

/** Loads `path` and shows `children` with the answer: a spinner before, a way to try again when it failed. Read again every `everySeconds` while on screen. */
export function Loaded<T>({ path, everySeconds, children }: Readonly<{ path: string; everySeconds?: number; children: (data: T, reload: () => void) => ReactNode }>) {
  const { data, error, reload } = useApi<T>(path);
  usePolling(reload, { intervalMs: (everySeconds ?? 60) * 1000, enabled: everySeconds !== undefined });
  return (
    <>
      {error && <Problem error={error} retry={reload} />}
      {data ? children(data, reload) : !error && <Loading />}
    </>
  );
}

type AdminPageProps = Readonly<{
  title: string;
  description: string;
  /** What members are told only admins see ("the AI dashboard"). */
  what: string;
  /** Buttons after the range. */
  actions?: ReactNode;
  /** One record is open and has a title of its own: only the range is shown above it. */
  opened?: boolean;
  children: (days: number) => ReactNode;
}>;

/** A page for owners and admins about the last 7, 30 or 90 days: its header with the range, and what it shows for it. */
export function RangePage({ title, description, what, actions, opened = false, children }: AdminPageProps) {
  const admin = useIsAdmin();
  const [days, setDays] = useState(30);
  return (
    <Stack spacing={2}>
      {opened && admin
        ? <Stack direction="row" sx={{ justifyContent: 'flex-end' }}><RangePicker value={days} onChange={setDays} /></Stack>
        : <SectionHeader title={title} description={description} actions={admin && <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}><RangePicker value={days} onChange={setDays} />{actions}</Stack>} />}
      {admin ? children(days) : <AdminsOnly what={what} />}
    </Stack>
  );
}

/** What is open on a page, kept in its address (`?prompt=…`), so a link and Back lead to it. */
export function useOpened(param: string): [string | null, (id: string | null) => void] {
  const [params, setParams] = useSearchParams();
  const open = (id: string | null) => {
    const next = new URLSearchParams(params);
    next.delete(TAB_PARAM);
    if (id) next.set(param, id);
    else next.delete(param);
    setParams(next);
  };
  return [params.get(param), open];
}

/** Does something and says how it went; `done` is the message when it worked. */
export function useAct(): (what: () => Promise<unknown>, done: string) => Promise<boolean> {
  return async (what, done) => {
    try {
      await what();
      notifySuccess(done);
      return true;
    } catch (err) {
      notifyError(errorMessage(err));
      return false;
    }
  };
}

/* ------------------------------------------------------------------ numbers */

/** For a text field that takes a number: the phone shows its digits. */
export const DECIMAL = { htmlInput: { inputMode: 'decimal' } } as const;

/** "$0.000360" for fractions of a cent, "$12.34" otherwise. */
export function usd(n: number | null | undefined): string {
  if (n === null || n === undefined) return '—';
  const digits = n !== 0 && Math.abs(n) < 0.01 ? 6 : 2;
  return `$${n.toLocaleString('en-US', { minimumFractionDigits: digits, maximumFractionDigits: digits })}`;
}

export const count = (n: number | null | undefined): string => (n === null || n === undefined ? '—' : Math.round(n).toLocaleString('en-US'));
export const pct = (n: number | null | undefined): string => (n === null || n === undefined ? '—' : `${n}%`);
export const ms = (n: number | null | undefined): string => (n === null || n === undefined || n === 0 ? '—' : n >= 1000 ? `${(n / 1000).toFixed(1)} s` : `${Math.round(n)} ms`);
export const when = (iso: string | null | undefined): string => (iso ? formatDateTime(iso) : '—');

/** "+12.5%" against the previous window, or "no earlier data". */
export function changeText(n: number | null, unit = '%'): string {
  if (n === null) return 'No earlier data';
  return `${n > 0 ? '+' : ''}${n}${unit} vs the previous period`;
}

/* ------------------------------------------------------------------- labels */

/** The names the organization gave to the areas of its AI features and to the categories of its prompts. */
export const useAreas = () => useChoices('features', 'area');
export const useCategories = () => useChoices('prompts', 'category');

export const CHANNELS: Record<string, string> = {
  web: 'Web', mobile: 'Mobile app', portal: 'Portals', 'own-ai-app': 'Own AI apps', system: 'Background work', other: 'Other',
};
export const PROVIDERS: Record<string, string> = { anthropic: 'Anthropic', openai: 'OpenAI', google: 'Google', mistral: 'Mistral', other: 'Other' };
/** Groups with the names people know instead of the stored keys. */
export const named = (rows: Group[], names: Record<string, string>): Group[] => rows.map((g) => ({ ...g, name: names[g.key] ?? g.key }));

const STATE: Record<AllowanceState, { label: string; tone: Tone }> = {
  ok: { label: 'OK', tone: 'good' },
  near: { label: 'Nearly used', tone: 'warn' },
  reached: { label: 'Used up', tone: 'bad' },
  blocked: { label: 'Switched off', tone: 'bad' },
  unlimited: { label: 'No limit', tone: 'neutral' },
};

export function StateChip({ state }: Readonly<{ state: AllowanceState }>) {
  const s = STATE[state];
  return <StatusChip label={s.label} tone={s.tone} />;
}

const RUN_TONE: Record<string, Tone> = { completed: 'good', failed: 'bad', 'waiting-reply': 'warn', 'waiting-delay': 'warn', 'waiting-booking': 'warn', 'handed-over': 'warn', running: 'info', cancelled: 'neutral' };
export const RUN_LABEL: Record<string, string> = {
  completed: 'Completed', failed: 'Failed', 'waiting-reply': 'Waiting for a reply', 'waiting-delay': 'Waiting', 'waiting-booking': 'Waiting for Bookings', running: 'Running', cancelled: 'Cancelled', 'handed-over': 'Handed to a person',
};
export function RunChip({ status }: Readonly<{ status: string }>) {
  return <StatusChip label={RUN_LABEL[status] ?? status} tone={RUN_TONE[status] ?? 'neutral'} />;
}

/* ------------------------------------------------------------------- charts */

const quiet = (days: Day[]) => days.every((d) => d.calls === 0 && d.skippedCalls === 0);

/** Cost per day as bars (calls in the tooltip), or calls per day when nothing had a price. */
export function DailyBars({ days, label = 'Cost per day' }: Readonly<{ days: Day[]; label?: string }>) {
  if (quiet(days)) return <Empty>No calls in this period.</Empty>;
  const priced = days.some((d) => d.costUsd > 0);
  return (
    <DayBars
      label={label} height={120}
      bars={days.map((d) => ({ key: d.date, text: `${d.date}: ${count(d.calls)} calls, ${usd(d.costUsd)}`, parts: [{ value: priced ? d.costUsd : d.calls, color: 'primary.main' }] }))}
    />
  );
}

/** Calls per day, split into those that worked, failed and were stopped. */
export function CallsTrend({ days }: Readonly<{ days: Day[] }>) {
  const series = [
    { key: 'ok', label: 'Worked', data: days.map((d) => d.successCalls) },
    { key: 'failed', label: 'Failed', data: days.map((d) => d.failedCalls) },
    { key: 'stopped', label: 'Stopped', data: days.map((d) => d.skippedCalls) },
  ];
  return <TrendChart title="Calls per day" labels={days.map((d) => d.date)} series={series} />;
}

/** How long a call took on average, per day. */
export function SpeedTrend({ days }: Readonly<{ days: Day[] }>) {
  return <TrendChart title="Average time per day, in milliseconds" labels={days.map((d) => d.date)} series={[{ key: 'time', label: 'Average time', data: days.map((d) => Math.round(d.avgDurationMs)) }]} />;
}

/* ------------------------------------------------------------------- tables */

export type Col<T> = { head: string; cell: (row: T) => ReactNode; /** Numbers are right-aligned. */ num?: boolean; maxWidth?: number };

/** A plain table: one line per row, or a sentence when there is none. With `onOpen` a row opens on click and on Enter. */
export function Rows<T>({ label, rows, cols, id, empty, onOpen }: Readonly<{ label: string; rows: readonly T[]; cols: ReadonlyArray<Col<T>>; id: (row: T) => string; empty: string; onOpen?: (row: T) => void }>) {
  if (rows.length === 0) return <Empty>{empty}</Empty>;
  return (
    <ScrollBox label={label}>
      <Table aria-label={label}>
        <TableHead>
          <TableRow>{cols.map((c, i) => <TableCell key={`${c.head}${i}`} align={c.num ? 'right' : undefined}>{c.head}</TableCell>)}</TableRow>
        </TableHead>
        <TableBody>
          {rows.map((r) => (
            <OpenRow key={id(r)} onOpen={onOpen && (() => onOpen(r))}>
              {cols.map((c, i) => <TableCell key={`${c.head}${i}`} align={c.num ? 'right' : undefined} sx={{ maxWidth: c.maxWidth }}>{c.cell(r)}</TableCell>)}
            </OpenRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/** The name in a table that opens its page. */
export function OpenName({ name, hint, onOpen }: Readonly<{ name: string; hint?: string; onOpen: () => void }>) {
  return (
    <>
      <Button color="inherit" onClick={onOpen} sx={{ textTransform: 'none', fontWeight: 600, px: 0, textAlign: 'left', justifyContent: 'flex-start' }}>{name}</Button>
      {hint && <Typography variant="caption" color="text.secondary" component="div">{hint}</Typography>}
    </>
  );
}

const GROUP_COLS: Col<Group>[] = [
  { head: 'Calls', num: true, cell: (r) => count(r.calls) },
  { head: 'Failed', num: true, cell: (r) => (r.failedCalls ? `${count(r.failedCalls)} (${pct(r.failureRate)})` : '0') },
  { head: 'Stopped', num: true, cell: (r) => count(r.skippedCalls) },
  { head: 'Tokens', num: true, cell: (r) => count(r.totalTokens) },
  { head: 'Cost', num: true, cell: (r) => usd(r.costUsd) },
  { head: 'Avg time', num: true, cell: (r) => ms(r.avgDurationMs) },
];

/** Calls grouped by one value: calls, failures, tokens, cost and speed. */
export function GroupTable({ rows, label, first, empty = 'No calls in this period.' }: Readonly<{ rows: Group[]; label: string; first: string; empty?: string }>) {
  const cols: Col<Group>[] = [{ head: first, cell: (r) => r.name || r.key || 'Not set' }, ...GROUP_COLS];
  return <Rows label={label} rows={rows} cols={cols} id={(r) => r.key || '—'} empty={empty} />;
}

/* ------------------------------------------------------------------- layout */

/** A row of figures (dashboards). */
export function Figures({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 170px), 1fr))', gap: 1.5 }}>{children}</Box>;
}

/** Two cards side by side on wide screens. */
export function Columns({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 1.5 }}>{children}</Box>;
}
