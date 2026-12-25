/** Appointments, events, days off and free times on a calendar: a day, a week, a month or what comes next, for everybody or one person, room or place. */
import { dates, EventCalendar, Problem, useApi, type CalEvent } from '@dashapp/platform-ui';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Calendar } from './api.ts';
import { clock, Page, people, Side, useDesk, useOptions, wall } from './common.tsx';
import { DayDialog } from './DayDialog.tsx';

const freeTimes = (n: number): string => {
  if (n === 0) return 'No free times';
  return n === 1 ? '1 free time' : `${n} free times`;
};

/** What the calendar draws, at the hours of the place where it happens. */
export function drawn({ visits, events, closed, blocks, free }: Calendar): CalEvent[] {
  const done = (status: string) => status === 'completed' || status === 'no-show';
  return [
    ...closed.map((day) => ({ id: `closed/${day}`, title: 'Closed', start: day, done: true })),
    ...free.map(({ day, times }) => ({ id: `free/${day}`, title: freeTimes(times.length), start: day })),
    ...blocks.map((b) => ({
      id: `blocks/${b.id}`, title: `Closed: ${b.name}`, start: wall(b.startsAt, b.timeZone), end: wall(b.endsAt, b.timeZone), done: true, subtitle: [`until ${clock(b.endsAt, b.timeZone)}`, b.note].filter(Boolean).join(' · '),
    })),
    ...visits.map((b) => ({
      id: `bookings/${b.id}`, title: `${b.what}: ${b.name}`, start: wall(b.startsAt, b.timeZone), end: wall(b.endsAt, b.timeZone), done: done(b.status),
      subtitle: [b.with, people(b.guests), b.status === 'pending' && 'waiting'].filter(Boolean).join(' · '),
    })),
    ...events.map((e) => ({
      id: `events/${e.id}`, title: e.title, start: wall(e.startsAt, e.timeZone), end: wall(e.endsAt, e.timeZone), done: done(e.status), subtitle: `${e.booked} of ${e.seats} booked${e.status === 'draft' ? ' · draft' : ''}`,
    })),
  ];
}

const Pick = ({ label, none = 'Everything', value, options, onChange }: Readonly<{ label: string; none?: string; value: string; options: ReturnType<typeof useOptions>; onChange: (value: string) => void }>) => (
  <TextField select label={label} value={value} onChange={(e) => onChange(e.target.value)} fullWidth slotProps={{ inputLabel: { shrink: true }, select: { displayEmpty: true } }}>
    <MenuItem value="">{none}</MenuItem>
    {options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
  </TextField>
);

export function CalendarPage({ title }: Readonly<{ title: string }>) {
  const { api, open } = useDesk();
  const [days, setDays] = useState<{ from: string; until: string } | null>(null);
  const [resource, setResource] = useState('');
  const [place, setPlace] = useState('');
  const [service, setService] = useState('');
  const [day, setDay] = useState('');
  const services = useOptions('services', { active: 'true' });
  const resources = useOptions('resources', { active: 'true' });
  const places = useOptions('places', { active: 'true' });
  const { data, error, loading, reload } = useApi<Calendar>(days && api('calendar', { ...days, resource, place, service }));
  return (
    <Page title={title} description="Appointments, events and days off. Choose a service to see its free times, and open a day to close some of them.">
      <Side columns={3}><Pick label="Free times of" none="No service" value={service} options={services} onChange={setService} /><Pick label="Person or room" value={resource} options={resources} onChange={setResource} /><Pick label="Place" value={place} options={places} onChange={setPlace} /></Side>
      {error && <Problem error={error} retry={reload} />}
      <EventCalendar
        events={data ? drawn(data) : []} loading={loading} views={['day', 'week', 'month', 'agenda']}
        onRangeChange={({ from, to }) => setDays({ from: dates.todayKey(from), until: dates.todayKey(to) })}
        onEventClick={({ id, start }) => {
          const [section, record] = id.split('/');
          if (service && (section === 'free' || section === 'blocks')) setDay(start.slice(0, 10));
          if (section === 'bookings' || section === 'events') open(section, `/${record}`);
        }}
      />
      {data && <Typography variant="caption" color="text.secondary">Each time is the one on the clock where it happens. Days off are those of {data.timeZone}.</Typography>}
      {day && <DayDialog service={service} resource={resource} day={day} onClose={() => setDay('')} onChange={reload} />}
    </Page>
  );
}
