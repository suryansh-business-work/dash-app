import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Block, Calendar, DayPage } from '../api.ts';
import { CalendarPage, drawn } from '../CalendarPage.tsx';
import { API, click, open, pick, press, type } from './fixtures.tsx';

const now = new Date();
const day = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
const block: Block = { id: 'k1', thing: 'r1', name: 'Ben', note: 'Dentist', by: 'asha@acme.com', timeZone: 'UTC', startsAt: `${day}T12:00:00Z`, endsAt: `${day}T13:00:00Z` };
const facts: Calendar = { timeZone: 'UTC', closed: [], visits: [], events: [], blocks: [block], free: [{ day, times: ['09:00', '10:00'] }] };
const page = (change: Partial<DayPage> = {}): DayPage => ({
  day, timeZone: 'UTC', holiday: false, slots: [{ start: `${day}T09:00:00Z`, end: `${day}T10:00:00Z`, left: 1 }], things: [{ id: 'r1', name: 'Ben' }, { id: 'r2', name: 'Studio' }], blocks: [block],
  hours: [{ owner: 'r1', name: 'Ben', spans: [{ from: '09:00', until: '24:00' }], special: true, note: 'Late' }, { owner: 'common', name: 'Everyone and everywhere', spans: [], special: false, note: null }], ...change,
});
const DAY = `GET ${API}/calendar/day`;

async function openDay(facing: Partial<DayPage> = {}, name: RegExp = /2 free times/) {
  const { api } = open(CalendarPage, 'calendar', { [`GET ${API}/calendar`]: facts, [DAY]: page(facing), [`POST ${API}/blocks`]: { ok: true }, [`POST ${API}/blocks/k1/remove`]: { ok: true }, [`PUT ${API}/hours/r1/days/${day}`]: {}, [`PUT ${API}/hours/common/days/${day}`]: {} });
  await pick('Free times of', 'Haircut');
  await waitFor(() => expect(api.to(`GET ${API}/calendar`).at(-1)!.query.get('service')).toBe('s1'));
  fireEvent.click((await screen.findAllByRole('button', { name }))[0]!);
  await screen.findByRole('dialog');
  return api;
}

it('counts the free times of each day, and draws what is closed', () => {
  const at = (n: number) => ({ day, times: Array.from({ length: n }, () => '09:00') });
  expect(drawn({ ...facts, free: [at(0), at(1), at(2)] }).map((e) => e.title)).toEqual(['No free times', '1 free time', '2 free times', 'Closed: Ben']);
  expect(drawn(facts)[1]).toMatchObject({ id: 'blocks/k1', start: `${day}T12:00`, done: true });
  expect(drawn({ ...facts, blocks: [{ ...block, note: '' }] })[1]!.subtitle).toMatch(/^until 0?1:00.pm$|^until 13:00$/i);
});

it('opens a closed time only when it is known which service is meant', async () => {
  open(CalendarPage, 'calendar', { [`GET ${API}/calendar`]: { ...facts, free: [] } });
  fireEvent.click((await screen.findAllByRole('button', { name: /Closed: Ben/ }))[0]!);
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

it('closes a free time, a whole day, and opens it again', async () => {
  const api = await openDay();
  await press(/^Close .*9:00/);
  await waitFor(() => expect(api.to(`POST ${API}/blocks`)).toHaveLength(1));
  expect(api.to(`POST ${API}/blocks`)[0]!.body).toEqual({ service: 's1', things: [], from: `${day}T09:00`, until: `${day}T10:00`, note: '' });
  await waitFor(() => expect(api.to(DAY)).toHaveLength(2));
  await pick('Close for', 'Studio');
  type('Why it is closed', 'Paint');
  await press('Close the whole day');
  await waitFor(() => expect(api.to(`POST ${API}/blocks`)).toHaveLength(2));
  const whole = api.to(`POST ${API}/blocks`)[1]!.body as { from: string; until: string };
  expect(whole).toMatchObject({ things: ['r2'], from: `${day}T00:00`, note: 'Paint' });
  expect(Date.parse(`${whole.until}Z`) - Date.parse(`${whole.from}Z`)).toBe(86_400_000);
  await press('Open Ben again');
  await waitFor(() => expect(api.to(`POST ${API}/blocks/k1/remove`)).toHaveLength(1));
  click('Close');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
});

it('changes the hours of this day only, and makes it as usual again', async () => {
  const api = await openDay({}, /Closed: Ben/);
  expect(await screen.findByText('09:00 – 00:00 · only on this day · Late')).toBeInTheDocument();
  expect(screen.getByText('Closed · as every week')).toBeInTheDocument();
  click('Change the hours of Ben');
  const form = within(await screen.findByRole('form', { name: 'Hours of Ben' }));
  fireEvent.click(form.getByRole('button', { name: 'Save for this day' }));
  await waitFor(() => expect(api.to(`PUT ${API}/hours/r1/days/${day}`)[0]?.body).toEqual({ spans: [{ from: '09:00', until: '24:00' }], note: 'Late' }));
  await waitFor(() => expect(screen.queryByRole('form')).not.toBeInTheDocument());
  click('Change the hours of Everyone and everywhere');
  click('Add hours');
  click('Save for this day');
  await waitFor(() => expect(api.to(`PUT ${API}/hours/common/days/${day}`)[0]?.body).toEqual({ spans: [{ from: '09:00', until: '17:00' }], note: '' }));
  await waitFor(() => expect(screen.queryByRole('form')).not.toBeInTheDocument());
  click('Change the hours of Ben');
  click('Change the hours of Ben');
  expect(screen.queryByRole('form')).not.toBeInTheDocument();
  click('Ben: as usual');
  await waitFor(() => expect(api.to(`PUT ${API}/hours/r1/days/${day}`)[1]?.body).toEqual({ spans: null }));
});

it('shows a day off with nothing to book', async () => {
  await openDay({ holiday: true, slots: [], blocks: [], things: [{ id: 'r1', name: 'Ben' }] });
  expect(await screen.findByText('This is a day off.')).toBeInTheDocument();
  expect(screen.getByText('Visitors can book nothing on this day.')).toBeInTheDocument();
  expect(screen.queryByRole('combobox', { name: 'Close for' })).not.toBeInTheDocument();
});
