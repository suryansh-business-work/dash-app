import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Meeting, MeetingAsk, MeetingNotes } from '../api.ts';
import { BookingsPage } from '../bookings/BookingsPage.tsx';
import { MeetingsSection } from '../meetings/Meetings.tsx';
import { API, booking, click, dialog, from, here, open, pick, press } from './fixtures.tsx';

const MEET = 'https://meet.google.com/abc-defg-hij';
const OF = `${API}/bookings/b1/meetings`;
const about = { module: 'bookings' as const, id: 'b1', label: 'BK-1 Haircut' };
const meeting = (change: Partial<Meeting> = {}): Meeting => ({ id: 'm1', title: 'First talk', status: 'completed', startsAt: from(-2), use: 'sales', about, hasNotes: true, openItems: 1, url: 'https://ai.example.com/m1', ...change });
const ask = (change: Partial<MeetingAsk> = {}): MeetingAsk => ({ id: 'a1', title: 'Asked', startsAt: '', use: 'general', state: 'sent', error: '', by: 'asha@acme.com', about, ...change });
const notes: MeetingNotes = {
  summary: 'They want a short cut.', decisions: ['Book again'], followUps: ['Send prices'], blockers: [], reviewedBy: 'asha@acme.com',
  actionItems: [{ text: 'Call them', owner: 'Ben', due: '', done: false, tickedBy: '' }, { text: 'Write it down', owner: '', due: '', done: true, tickedBy: 'asha@acme.com' }],
};

describe('the note taker of a booking', () => {
  const show = async (b: ReturnType<typeof booking>, all: object = { items: [], requests: [] }) => {
    const view = open(BookingsPage, 'bookings/b1', { [`GET ${API}/bookings/b1`]: b, [`GET ${OF}`]: all, [`POST ${OF}`]: {} });
    await press('Note taker', 'tab');
    return view;
  };

  it('is sent to its Google Meet once everyone was told', async () => {
    const { api } = await show(booking({}, { link: MEET }));
    expect(await screen.findByText('The note taker was at no meeting yet.')).toBeInTheDocument();
    click('Send the note taker');
    const form = await dialog();
    fireEvent.click(form.getByRole('button', { name: 'Send' }));
    expect(await form.findByText('Tick this when everyone was told.')).toBeInTheDocument();
    await pick('Kind of meeting', 'Support');
    fireEvent.click(form.getByRole('checkbox'));
    api.set(`GET ${OF}`, { items: [], requests: [ask(), ask({ id: 'a2', title: 'Earlier', state: 'refused', error: 'It is full.' })] });
    fireEvent.click(form.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Waiting for an answer')).toBeInTheDocument();
    expect(screen.getByText(/It is full\.$/)).toBeInTheDocument();
    expect(api.to(`POST ${OF}`)[0]!.body).toEqual({ use: 'support', language: '', consent: true });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('needs a Meet link, and a booking that is ahead', async () => {
    const { unmount } = await show(booking({}, { link: 'https://zoom.example.com/1' }));
    expect(await screen.findByText(/^The note taker joins Google Meet\./)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send the note taker' })).toBeNull();
    unmount();
    await show(booking({ status: 'cancelled' }, { link: MEET }));
    await screen.findByText('The note taker was at no meeting yet.');
    expect(screen.queryByRole('button', { name: 'Send the note taker' })).toBeNull();
    expect(screen.queryByText(/^The note taker joins Google Meet\./)).toBeNull();
  });
});

describe('what a booking of the partner shows', () => {
  it('says who booked, the fee in the price and the meetings', async () => {
    open(BookingsPage, 'bookings/b1', { [`GET ${API}/bookings/b1`]: booking({ price: 45 }, { fee: 5, partner: 'Travel app' }), [`GET ${OF}`]: { items: [meeting()], requests: [] } });
    expect(await screen.findByText('Travel app')).toBeInTheDocument();
    click('Money', 'tab');
    expect(await screen.findByText('Cleaning fee in it')).toBeInTheDocument();
    click('Note taker', 'tab');
    expect(await screen.findByText('First talk')).toBeInTheDocument();
  });
});

describe('the page of all meetings', () => {
  const show = (page: unknown) => open(MeetingsSection, 'notetaker', {
    [`GET ${API}/meetings`]: { items: [meeting(), meeting({ id: 'm2', title: 'Odd', status: 'unheard-of', openItems: 0, about: { module: 'events', id: 'e1', label: 'Yoga' } })], requests: [] },
    [`GET ${API}/meetings/m1`]: page, [`POST ${API}/meetings/m1/actions/0`]: {}, [`POST ${API}/meetings/m1/actions/1`]: {},
  });

  it('shows the notes, and ticks what is done', async () => {
    const { api } = show({ meeting: meeting(), notes });
    expect(await screen.findByText(/Sales · 1 to do$/)).toBeInTheDocument();
    expect(screen.getByText('unheard-of')).toBeInTheDocument();
    click('Notes of First talk');
    const drawer = await dialog();
    expect(await drawer.findByText('They want a short cut.')).toBeInTheDocument();
    expect(within(drawer.getByRole('list', { name: 'Decisions' })).getByText('Book again')).toBeInTheDocument();
    expect(drawer.queryByText('Blockers')).toBeNull();
    fireEvent.click(drawer.getByRole('checkbox', { name: 'Call them · Ben' }));
    await waitFor(() => expect(api.to(`POST ${API}/meetings/m1/actions/0`)[0]?.body).toEqual({ text: 'Call them', done: true }));
    await waitFor(() => expect(api.to(`GET ${API}/meetings`).length).toBeGreaterThan(1));
    fireEvent.click(drawer.getByRole('checkbox', { name: 'Write it down' }));
    await waitFor(() => expect(api.to(`POST ${API}/meetings/m1/actions/1`)[0]?.body).toEqual({ text: 'Write it down', done: false }));
    expect(drawer.getByRole('link', { name: 'Open the whole meeting' })).toHaveAttribute('href', 'https://ai.example.com/m1');
    fireEvent.click(drawer.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('says when there are no notes yet, or nothing to do', async () => {
    const { api, unmount } = show({ meeting: meeting(), notes: null });
    await press('Notes of First talk');
    expect(await screen.findByText(/^There are no notes yet\./)).toBeInTheDocument();
    unmount();
    expect(api.to(`GET ${API}/meetings/m1`)).toHaveLength(1);
    show({ meeting: meeting(), notes: { ...notes, actionItems: [] } });
    await press('Notes of First talk');
    await screen.findByText('They want a short cut.');
    expect(screen.queryByText('Action items')).toBeNull();
  });

  it('leads to the booking or the event', async () => {
    show({});
    await press('Yoga');
    expect(here()).toBe('/events/e1');
    click('BK-1 Haircut');
    expect(here()).toBe('/bookings/b1');
  });
});
