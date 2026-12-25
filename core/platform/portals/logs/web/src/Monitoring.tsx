/**
 * Monitoring: one page over every log of the period, against the period before and the organization's targets. It shows
 * errors and the ones seen most, messages per channel, payments, blocked requests, events by portal and what each alert
 * rule matched. The cards are each person's own: they can be moved, resized and saved as a picture.
 */
import { DashboardGrid, dates, DayBars, formatMoney, formatValue, ScrollBox, SectionHeader, sectionPath, Stat, StatusChip, useApi, usePortal, type DashboardWidget } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { monitoringPath, type Monitoring as Figures, type Named } from './api.ts';

const pct = (v: number | null) => (v === null ? '—' : formatValue(v, 'percent'));
const n = (v: number) => formatValue(v, 'number');

/** What a rule counts when it is not events of a pattern. */
const WATCHED: Record<string, string> = { logs: 'Logs of the apps', groups: 'One kind of error', 'new-errors': 'New kinds of errors', messages: 'Messages that fail' };
const PERIODS: Array<[id: string, label: string]> = [
  ['1', 'Last day'], ['7', 'Last 7 days'], ['30', 'Last 30 days'], ['90', 'Last 90 days'], ['month', 'This month'], ['last-month', 'Last month'],
  ['year', 'Last 12 months'], ['dates', 'Other dates'],
];
/** The longest period, in days. */
const LONGEST = 366;

/** The days a choice stands for, as the server takes them; null while the two dates are not a period. */
export function periodQuery(choice: string, from: string, to: string, today = dates.todayKey()): string | null {
  const span = (a: string, b: string) => `from=${a}&to=${b}`;
  const month = dates.monthOf(today);
  if (choice === 'month') return span(dates.firstDayOf(month), today);
  if (choice === 'last-month') return span(dates.firstDayOf(dates.shiftMonth(month, -1)), dates.lastDayOf(dates.shiftMonth(month, -1)));
  if (choice === 'year') return span(dates.addDays(today, -364), today);
  if (choice !== 'dates') return `days=${choice}`;
  return dates.isDay(from) && dates.isDay(to) && from <= to && to < dates.addDays(from, LONGEST) ? span(from, to) : null;
}

/** "Target 95%: reached" for a figure and what it should at least, or at most, be. */
export function targetText(value: number | null, target: number | null, kind: 'least' | 'most'): string | undefined {
  if (target === null || value === null) return undefined;
  const good = kind === 'least' ? value >= target : value <= target;
  return `Target ${kind === 'least' ? pct(target) : `${n(target)} a day`}: ${good ? 'reached' : 'missed'}`;
}
const hints = (...parts: Array<string | undefined>) => parts.filter(Boolean).join(' · ');

type Day = Figures['telemetry']['perDay'][number];
/** Days as they are, or added up by month when there are too many to tell apart. */
export function barsOf(days: Day[]): Day[] {
  if (days.length <= 92) return days;
  const months = new Map<string, Day>();
  for (const d of days) {
    const key = dates.monthOf(d.day);
    const m = months.get(key) ?? { day: dates.formatMonth(key), error: 0, warn: 0, info: 0, debug: 0 };
    months.set(key, { day: m.day, error: m.error + d.error, warn: m.warn + d.warn, info: m.info + d.info, debug: m.debug + d.debug });
  }
  return [...months.values()];
}

/** How the errors changed against the period before. */
export function changeText(current: number, previous: number): string {
  if (previous === 0) return current === 0 ? 'None this period or the one before' : 'None in the period before';
  const change = (current - previous) / previous;
  if (change === 0) return 'The same as the period before';
  return `${change > 0 ? 'Up' : 'Down'} ${formatValue(Math.abs(change), 'percent')} on the period before`;
}

/** One bar per day: errors in red, warnings in amber, the rest grey. */
function LevelBars({ label, bars }: Readonly<{ label: string; bars: Day[] }>) {
  if (bars.length === 0) return <Typography variant="body2" color="text.secondary">No logs in this period.</Typography>;
  return (
    <DayBars
      label={label}
      bars={bars.map((d) => ({
        key: d.day, text: `${d.day}: ${d.error} errors, ${d.warn} warnings, ${d.info + d.debug} other`,
        parts: [{ value: d.info + d.debug, color: 'action.disabled' }, { value: d.warn, color: 'warning.main' }, { value: d.error, color: 'error.main' }],
      }))}
    />
  );
}

export function SimpleTable({ label, head, rows, empty }: Readonly<{ label: string; head: string[]; rows: ReactNode[][]; empty: string }>) {
  if (rows.length === 0) return <Typography variant="body2" color="text.secondary">{empty}</Typography>;
  return (
    <ScrollBox label={label}>
      <Table size="small" aria-label={label}>
        <TableHead><TableRow>{head.map((h, i) => <TableCell key={h} align={i === 0 ? 'left' : 'right'}>{h}</TableCell>)}</TableRow></TableHead>
        <TableBody>
          {rows.map((row, r) => (
            <TableRow key={r}>{row.map((cell, i) => <TableCell key={i} align={i === 0 ? 'left' : 'right'}>{cell}</TableCell>)}</TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

const named = (list: Named[]) => list.map((x) => [x.name, n(x.count)]);

const CHANNELS: Record<string, string> = { email: 'Email', sms: 'SMS', otp: 'OTP', whatsapp: 'WhatsApp' };

/** The cards under the figures; each person can move and resize them, and save them as a picture. */
function widgetsOf(m: Figures, slug: string): DashboardWidget[] {
  const all = (section: string, label: string) => <Button href={sectionPath(slug, section)}>{label}</Button>;
  const bars = barsOf(m.telemetry.total > 0 ? m.telemetry.perDay : []);
  const label = bars.length === 0 || bars === m.telemetry.perDay ? 'Logs per day' : 'Logs per month';
  return [
    { id: 'days', title: label, w: 12, h: 3, render: () => <LevelBars label={label} bars={bars} /> },
    {
      id: 'errors', title: 'Errors seen most', w: 6, h: 5, actions: all('error-groups', 'All errors'),
      render: () => (
        <SimpleTable
          label="Errors seen most" head={['Error', 'Times', 'Last seen']} empty="No errors in this period."
          rows={m.telemetry.topErrors.map((e) => [
            <Stack key="e" spacing={0.25}><Link href={`${sectionPath(slug, 'explorer')}?log=${e.id}`} variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{e.errorName || e.summary}</Link><Typography variant="caption" color="text.secondary">{e.page}</Typography></Stack>,
            n(e.count), e.lastSeen.slice(0, 10),
          ])}
        />
      ),
    },
    {
      id: 'messages', title: 'Messages', w: 6, h: 5, actions: all('message-logs', 'All messages'),
      render: () => (
        <SimpleTable
          label="Messages per channel" head={['Channel', 'Sent', 'Delivered', 'Failed', 'Delivered of sent', 'Cost']} empty="No messages in this period."
          rows={m.messages.map((c) => [CHANNELS[c.channel] ?? c.channel, n(c.sent), n(c.delivered), n(c.failed), pct(c.rate), c.cost > 0 ? formatMoney(c.cost) : '—'])}
        />
      ),
    },
    {
      id: 'payments', title: 'Payments', w: 6, h: 3, actions: all('payment-logs', 'All payments'),
      render: () => (
        <Stack direction="row" spacing={3} sx={{ flexWrap: 'wrap' }}>
          <Stat label="Captured" value={formatMoney(m.payments.capturedAmount)} hint={`${n(m.payments.captured)} payments`} />
          <Stat label="Failed" value={n(m.payments.failed)} />
          <Stat label="Refunded" value={n(m.payments.refunded)} />
          <Stat label="Success rate" value={pct(m.payments.successRate)} />
        </Stack>
      ),
    },
    {
      id: 'blocked', title: 'Blocked requests', w: 6, h: 3, actions: all('blocked-requests', 'All of them'),
      render: () => (
        <Stack spacing={1}>
          <Typography variant="body2">{n(m.blocked.enforced)} refused, {n(m.blocked.monitored)} only watched</Typography>
          <SimpleTable label="Blocking rules" head={['Rule', 'Times']} rows={named(m.blocked.topRules)} empty="Nothing was blocked." />
        </Stack>
      ),
    },
    {
      id: 'events', title: 'Events by portal', w: 6, h: 5, actions: all('events', 'All events'),
      render: () => <SimpleTable label="Events by portal" head={['Portal', 'Events']} rows={named(m.events.bySource)} empty="No events in this period." />,
    },
    {
      id: 'happened', title: 'What happened', w: 6, h: 4, actions: all('events', 'All events'),
      render: () => <SimpleTable label="What happened" head={['What', 'This period', 'Before']} rows={m.happened.map((h) => [h.name, n(h.count), n(h.before)])} empty="Nothing is counted yet." />,
    },
    {
      id: 'alerts', title: 'Alert rules', w: 6, h: 5, actions: all('alert-rules', 'All rules'),
      render: () => (
        <SimpleTable
          label="Alert rules" head={['Rule', 'Severity', 'Matched', 'Told']} empty="No alert rules are on."
          rows={m.alerts.map((a) => [
            <Stack key="a" spacing={0.25}><Typography variant="body2" sx={{ fontWeight: 600 }}>{a.name}</Typography><Typography variant="caption" color="text.secondary" sx={{ fontFamily: 'monospace' }}>{WATCHED[a.watch] ?? a.pattern}</Typography></Stack>,
            <StatusChip key="s" label={a.severity} tone={a.severity === 'critical' ? 'bad' : a.severity === 'warning' ? 'warn' : 'info'} />,
            n(a.matched), n(a.raised),
          ])}
        />
      ),
    },
  ];
}

export function Monitoring({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [choice, setChoice] = useState('7');
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const period = periodQuery(choice, from, to);
  const figures = useApi<Figures>(period && monitoringPath(org.slug, period));
  const m = figures.data;
  const t = m?.telemetry;
  const sent = m ? m.messages.reduce((all, c) => all + c.sent, 0) : 0;
  const arrived = m ? m.messages.reduce((all, c) => all + c.delivered, 0) : 0;
  const blocked = m ? m.blocked.enforced + m.blocked.monitored : 0;
  const day = (label: string, value: string, onChange: (v: string) => void) => (
    <TextField type="date" label={label} value={value} onChange={(e) => onChange(e.target.value)} slotProps={{ inputLabel: { shrink: true } }} sx={{ flex: '1 1 150px' }} />
  );

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Every log of the period at a glance: errors, messages, payments, blocked requests, events and alerts."
        actions={(
          <TextField select label="Period" value={choice} onChange={(e) => setChoice(e.target.value)} sx={{ minWidth: 160 }}>
            {PERIODS.map(([id, label]) => <MenuItem key={id} value={id}>{label}</MenuItem>)}
          </TextField>
        )}
      />
      {choice === 'dates' && (
        <Stack direction="row" sx={{ gap: 1.5, flexWrap: 'wrap', alignItems: 'center', maxWidth: 480 }}>
          {day('First day', from, setFrom)}{day('Last day', to, setTo)}
          {!period && <Typography variant="body2" color="text.secondary">Choose a first and a last day, at most a year apart.</Typography>}
        </Stack>
      )}
      {figures.error && <Alert severity="error" action={<Button color="inherit" onClick={figures.reload}>Retry</Button>}>{figures.error.message}</Alert>}
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
        <Stat label="Logs" value={t ? n(t.total) : '—'} hint={m ? `${m.from} to ${m.to} · ${n(m.before.logs)} before` : undefined} />
        <Stat label="Errors" value={t ? n(t.errors.current) : '—'} hint={m ? hints(changeText(m.telemetry.errors.current, m.telemetry.errors.previous), targetText(m.telemetry.errors.current / m.days, m.targets.errorsPerDay, 'most')) : undefined} />
        <Stat label="Errors in production" value={t ? n(t.productionErrors) : '—'} />
        <Stat label="Warnings" value={t ? n(t.byLevel.warn ?? 0) : '—'} />
        <Stat label="Messages delivered" value={m ? pct(sent ? arrived / sent : null) : '—'} hint={m ? hints(`${pct(m.before.deliveredRate)} before`, targetText(sent ? arrived / sent : null, m.targets.deliveryRate, 'least')) : undefined} />
        <Stat label="Payments captured" value={m ? formatMoney(m.payments.capturedAmount) : '—'} hint={m ? `${formatMoney(m.before.capturedAmount)} before` : undefined} />
        <Stat label="Payment success" value={m ? pct(m.payments.successRate) : '—'} hint={m ? hints(`${pct(m.before.paymentRate)} before`, targetText(m.payments.successRate, m.targets.paymentSuccess, 'least')) : undefined} />
        <Stat label="Blocked" value={m ? n(blocked) : '—'} hint={m ? hints(`${n(m.before.blocked)} before`, targetText(blocked / m.days, m.targets.blockedPerDay, 'most')) : undefined} />
      </Box>
      {m && <DashboardGrid dashboardId="logs-monitoring" title="Details" exportName={title} widgets={widgetsOf(m, org.slug)} />}
    </Stack>
  );
}
