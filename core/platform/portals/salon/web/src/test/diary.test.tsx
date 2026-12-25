import { clock, dayAfter, dayOf } from '@dashapp/platform-ui';
import { screen, waitFor, within } from '@testing-library/react';
import type { DayPage } from '../api.ts';
import { custom } from '../custom.tsx';
import { span } from '../Diary.tsx';
import { API, at, click, here, line, open, pick, type } from './fixtures.tsx';

const Diary = custom.diary!;

const day = (change: Partial<DayPage> = {}): DayPage => ({
  day: '2026-12-28',
  staff: [{ id: 'p1', name: 'Asha', level: 'Senior', hours: [at('10:00'), at('18:00')] }, { id: 'p2', name: 'Bela', level: 'Junior', hours: null }],
  appointments: [{
    id: 'a1', number: 'S1001', client: 'c1', clientName: 'Ida Moe', what: 'Haircut', status: 'booked', startsAt: at('10:00'), endsAt: at('10:30'), total: 500, due: 500, branch: 'b1', bookedBy: 'phone',
    lines: [line('l1'), line('l2', { status: 'cancelled', what: 'Facial' })],
  }],
  ...change,
});

describe('the diary', () => {
  it('shows who works and what is booked, and opens an appointment', async () => {
    const { api } = open(Diary, 'diary?day=2026-12-28', { [`GET ${API}/diary`]: day() });
    const asha = within(await screen.findByRole('group', { name: 'Asha' }));
    expect(asha.getByText('Senior')).toBeInTheDocument();
    expect(asha.queryByText(/Facial/)).not.toBeInTheDocument();
    expect(within(screen.getByRole('group', { name: 'Bela' })).getByText('Off today')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${API}/diary`).at(-1)!.query.get('branch')).toBe('b1'));
    await click('10:00 Ida Moe, Haircut, booked');
    expect(here()).toBe('/appointments/a1');
  });

  it('goes to other days and branches', async () => {
    open(Diary, 'diary?day=2026-12-28&branch=b1', { [`GET ${API}/diary`]: day({ staff: [] }) });
    expect(await screen.findByText('Nobody works on this day.')).toBeInTheDocument();
    await click('Day before');
    expect(here()).toBe('/diary?day=2026-12-27&branch=b1');
    await click('Day after');
    expect(here()).toBe('/diary?day=2026-12-28&branch=b1');
    type('Day', '2027-01-04');
    expect(here()).toBe('/diary?day=2027-01-04&branch=b1');
    type('Day', '');
    expect(here()).toBe('/diary?day=2027-01-04&branch=b1');
    await pick('Branch', 'Mall');
    expect(here()).toBe('/diary?day=2027-01-04&branch=b2');
    await click('Today');
    expect(here()).toBe(`/diary?day=${dayOf(new Date())}&branch=b2`);
    await click('New appointment');
    expect(here()).toBe(`/diary/new?day=${dayOf(new Date())}&branch=b2`);
    await click('Back to the diary');
    expect(here()).toBe(`/diary?day=${dayOf(new Date())}&branch=b2`);
  });

  it('knows the hours of a day', () => {
    const [from, until] = span(day({ appointments: [{ ...day().appointments[0]!, startsAt: at('08:20'), endsAt: at('09:00') }] }));
    expect([clock(new Date(from).toISOString()), clock(new Date(until).toISOString())]).toEqual(['08:00', '18:00']);
    expect(span(day({ staff: [], appointments: [] }))).toEqual([0, 0]);
    expect(dayAfter('2026-12-31', 1)).toBe('2027-01-01');
  });
});
