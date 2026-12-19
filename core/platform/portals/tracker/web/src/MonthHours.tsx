/** The hours of one person, a month at a time: every day as a button that opens the day. */
import { Card, dates, DetailDrawer, formatDate, formatMoney, hiddenText, Stat, t, tokens, useApi, useParam, usePortal, type Tone } from '@dashapp/platform-ui';
import ChevronLeft from '@mui/icons-material/ChevronLeft';
import ChevronRight from '@mui/icons-material/ChevronRight';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { api, type Days, type Earnings, type Line, type Total } from './api.ts';
import { BreakStats, DAY_STATUS, Files, hours, Loaded, percent, short, useFresh, word } from './common.tsx';
import { DayView } from './DayView.tsx';
import { MonthPlaces } from './MonthPlaces.tsx';

const EDGE: Readonly<Record<Tone, string>> = { good: tokens.success, warn: tokens.warning, bad: tokens.error, info: tokens.violet, neutral: 'transparent' };

/** `more`: tiles after these. */
export function Totals({ total, more }: Readonly<{ total: Total; more?: ReactNode }>) {
  return (
    <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
      <Stat label={t('Worked')} value={hours(total.workedMs)} hint={total.offComputerMs > 0 ? t('{{time}} of it away from the computer', { time: hours(total.offComputerMs) }) : undefined} />
      <Stat label={t('Expected until now')} value={hours(total.targetMs)} />
      <Stat label={t('Missing')} value={hours(total.missingMs)} />
      <Stat label={t('More than expected')} value={hours(total.overMs)} />
      <Stat label={t('Activity')} value={percent(total.activity)} hint={t('Time with the keyboard or mouse in use')} />
      <BreakStats breaks={total.breaks} />
      {more}
    </Box>
  );
}

function DayButton({ line, isToday, onOpen }: Readonly<{ line: Line; isToday: boolean; onOpen: () => void }>) {
  const [label, tone] = word(DAY_STATUS, line.status);
  const said = line.name || label;
  return (
    <ButtonBase
      onClick={onOpen}
      sx={{
        width: '100%', minHeight: { xs: 58, sm: 84 }, p: { xs: 0.5, sm: 1 }, flexDirection: 'column', alignItems: 'flex-start', justifyContent: 'flex-start', textAlign: 'left', borderRadius: 1,
        border: 1, borderColor: isToday ? 'text.primary' : 'divider', borderBottom: `3px solid ${EDGE[tone]}`, bgcolor: tone === 'neutral' ? tokens.raised : 'background.paper',
        '&:hover': { borderColor: 'text.primary' }, '&:focus-visible': { outline: `2px solid ${tokens.focus}`, outlineOffset: 1 },
      }}
    >
      <Typography component="span" variant="caption" sx={{ fontWeight: isToday ? 700 : 500, color: 'text.secondary' }}>{Number(line.day.slice(8))}</Typography>
      {line.workedMs > 0 && <Typography component="span" sx={{ fontSize: { xs: '0.8125rem', sm: '1rem' }, fontWeight: 650 }}>{short(line.workedMs)}</Typography>}
      <Typography component="span" variant="caption" aria-hidden sx={{ display: { xs: 'none', sm: 'block' }, color: 'text.secondary', maxWidth: '100%', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{said}</Typography>
      <Box component="span" sx={hiddenText}>{t('{{day}}: worked {{worked}} of {{target}}, {{status}}', { day: formatDate(line.day), worked: hours(line.workedMs), target: hours(line.targetMs), status: said })}</Box>
    </ButtonBase>
  );
}

function Grid({ month, data, onOpen }: Readonly<{ month: string; data: Days; onOpen: (day: string) => void }>) {
  const of = new Map(data.days.map((l) => [l.day, l]));
  return (
    <Box component="ol" aria-label={t('Days of {{month}}', { month: dates.formatMonth(month) })} sx={{ m: 0, p: 0, listStyle: 'none', display: 'grid', gap: { xs: 0.5, sm: 1 }, gridTemplateColumns: 'repeat(7, minmax(0, 1fr))' }}>
      {dates.weekdayNames().map((name) => <Typography key={name} component="li" aria-hidden variant="caption" color="text.secondary" sx={{ fontWeight: 600, overflow: 'hidden' }}>{name}</Typography>)}
      {dates.monthGrid(month).flatMap((week, row) => week.map((day, column) => {
        const line = day && of.get(day);
        return line
          ? <li key={day}><DayButton line={line} isToday={day === data.today} onOpen={() => onOpen(day)} /></li>
          : <li key={`${row}-${column}`} aria-hidden />;
      }))}
    </Box>
  );
}

/** `own`: the page is the person's own. */
export function MonthHours({ person, own }: Readonly<{ person: string; own: boolean }>) {
  const { org } = usePortal();
  const [asked, setMonth] = useParam('month');
  const [day, setDay] = useParam('day');
  const now = dates.monthOf(dates.todayKey());
  const month = asked && dates.parseMonth(asked) ? asked : now;
  const range = { from: dates.firstDayOf(month), to: dates.lastDayOf(month) };
  const days = useApi<Days>(api(org.slug, 'days', { ...range, person }));
  const pay = useApi<Earnings>(api(org.slug, 'earnings', { ...range, person })).data?.earnings;
  const [places, setPlaces] = useState(false);
  useFresh(['tracker'], days.reload);
  const move = (by: number) => setMonth(dates.shiftMonth(month, by));
  return (
    <Stack spacing={2}>
      <Stack direction="row" useFlexGap sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <IconButton aria-label={t('Previous month')} onClick={() => move(-1)}><ChevronLeft fontSize="small" /></IconButton>
        <Typography variant="h2" aria-live="polite" sx={{ minWidth: 150, textAlign: 'center' }}>{dates.formatMonth(month)}</Typography>
        <IconButton aria-label={t('Next month')} onClick={() => move(1)} disabled={month >= now}><ChevronRight fontSize="small" /></IconButton>
        <Box sx={{ flexGrow: 1 }} />
        <Files path="reports/hours" query={{ ...range, person }} name="hours" />
      </Stack>
      <Loaded state={days}>{(data) => (
        <>
          <Totals total={data.total} more={pay && <Stat label={t('Earned')} value={formatMoney(pay.amount, pay.currency)} hint={t('{{rate}} an hour', { rate: formatMoney(pay.rate, pay.currency) })} />} />
          <Card>
            <Grid month={month} data={data} onOpen={setDay} />
          </Card>
          <Box><Button color="inherit" variant="outlined" onClick={() => setPlaces(true)}>{t('Places of this month')}</Button></Box>
          {places && (
            <DetailDrawer open onClose={() => setPlaces(false)} title={t('Places of {{month}}', { month: dates.formatMonth(month) })} subtitle={data.person.name}>
              <MonthPlaces query={{ ...range, person }} />
            </DetailDrawer>
          )}
          {day && dates.isDay(day) && (
            <DetailDrawer open width="md" onClose={() => setDay(null)} title={formatDate(day)} subtitle={data.person.name}>
              <DayView day={day} person={person} own={own} onChange={days.reload} />
            </DetailDrawer>
          )}
        </>
      )}</Loaded>
    </Stack>
  );
}
