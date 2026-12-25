import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { TicketType } from '../api.ts';
import { BookingsPage } from '../bookings/BookingsPage.tsx';
import { CheckIn } from '../CheckIn.tsx';
import { EventsPage } from '../events/EventsPage.tsx';
import type { TicketKind } from '../public/page.ts';
import { API, booking, click, dialog, event, from, here, open, pick, plan, press, row, series, today, type } from './fixtures.tsx';
import { card, eventFacts, events, GET, here as there, mine, POST, prove, service, visit } from './visit.tsx';

const E = `${API}/events/e1`;
const regular: TicketType = { id: 't1', name: 'Regular', note: '', price: 15, seats: 8, on: true };
const vip: TicketType = { id: 't2', name: 'VIP', note: 'Front row', price: 50, seats: 2, on: false };
const typed = event({}, {
  plan: plan({ types: [regular, vip] }), sold: { t1: 3 }, bookings: [{ ...row({ id: 'b1', ticketType: 'Regular' }), email: 'ida@example.com', phone: '', price: 15, people: [], waitTeam: false }],
  waitlist: [{ id: 'w1', name: 'Max', email: 'max@example.com', guests: 1, ticketType: 'VIP', status: 'waiting', offeredUntil: '' }],
});
const who = () => { type(/^Name/, 'Ida Moe'); type(/^Email/, 'ida@example.com'); };

describe('kinds of tickets, for the team', () => {
  it('are written down with an event, and one may be faulty', async () => {
    const { api } = open(EventsPage, 'events/e1/edit', { [`GET ${E}`]: event(), [`PUT ${E}`]: event() });
    expect(await screen.findByLabelText(/^Price per person/)).toBeInTheDocument();
    click('Add a ticket');
    expect(screen.queryByLabelText(/^Price per person/)).toBeNull();
    click('Save changes');
    expect(await screen.findByText('Give it a name.')).toBeInTheDocument();
    type(/^Name of the ticket/, 'VIP');
    type(/^Price/, '50');
    type(/^How many/, '2');
    type(/^What is in it/, 'Front row');
    click('On sale', 'switch');
    click('Save changes');
    await waitFor(() => expect(here()).toBe('/events/e1'));
    expect(api.to(`PUT ${E}`)[0]!.body).toMatchObject({ plan: { price: 15, types: [{ id: '', name: 'VIP', note: 'Front row', price: 50, seats: 2, on: false }] } });
  });

  it('keep their ids, and show how many are booked', async () => {
    const { api, unmount } = open(EventsPage, 'events/e1/edit', { [`GET ${E}`]: typed, [`PUT ${E}`]: typed });
    expect(await screen.findByDisplayValue('Regular')).toBeInTheDocument();
    click('Save changes');
    await waitFor(() => expect(api.to(`PUT ${E}`)[0]?.body).toMatchObject({ plan: { types: [regular, vip] } }));
    unmount();
    open(EventsPage, 'events/e1', { [`GET ${E}`]: typed });
    expect(await screen.findByText(/BK-1 · 1 person · Regular/)).toBeInTheDocument();
    expect(screen.getByText('The lowest one')).toBeInTheDocument();
    click(/^Waiting list/, 'tab');
    expect(await screen.findByText(/1 person · VIP · max/)).toBeInTheDocument();
    click(/^Tickets/, 'tab');
    expect(await screen.findByText(/3 of 8/)).toBeInTheDocument();
    expect(screen.getByText(/0 of 2/)).toBeInTheDocument();
    expect(screen.getByText('Off')).toBeInTheDocument();
  });

  it('are chosen when the team books and moves', async () => {
    const other = event({}, { plan: plan({ types: [regular, vip] }) });
    const { api, unmount } = open(BookingsPage, 'bookings/new', { [`GET ${E}`]: other, [`POST ${API}/book`]: booking({ ticketType: 'VIP' }), [`GET ${API}/bookings/b1`]: booking({ ticketType: 'VIP' }) });
    fireEvent.click(await screen.findByRole('radio', { name: 'A place at an event' }));
    await pick(/^Event/, 'Yoga');
    await screen.findByRole('combobox', { name: /^Ticket/ });
    expect(api.to(`POST ${API}/quote`)).toHaveLength(0);
    await pick(/^Ticket/, /^VIP/);
    expect(await screen.findByText(/^Price: /)).toBeInTheDocument();
    who();
    click('Book');
    await waitFor(() => expect(here()).toBe('/bookings/b1'));
    expect(api.to(`POST ${API}/book`)[0]!.body).toMatchObject({ event: 'e1', ticketType: 't2' });
    expect(api.to(`POST ${API}/book`)[0]!.body).not.toHaveProperty('minutes');
    expect(await screen.findByText('VIP')).toBeInTheDocument();
    unmount();

    const move = `POST ${API}/bookings/b1/move`;
    const moves = open(BookingsPage, 'bookings/b1', { [`GET ${API}/bookings/b1`]: booking({ event: 'e3', service: undefined }), [`GET ${E}`]: other, [move]: booking() });
    await press('Move');
    await pick(/^To this event/, 'Yoga');
    await pick(/^Ticket/, /^Regular/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(moves.api.to(move)[0]?.body).toMatchObject({ event: 'e1', ticketType: 't1' }));
  });

  it('are named at the door', async () => {
    const ida = { booking: 'b1', number: 'BK-1', what: 'Yoga', ticketType: 'VIP', name: 'Ida Moe', came: 1, of: 1, startsAt: from(0), timeZone: 'UTC', unpaid: 0 };
    open(CheckIn, 'check-in', { [`GET ${API}/today`]: today(), [`POST ${API}/check-in`]: ida });
    for (const n of [1, 2]) {
      type('Code on the ticket', `AA${n}`);
      click('Check');
      await waitFor(() => expect(screen.getByLabelText('Code on the ticket')).toHaveValue(''));
    }
    expect(screen.getByRole('status')).toHaveTextContent(/Yoga \(VIP\)/);
    expect(await screen.findByText('Went in, Yoga, VIP')).toBeInTheDocument();
  });
});

describe('kinds of tickets, for visitors', () => {
  const kinds: TicketKind[] = [{ id: 't0', name: 'Early bird', note: '', price: 10, left: 0 }, { id: 't1', name: 'Regular', note: '', price: 15, left: 4 }, { id: 't2', name: 'VIP', note: 'Front row', price: 50, left: 1 }];
  const page = (types = kinds) => ({ [GET('/events/e1')]: eventFacts({ types, price: 10 }) });

  it('have their own price and places, the first one with room is chosen', async () => {
    const { api } = visit('/e/e1', { ...page(), [POST('/book')]: { ...mine(), key: 'key1' }, [GET('/my')]: mine({ ticketType: 'VIP' }) });
    expect(await screen.findByRole('button', { name: /^Regular/ })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByText(/from .*10/)).toBeInTheDocument();
    click(/^VIP/);
    expect(screen.getByRole('button', { name: /^VIP.*1 left.*Front row/ })).toHaveAttribute('aria-pressed', 'true');
    await pick('How many people?', '2 people');
    expect(await screen.findByText(/^There is only room for 1 person\./)).toBeInTheDocument();
    await pick('How many people?', '1 person');
    await prove();
    await screen.findByLabelText(/^Your name/);
    type(/^Your name/, 'Ida Moe');
    click('I accept these rules', 'checkbox');
    click('Book');
    await waitFor(() => expect(there()).toBe('/my#key1'));
    expect(api.to(POST('/book'))[0]!.body).toMatchObject({ event: 'e1', ticketType: 't2', guests: 1 });
    expect(await screen.findByText('VIP')).toBeInTheDocument();
  });

  it('have a waiting list each', async () => {
    const { api } = visit('/e/e1', { ...page(kinds.slice(0, 1)), [POST('/wait')]: { place: 1 } });
    expect(await screen.findByText(/^There are no Early bird tickets left\./)).toBeInTheDocument();
    await prove();
    await screen.findByLabelText(/^Your name/);
    type(/^Your name/, 'Ida Moe');
    click('Put me on the list');
    expect(await screen.findByText(/^You are number 1/)).toBeInTheDocument();
    expect(api.to(POST('/wait'))[0]!.body).toMatchObject({ ticketType: 't0' });
  });

  it('come with an offer', async () => {
    const offer = { event: 'e1', name: 'Zoe', phone: '', guests: 1, ticketType: 't2', until: from(5) };
    const { api } = visit('/e/e1#offer1', { ...page(), [GET('/offer')]: offer, [POST('/book')]: { ...mine(), key: 'key1' }, [GET('/my')]: mine() });
    expect(await screen.findByText(/^We keep 1 person \(VIP\) for you until/)).toBeInTheDocument();
    click('I accept these rules', 'checkbox');
    click('Book');
    await waitFor(() => expect(api.to(POST('/book'))[0]?.body).toMatchObject({ ticketType: 't2', offer: 'offer1' }));
  });
});

describe('a service booked by the hour', () => {
  const hall = service({ name: 'Hall', lengths: [60, 90, 120], price: 30 });

  it('lets a visitor choose how long', async () => {
    const { api } = visit('/s/s1', { [POST('/book')]: { ...mine(), key: 'key1' }, [GET('/my')]: mine() }, { services: [hall] });
    expect(await screen.findByText(/^1 h to 2 h · .*30.* an hour$/)).toBeInTheDocument();
    const minutes = () => api.to(GET('/slots')).at(-1)!.query.get('minutes');
    await waitFor(() => expect(minutes()).toBe('60'));
    await press(/^09:00/);
    await pick('How long?', '1 h 30 min');
    await waitFor(() => expect(minutes()).toBe('90'));
    expect(screen.queryByText(/^You chose/)).toBeNull();
    await press(/^09:00/);
    expect(await screen.findByText(/^You chose/)).toHaveTextContent(/ for 1 h 30 min\.$/);
    await prove();
    await waitFor(() => expect(api.to(POST('/quote'))[0]?.body).toMatchObject({ service: 's1', minutes: 90 }));
  });

  it('tells what it costs in a list', async () => {
    visit('', { [GET('/events')]: events(card({ price: 15, types: [{ id: 't1', name: 'Regular', note: '', price: 15, left: 4 }] })) }, {
      services: [service({ id: 'a', name: 'Court', lengths: [45], duration: 45, price: 10, perPerson: true }), service({ id: 'b', name: 'Garden', price: 0 })],
    });
    expect(await screen.findByText(/^45 min · .*10.* an hour per person$/)).toBeInTheDocument();
    expect(screen.getByText('1 h · Free')).toBeInTheDocument();
    expect(await screen.findByRole('list', { name: 'Events' })).not.toHaveTextContent('from');
  });

  it('lets the team choose too', async () => {
    const { api } = open(BookingsPage, 'bookings/new', { [`GET ${API}/services/s1/lengths`]: { lengths: [60, 90] }, [`POST ${API}/book`]: booking(), [`GET ${API}/bookings/b1`]: booking() });
    await pick(/^Service/, 'Haircut');
    await pick(/^How long/, '1 h 30 min');
    await waitFor(() => expect(api.to(`GET ${API}/services/s1/slots`).at(-1)!.query.get('minutes')).toBe('90'));
    await press(/^09:00/);
    who();
    click('Book');
    await waitFor(() => expect(here()).toBe('/bookings/b1'));
    expect(api.to(`POST ${API}/book`)[0]!.body).toMatchObject({ service: 's1', minutes: 90 });
    await press('Move');
    await waitFor(() => expect(api.to(`GET ${API}/services/s1/slots`).at(-1)!.query.get('minutes')).toBe('60'));
    expect(within(await screen.findByRole('dialog')).getByText('Choose a time')).toBeInTheDocument();
  });
});

describe('who finds an event, and closing it', () => {
  it('has a name in its link and is only for people who have it', async () => {
    const { api, unmount } = open(EventsPage, 'events/e1/edit', { [`GET ${E}`]: event(), [`PUT ${E}`]: event() });
    await screen.findByLabelText(/^Name in the link/);
    type(/^Name in the link/, 'Launch Party');
    click('Save changes');
    expect(await screen.findByText(/^Use 3 to 60 small letters/)).toBeInTheDocument();
    type(/^Name in the link/, 'launch-party');
    click(/^Only for people with the link/, 'switch');
    click('Save changes');
    await waitFor(() => expect(api.to(`PUT ${E}`)[0]?.body).toMatchObject({ plan: { unlisted: true, linkName: 'launch-party' } }));
    unmount();
    open(EventsPage, 'events/e1', { [`GET ${E}`]: event({}, { plan: plan({ unlisted: true }) }) });
    await press('About', 'tab');
    expect(await screen.findByText('Only people with the link')).toBeInTheDocument();
  });

  it('asks for neither when it is not on the page, and for no name when it repeats', async () => {
    const { api } = open(EventsPage, 'events/new', { [`POST ${API}/series`]: series() });
    await screen.findByLabelText(/^Name in the link/);
    type(/^Name in the link/, 'launch-party');
    await pick(/^Repeats/, 'Every day');
    await waitFor(() => expect(screen.queryByLabelText(/^Name in the link/)).toBeNull());
    click('On the booking page', 'switch');
    await waitFor(() => expect(screen.queryByRole('switch', { name: /^Only for people/ })).toBeNull());
    type(/^Title/, 'Yoga');
    type(/^Starts/, '2027-03-01T18:00');
    click('Save event');
    await waitFor(() => expect(api.to(`POST ${API}/series`)[0]?.body).toMatchObject({ plan: { linkName: '', public: false } }));
  });

  it('stops new bookings and takes them again', async () => {
    open(EventsPage, 'events/e1', { [`GET ${E}`]: event(), [`POST ${E}/close-booking`]: event({ closed: true }), [`POST ${E}/open-booking`]: event() });
    await press('Stop booking');
    expect(await screen.findByText('Booking is closed')).toBeInTheDocument();
    click('Take bookings again');
    expect(await screen.findByRole('button', { name: 'Stop booking' })).toBeInTheDocument();
    expect(screen.queryByText('Booking is closed')).toBeNull();
  });
});
