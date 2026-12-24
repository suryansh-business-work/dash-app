/** Analytics: how conversations with the bots end over a range of days, what the AI steps took, and where people leave a bot. */
import {
  Card, dates, DayBars, Loading, Problem, ScrollBox, SectionHeader, Stat, useApi, usePortal,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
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
import { paths, type Bot, type BotReport, type Ends } from './api.ts';
import { count, str } from './common.tsx';
import { stepName, summaryOf } from './flowKinds.tsx';

const NONE = '—';
const share = (n: number | null) => (n === null ? NONE : `${n}%`);

/** "45 s", "3 min" or "2 h 5 min". */
export function lasted(seconds: number | null): string {
  if (seconds === null) return NONE;
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.round(seconds / 60);
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

type Ending = 'completed' | 'handover' | 'abandoned' | 'failed' | 'stopped' | 'active';
/** How conversations end, with the colour each has in the chart. */
const ENDINGS: Array<[Ending, string, string]> = [
  ['completed', 'Finished', 'success.main'], ['handover', 'Given to a person', 'info.main'], ['abandoned', 'Abandoned', 'warning.main'],
  ['failed', 'Failed', 'error.main'], ['stopped', 'Stopped', 'text.disabled'], ['active', 'Going on', 'divider'],
];

const Figures = ({ children }: Readonly<{ children: ReactNode }>) => (
  <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(180px, 1fr))' }}>{children}</Box>
);

/** A bar for every day, each cut into how that day's conversations ended. */
function PerDay({ days }: Readonly<{ days: BotReport['days'] }>) {
  const told = (d: Ends) => ENDINGS.filter(([k]) => d[k] > 0).map(([k, label]) => `${count(d[k])} ${label.toLowerCase()}`).join(', ');
  return (
    <Stack spacing={1}>
      <DayBars
        label="Conversations per day" height={140}
        bars={days.map((d) => ({ key: d.date, text: `${d.date}: ${count(d.started)} started${d.started ? ` (${told(d)})` : ''}`, parts: ENDINGS.map(([k, , color]) => ({ value: d[k], color })) }))}
      />
      <Stack direction="row" sx={{ flexWrap: 'wrap', columnGap: 2, rowGap: 0.5 }}>
        {ENDINGS.map(([k, label, color]) => (
          <Stack key={k} direction="row" sx={{ alignItems: 'center', gap: 0.75 }}>
            <Box aria-hidden sx={{ width: 10, height: 10, borderRadius: 0.5, bgcolor: color }} />
            <Typography variant="caption" color="text.secondary">{label}</Typography>
          </Stack>
        ))}
      </Stack>
    </Stack>
  );
}

const NUMBERS: Array<[string, (b: BotReport['bots'][number]) => string]> = [
  ['People', (b) => count(b.people)], ['Started', (b) => count(b.started)], ...ENDINGS.slice(0, 4).map(([k, label]): [string, (b: Ends) => string] => [label, (b) => count(b[k])]),
  ['Completion', (b) => share(b.rate)], ['Average length', (b) => lasted(b.avgSeconds)],
];

function PerBot({ rows, onOpen }: Readonly<{ rows: BotReport['bots']; onOpen: (id: string) => void }>) {
  return (
    <ScrollBox label="Bots">
      <Table aria-label="Bots">
        <TableHead><TableRow><TableCell>Bot</TableCell>{NUMBERS.map(([head]) => <TableCell key={head} align="right">{head}</TableCell>)}</TableRow></TableHead>
        <TableBody>
          {rows.map((b) => (
            <TableRow key={b.id}>
              <TableCell><Button color="inherit" size="small" onClick={() => onOpen(b.id)}>{b.name}</Button></TableCell>
              {NUMBERS.map(([head, cell]) => <TableCell key={head} align="right">{cell(b)}</TableCell>)}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/** How many people came as far as each step. */
function Steps({ steps }: Readonly<{ steps: NonNullable<BotReport['steps']> }>) {
  const most = Math.max(1, ...steps.map((s) => s.people));
  return (
    <ScrollBox label="Steps">
      <Table aria-label="Steps">
        <TableHead>
          <TableRow><TableCell>Step</TableCell><TableCell sx={{ minWidth: 160 }}>People who reached it</TableCell><TableCell align="right">Share</TableCell><TableCell align="right">Lost here</TableCell></TableRow>
        </TableHead>
        <TableBody>
          {steps.map(({ node, people, left }) => {
            const part = Math.round((people / most) * 100);
            return (
              <TableRow key={node.id}>
                <TableCell sx={{ maxWidth: 320 }}>
                  <Typography variant="body2" sx={{ fontWeight: 600 }}>{stepName(node.kind)}</Typography>
                  <Typography variant="caption" color="text.secondary" component="div" noWrap>{summaryOf(node)}</Typography>
                </TableCell>
                <TableCell>
                  <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
                    <LinearProgress variant="determinate" value={part} aria-hidden sx={{ flexGrow: 1, height: 8, borderRadius: 1 }} />
                    <Typography variant="body2" sx={{ fontVariantNumeric: 'tabular-nums' }}>{count(people)}</Typography>
                  </Stack>
                </TableCell>
                <TableCell align="right">{`${part}%`}</TableCell>
                <TableCell align="right">{count(left)}</TableCell>
              </TableRow>
            );
          })}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function Numbers({ report, onOpen }: Readonly<{ report: BotReport; onOpen: (id: string) => void }>) {
  const { totals: t, ai } = report;
  return (
    <Stack spacing={2}>
      <Figures>
        <Stat label="People" value={count(t.people)} hint={`In ${count(t.chats)} chats`} />
        <Stat label="Conversations" value={count(t.started)} hint={`${count(t.active)} still going on`} />
        <Stat label="Completion" value={share(t.rate)} hint={`${count(t.completed)} finished, ${count(t.handover)} given to a person`} />
        <Stat label="Abandoned" value={count(t.abandoned)} hint="They stopped answering, or the bot did not understand them" />
        <Stat label="Failed" value={count(t.failed)} hint={`${count(t.stopped)} more were stopped`} />
        <Stat label="Average length" value={lasted(t.avgSeconds)} hint={t.avgSteps === null ? undefined : `${count(t.avgSteps)} steps`} />
        <Stat label="AI calls" value={count(ai.calls)} hint={`${count(ai.failed)} failed`} />
        <Stat label="AI tokens" value={count(ai.tokens)} hint={ai.avgMs === null ? undefined : `${(ai.avgMs / 1000).toFixed(1)} s for an answer`} />
      </Figures>
      {t.started === 0 ? <Typography color="text.secondary">No bot talked with anybody in these days.</Typography> : (
        <>
          <Card title="Conversations per day"><PerDay days={report.days} /></Card>
          {report.steps ? <Card title="How far people come"><Steps steps={report.steps} /></Card> : <Card title="Per bot"><PerBot rows={report.bots} onOpen={onOpen} /></Card>}
        </>
      )}
    </Stack>
  );
}

const RANGES: Array<[number, string]> = [[7, '7 days'], [30, '30 days'], [90, '90 days']];

export function Report({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [today] = useState(() => dates.todayKey());
  const [range, setRange] = useState({ from: dates.addDays(today, -29), to: today });
  const [bot, setBot] = useState('');
  const bots = useApi<{ items: Bot[] }>(paths.bots(org.slug)).data?.items ?? [];
  const offset = String(-new Date().getTimezoneOffset());
  const { data, error, reload } = useApi<BotReport>(paths.report(org.slug, { ...range, offset, bot }));
  const day = (key: 'from' | 'to', label: string) => (
    <TextField
      size="small" type="date" label={label} value={range[key]} slotProps={{ inputLabel: { shrink: true }, htmlInput: { max: today } }}
      onChange={(e) => { if (dates.isDay(e.target.value)) setRange({ ...range, [key]: e.target.value }); }}
    />
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How conversations with the bots end, and where people leave. A conversation counts on the day it started; bots in test mode are left out." />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        {day('from', 'From')}
        {day('to', 'To')}
        {RANGES.map(([n, label]) => <Button key={n} size="small" color="inherit" onClick={() => setRange({ from: dates.addDays(today, 1 - n), to: today })}>{label}</Button>)}
        <TextField select size="small" label="Bot" value={bot} onChange={(e) => setBot(e.target.value)} sx={{ minWidth: 200 }}>
          <MenuItem value="">All bots</MenuItem>
          {bots.map((b) => <MenuItem key={b.id} value={b.id}>{str(b.values.name)}</MenuItem>)}
        </TextField>
      </Stack>
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : <Numbers report={data} onOpen={setBot} />}
    </Stack>
  );
}
