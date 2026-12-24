/**
 * The dashboards over everything sent: one for all channels, one for WhatsApp. Counts with the period before beside
 * them, messages per day, delivery by channel and category, templates, why messages failed and what to do about it,
 * the month's targets, and warnings when a channel is stuck or keeps failing. Each person can arrange the widgets.
 */
import {
  Card, DashboardGrid, type DashboardWidget, dates, formatDateTime, formatMoney, FormDate, FormScope, ScrollBox, SectionHeader, Stat, TrendChart, useApi, usePortal, useSchemaForm,
  y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import AlertTitle from '@mui/material/AlertTitle';
import Box from '@mui/material/Box';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { categoryLabel, count, DaysPicker, Empty, Loading, Problem } from './common.tsx';
import { Connected } from './Connected.tsx';
import { trafficPath, type Counts, type Health, type Keyed, type Traffic } from './deskApi.ts';

export const CHANNELS: Record<string, string> = { email: 'Email', sms: 'SMS', whatsapp: 'WhatsApp' };
export const channelName = (c: string) => CHANNELS[c] ?? c;

/** Part of a whole as a percent; a dash when there is no whole. */
export const share = (part: number, whole: number) => (whole ? `${Math.round((part / whole) * 100)}%` : '—');

/** "Up 12% on the 7 days before", or what to say when there is nothing to compare. */
export function change(now: number, before: number, days: number): string {
  const span = days === 1 ? 'the day before' : `the ${days} days before`;
  if (before === 0) return now === 0 ? `None in ${span} either` : `None in ${span}`;
  const p = Math.round(((now - before) / before) * 100);
  return p === 0 ? `Same as ${span}` : `${p > 0 ? 'Up' : 'Down'} ${Math.abs(p)}% on ${span}`;
}

/** Warnings about channels where messages wait too long or keep failing. */
export function HealthAlerts({ items }: Readonly<{ items: Health[] }>) {
  return (
    <>
      {items.map((a) => (
        <Alert key={`${a.channel}/${a.kind}`} severity={a.kind === 'stuck' ? 'warning' : 'error'}>
          <AlertTitle>{a.kind === 'stuck' ? `${a.name}: ${count(a.count)} messages are waiting to go out` : `${a.name}: ${count(a.count)} messages failed lately`}</AlertTitle>
          {a.since && `Since ${formatDateTime(a.since)}. `}{a.reason && `${a.reason}. `}{a.advice}
        </Alert>
      ))}
    </>
  );
}

function Breakdown({ rows, label, name }: Readonly<{ rows: Keyed[]; label: string; name: (key: string) => string }>) {
  if (!rows.length) return <Empty>Nothing was sent in this period.</Empty>;
  return (
    <ScrollBox label={label}>
      <Table size="small" aria-label={label}>
        <TableHead>
          <TableRow>
            <TableCell>{label}</TableCell>
            {['Messages', 'Delivered', 'Read', 'Failed', 'Cost'].map((h) => <TableCell key={h} align="right">{h}</TableCell>)}
          </TableRow>
        </TableHead>
        <TableBody>
          {rows.map((r) => (
            <TableRow key={r.key}>
              <TableCell sx={{ overflowWrap: 'anywhere' }}>{name(r.key)}</TableCell>
              <TableCell align="right">{count(r.total)}</TableCell>
              <TableCell align="right">{share(r.delivered, r.sent)}</TableCell>
              <TableCell align="right">{share(r.read, r.sent)}</TableCell>
              <TableCell align="right">{count(r.failed)}</TableCell>
              <TableCell align="right">{r.cost ? formatMoney(r.cost) : '—'}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function Totals({ t }: Readonly<{ t: Traffic }>) {
  const now = t.totals;
  const tile = (label: string, key: keyof Counts) => <Stat label={label} value={count(now[key])} hint={change(now[key], t.previous[key], t.days)} />;
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1 }}>
      {tile('Messages', 'total')}
      {tile('Sent', 'sent')}
      <Stat label="Delivered" value={share(now.delivered, now.sent)} hint={`${count(now.delivered)} of the ${count(now.sent)} sent`} />
      <Stat label="Read" value={share(now.read, now.sent)} hint="Only where the channel tells us" />
      {tile('Failed', 'failed')}
      {tile('Skipped', 'skipped')}
      <Stat label="Waiting" value={count(now.waiting)} hint="Queued or on hold" />
      <Stat label="Cost" value={formatMoney(now.cost)} hint={now.sent ? `${formatMoney(now.cost / now.sent)} a message` : undefined} />
    </Box>
  );
}

function Targets({ items }: Readonly<{ items: Traffic['targets'] }>) {
  if (!items.length) return <Empty>No monthly target yet. Set one under Sending rules.</Empty>;
  return (
    <Stack spacing={1.25}>
      {items.map((t) => (
        <Box key={t.channel}>
          <Typography variant="body2">{channelName(t.channel)}: {count(t.sent)} of {count(t.goal)} this month ({share(t.sent, t.goal)})</Typography>
          <LinearProgress variant="determinate" value={Math.min(100, (t.sent / t.goal) * 100)} aria-label={`${channelName(t.channel)} target`} />
        </Box>
      ))}
    </Stack>
  );
}

function Failures({ items }: Readonly<{ items: Traffic['failures'] }>) {
  if (!items.length) return <Empty>No message failed.</Empty>;
  return (
    <Stack component="ul" spacing={1} aria-label="Why messages failed" sx={{ listStyle: 'none', m: 0, p: 0 }}>
      {items.map((f) => (
        <Box component="li" key={f.code}>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{f.title} ({count(f.count)})</Typography>
          <Typography variant="caption" color="text.secondary">{f.advice}</Typography>
        </Box>
      ))}
    </Stack>
  );
}

const OTHERS: Array<['slack' | 'otp' | 'calls', string]> = [['slack', 'Slack messages'], ['otp', 'Sign-in codes'], ['calls', 'Calls']];

function widgets(t: Traffic): DashboardWidget[] {
  const series = [
    { key: 'sent', label: 'Sent', data: t.daily.map((d) => d.sent) },
    { key: 'delivered', label: 'Delivered', data: t.daily.map((d) => d.delivered) },
    { key: 'read', label: 'Read', data: t.daily.map((d) => d.read) },
    { key: 'failed', label: 'Failed', data: t.daily.map((d) => d.failed) },
  ];
  const all: DashboardWidget[] = [
    { id: 'totals', title: 'In this period', w: 12, h: 4, render: () => <Totals t={t} /> },
    { id: 'daily', title: 'Messages per day', w: 8, h: 6, render: () => <TrendChart title="Messages per day" labels={t.daily.map((d) => d.date)} series={series} /> },
    { id: 'targets', title: 'Monthly targets', w: 4, h: 6, render: () => <Targets items={t.targets} /> },
  ];
  if (!t.channel) all.push({ id: 'channels', title: 'By channel', w: 12, h: 4, render: () => <Breakdown rows={t.channels} label="Channel" name={channelName} /> });
  all.push(
    { id: 'failures', title: 'Why messages failed', w: 6, h: 6, render: () => <Failures items={t.failures} /> },
    { id: 'categories', title: 'By category', w: 6, h: 6, render: () => <Breakdown rows={t.categories} label="Category" name={categoryLabel} /> },
    { id: 'templates', title: 'Templates used most', w: 12, h: 6, render: () => <Breakdown rows={t.templates} label="Template" name={(k) => k || 'Without a template'} /> },
  );
  const others = t.others;
  if (others) {
    all.push({
      id: 'others', title: 'Slack, sign-in codes and calls', w: 12, h: 3,
      render: () => (
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: 1 }}>
          {OTHERS.map(([k, l]) => <Stat key={k} label={l} value={count(others[k].total)} hint={`${count(others[k].failed)} failed`} />)}
        </Box>
      ),
    });
  }
  return all;
}

const MAX_DAYS = 366;
const windowSchema = (today: string) =>
  y.object({
    from: y.string().default('').when('to', ([to], s) => s
      .test('days', 'Choose the first and the last day', (from) => dates.isDay(from) && dates.isDay(to))
      .test('order', 'The first day must be on or before the last', (from) => from <= to)
      .test('future', 'The last day cannot be in the future', () => to <= today)
      .test('width', `Choose at most ${MAX_DAYS} days`, (from) => !dates.isDay(from) || !dates.isDay(to) || dates.calendarDays(from, to) <= MAX_DAYS)),
    to: y.string().default(''),
  });

function TrafficBoard({ title, description, channel, board }: Readonly<{ title: string; description: string; channel: string; board: string }>) {
  const { org } = usePortal();
  const today = dates.todayKey();
  const [range, setRange] = useState({ from: dates.addDays(today, -29), to: today });
  const form = useSchemaForm(windowSchema(today), { defaultValues: range });
  const { data, error, loading, reload } = useApi<Traffic>(trafficPath(org.slug, channel, range.from, range.to));
  const look = async () => { if (await form.trigger()) setRange({ ...form.getValues() }); };
  const draft = form.watch();
  const days = draft.to === today ? dates.calendarDays(draft.from, draft.to) : 0;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={description} actions={<DaysPicker value={days} options={[7, 30, 90]} onChange={(d) => { form.reset({ from: dates.addDays(today, 1 - d), to: today }); void look(); }} />} />
      <FormScope value={form}>
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'flex-start' }}>
          <FormDate name="from" label="From" size="small" fullWidth={false} onChange={() => void look()} />
          <FormDate name="to" label="To" size="small" fullWidth={false} onChange={() => void look()} />
        </Stack>
      </FormScope>
      {error && <Problem error={error} retry={reload} />}
      {loading && !data && <Loading />}
      {data && (
        <>
          <HealthAlerts items={data.alerts} />
          <DashboardGrid dashboardId={board} exportName={title} widgets={widgets(data)} />
        </>
      )}
    </Stack>
  );
}

export function Dashboard({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <TrafficBoard title={title} description="Everything the organization sent, on every channel: how much arrived, what failed and what it cost." channel="" board="communications-all" />
      <Connected />
    </Stack>
  );
}

export function WhatsappDashboard({ title }: Readonly<{ title: string }>) {
  return <TrafficBoard title={title} description="WhatsApp messages: delivered, read, failed and what they cost, against the period before." channel="whatsapp" board="communications-whatsapp" />;
}

/** The warnings as a card, for the email dashboard. */
export function AlertsCard({ items }: Readonly<{ items: Health[] }>) {
  if (!items.length) return null;
  return <Card title="Needs attention"><Stack spacing={1}><HealthAlerts items={items} /></Stack></Card>;
}
