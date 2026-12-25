/** What the Time Tracker's pages share: how times are written, the frame of a page with who may see it, periods and people. */
import {
  Card, dates, dateTimeText, DownloadButton, Empty, Form, FormDate, formatPattern, FormSubmit, Loading, msg, numberText, Problem, SectionHeader, Stat, StatusChip, t, uiLanguage, uiLocale,
  useApi, useFormScope, useOrgStream, usePolling, usePortal, useSchemaForm, useWatch, y, rules, type Tone, MoreFields,
} from '@dashapp/platform-ui';
import Autocomplete from '@mui/material/Autocomplete';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState, type ReactNode } from 'react';
import { api, type Breaks, type Choice, type Claim, type DayStatus, type Me, type Tracked } from './api.ts';

// ---- Times ----

export const MINUTE = 60_000;
export const HOUR = 60 * MINUTE;

/** "7 h 30 min" */
export function hours(ms: number): string {
  const all = Math.round(ms / MINUTE);
  const [h, m] = [Math.floor(all / 60), all % 60];
  if (h === 0) return t('{{m}} min', { m: numberText(m) });
  return m === 0 ? t('{{h}} h', { h: numberText(h) }) : t('{{h}} h {{m}} min', { h: numberText(h), m: numberText(m) });
}

/** "7:30", where there is little room. */
export function short(ms: number): string {
  const all = Math.round(ms / MINUTE);
  return `${Math.floor(all / 60)}:${String(all % 60).padStart(2, '0')}`;
}

/** Hours with one decimal, for charts. */
export const inHours = (ms: number): number => Math.round(ms / HOUR * 10) / 10;

/** A moment as the clock on the wall showed it in `zone` (a zone nobody knows: here). */
export function wall(at: number, zone: string): Date {
  const date = new Date(at);
  try {
    const parts = new Intl.DateTimeFormat('en-US', {
      timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric',
    }).formatToParts(date);
    const of = (type: string) => Number(parts.find((p) => p.type === type)!.value);
    return new Date(of('year'), of('month') - 1, of('day'), of('hour'), of('minute'), of('second'));
  } catch {
    return date;
  }
}

/** "9:30 am" in the person's own time zone, as the organization writes times. */
export function clock(at: number, zone: string): string {
  const pattern = uiLanguage()?.timeFormat;
  const date = wall(at, zone);
  return pattern ? formatPattern(date, pattern) : new Intl.DateTimeFormat(uiLocale(), { timeStyle: 'short' }).format(date);
}

export const moment = (at: number | null | undefined): string => (at ? dateTimeText(new Date(at)) : '—');
export const percent = (share: number | null): string => (share === null ? '—' : t('{{n}}%', { n: numberText(share) }));

// ---- Words ----

/** The days of the week as the server names them, Monday first. */
export const WEEK = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];
export const weekOptions = (): Choice[] => dates.weekdayNames().map((label, i) => ({ value: WEEK[i]!, label }));
export const weekText = (days: readonly string[]): string => weekOptions().filter((d) => days.includes(d.value)).map((d) => d.label).join(', ') || '—';

export const DAY_STATUS: Readonly<Record<DayStatus, [string, Tone]>> = {
  done: [msg('Done'), 'good'], short: [msg('Too short'), 'warn'], none: [msg('No time'), 'bad'], today: [msg('Today'), 'info'], future: [msg('To come'), 'neutral'],
  weekly: [msg('Day off'), 'neutral'], holiday: [msg('Holiday'), 'info'], leave: [msg('Leave'), 'info'],
};
const CLAIM: Readonly<Record<string, [string, Tone]>> = {
  pending: [msg('Waiting'), 'warn'], approved: [msg('Approved'), 'good'], rejected: [msg('Not approved'), 'bad'], withdrawn: [msg('Withdrawn'), 'neutral'],
};
export const STATE: Readonly<Record<string, [string, Tone]>> = {
  recording: [msg('Recording'), 'good'], paused: [msg('Paused'), 'warn'], idle: [msg('Away from the keyboard'), 'warn'], stopped: [msg('Not recording'), 'neutral'], offline: [msg('Offline'), 'neutral'],
};
export const PRESENCE: Readonly<Record<string, string>> = {
  working: msg('Working'), lunch: msg('Lunch'), break: msg('Break'), meeting: msg('In a meeting'), away: msg('Away'),
};

/** A word of one of the lists above; what the list does not know shows as it is. */
export const word = (list: Readonly<Record<string, [string, Tone]>>, value: string): [string, Tone] => {
  const found = list[value];
  return found ? [t(found[0]), found[1]] : [value, 'neutral'];
};
export function Chip({ of, value }: Readonly<{ of: Readonly<Record<string, [string, Tone]>>; value: string }>) {
  const [label, tone] = word(of, value);
  return <StatusChip label={label} tone={tone} />;
}
/** The project and task a claim is for. */
export const claimWork = (c: Claim): string => [c.projectName, c.taskTitle].filter(Boolean).join(' · ');
export const ClaimStatus = ({ value }: Readonly<{ value: string }>) => <Chip of={CLAIM} value={value} />;
export const presenceText = (state: string): string => t(PRESENCE[state] ?? state);
export const BREAKS = ['lunch', 'break', 'meeting', 'away'] as const;
/** A tile for each state somebody was in, as they said it themselves; none while the organization does not keep it. */
export const BreakStats = ({ breaks }: Readonly<{ breaks: Breaks }>) => BREAKS.filter((state) => breaks[state] > 0)
  .map((state) => <Stat key={state} label={presenceText(state)} value={hours(breaks[state])} hint={t('Not counted as work')} />);

// ---- The frame of a page ----

type ApiState<T> = ReturnType<typeof useApi<T>>;

/** What a load answered, with the states in between. */
export function Loaded<T>({ state, children }: Readonly<{ state: ApiState<T>; children: (data: T) => ReactNode }>) {
  if (state.error) return <Problem error={state.error} retry={state.reload} />;
  return state.data ? <>{children(state.data)}</> : <Loading />;
}

/** Does this person have a time sheet (access now, or once)? */
export const isTracked = (me: Me): me is Tracked => me.access !== null;

const NOT_FOR_YOU = {
  lead: msg('This page is for people who manage somebody’s time. You see your own time under “My time”.'),
  own: msg('Only the owners and admins of your organization can open this page.'),
};

type FrameProps = Readonly<{
  title: string;
  description: string;
  /** Who may see it; everybody without. */
  need?: 'lead' | 'own';
  actions?: (me: Me) => ReactNode;
  children: (me: Me, reload: () => void) => ReactNode;
}>;

/** A page with its title, for the people it is for. The server checks the same again for every call. */
export function Frame({ title, description, need, actions, children }: FrameProps) {
  const { org } = usePortal();
  const me = useApi<Me>(api(org.slug, 'me'));
  const may = (data: Me) => (need === 'own' ? data.manages : need !== 'lead' || data.leads);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={description} actions={me.data && may(me.data) ? actions?.(me.data) : undefined} />
      <Loaded state={me}>{(data) => (may(data) ? children(data, me.reload) : <Card><Empty>{t(NOT_FOR_YOU[need!])}</Empty></Card>)}</Loaded>
    </Stack>
  );
}

/** Reads again when the server tells of something new, and every minute in case it could not. */
export function useFresh(events: readonly string[], reload: () => void, intervalMs = MINUTE): void {
  useOrgStream(Object.fromEntries(events.map((name) => [`tracker.${name}`, reload])), { onResync: reload });
  usePolling(reload, { intervalMs });
}

// ---- Periods and people ----

export type Range = { from: string; to: string };
/** The most days the server answers at once. */
const MOST_DAYS = 93;
const PERIODS = { week: msg('This week'), 'last-week': msg('Last week'), month: msg('This month'), 'last-month': msg('Last month'), own: msg('Other days') };
type Period = keyof typeof PERIODS;

/** The days of a named period, weeks from Monday. */
export function rangeOf(period: Exclude<Period, 'own'>, today = dates.todayKey()): Range {
  const monday = dates.addDays(today, -((dates.weekdayOf(today) + 6) % 7));
  if (period === 'week') return { from: monday, to: dates.addDays(monday, 6) };
  if (period === 'last-week') return { from: dates.addDays(monday, -7), to: dates.addDays(monday, -1) };
  const month = dates.shiftMonth(dates.monthOf(today), period === 'month' ? 0 : -1);
  return { from: dates.firstDayOf(month), to: dates.lastDayOf(month) };
}

export const RANGE = y.object({
  from: rules.day().required(),
  to: rules.day().required()
    .test('order', msg('The last day cannot be before the first'), (to, { parent }) => to >= parent.from)
    .test('length', () => t('Choose at most {{days}} days', { days: MOST_DAYS }), (to, { parent }) => dates.calendarDays(parent.from, to) <= MOST_DAYS),
});

function OwnDays({ range, onRange }: Readonly<{ range: Range; onRange: (range: Range) => void }>) {
  const form = useSchemaForm(RANGE, { defaultValues: range, onSubmit: (next) => onRange(next) });
  return (
    <Form form={form} label={t('Other days')} sx={{ flexDirection: { sm: 'row' }, gap: 1.5, alignItems: 'flex-start', '& > *': { mt: '0 !important' } }}>
      <FormDate name="from" label={t('From')} />
      <FormDate name="to" label={t('To')} />
      <FormSubmit variant="outlined">{t('Show')}</FormSubmit>
    </Form>
  );
}

/** Chooses the days a page is about. */
export function PeriodBar({ range, onRange, children }: Readonly<{ range: Range; onRange: (range: Range) => void; children?: ReactNode }>) {
  const [period, setPeriod] = useState<Period>('month');
  const choose = (next: Period) => {
    setPeriod(next);
    if (next !== 'own') onRange(rangeOf(next));
  };
  return (
    <Stack direction={{ sm: 'row' }} useFlexGap sx={{ gap: 1.5, flexWrap: 'wrap', alignItems: { sm: 'flex-start' } }}>
      <TextField select label={t('Period')} value={period} onChange={(e) => choose(e.target.value as Period)} sx={{ minWidth: 180 }}>
        {(Object.keys(PERIODS) as Period[]).map((p) => <MenuItem key={p} value={p}>{t(PERIODS[p])}</MenuItem>)}
      </TextField>
      {period === 'own' && <OwnDays range={range} onRange={onRange} />}
      {children}
    </Stack>
  );
}

/** Fields that only matter while the switch `name` of their form is on. */
export function While({ name, children }: Readonly<{ name: string; children: ReactNode }>) {
  return useWatch({ control: useFormScope().control, name }) ? <>{children}</> : null;
}

export type Named = { email: string; name: string };

/** Chooses one of the people; `all` names the choice of nobody in particular. */
export function PersonPick({ people, value, onChange, all }: Readonly<{ people: readonly Named[]; value: string; onChange: (email: string) => void; all?: string }>) {
  return (
    <Autocomplete
      options={people} value={people.find((p) => p.email === value) ?? null} onChange={(_, next) => onChange(next?.email ?? '')}
      getOptionLabel={(p) => p.name} getOptionKey={(p) => p.email} isOptionEqualToValue={(a, b) => a.email === b.email} disableClearable={!all as false}
      noOptionsText={t('Nobody found')} sx={{ minWidth: { sm: 280 } }}
      renderInput={(params) => <TextField {...params} label={t('Person')} placeholder={all} slotProps={{ ...params.slotProps, inputLabel: { ...params.slotProps.inputLabel, shrink: true } }} />}
    />
  );
}

/** The same figures as files. `path` is the report's address without the kind. */
export function Files({ path, query, name }: Readonly<{ path: string; query: Record<string, string>; name: string }>) {
  const { org } = usePortal();
  return (
    <Stack direction="row" spacing={1} role="group" aria-label={t('Download')}>
      {[['pdf', 'PDF'], ['xlsx', 'Excel'], ['csv', 'CSV']].map(([kind, label]) => (
        <DownloadButton key={kind} variant="outlined" path={api(org.slug, `${path}/${kind}`, query)} fileName={`${name}-${query.from}-${query.to}.${kind}`}>{label}</DownloadButton>
      ))}
    </Stack>
  );
}

/** What the app on a computer does now; nobody home counts as offline. */
export const StateOf = ({ online, state }: Readonly<{ online: boolean; state: string }>) => <Chip of={STATE} value={online ? state : 'offline'} />;

/** A closed group of fields a form can be saved without. */
export function More({ title, children, open }: Readonly<{ title: string; children: ReactNode; open?: boolean }>) {
  return <MoreFields title={title} defaultExpanded={open}><Stack spacing={2.5}>{children}</Stack></MoreFields>;
}
