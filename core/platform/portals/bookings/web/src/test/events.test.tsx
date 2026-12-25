import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { EventPage } from '../api.ts';
import { eventSchema } from '../events/EventForm.tsx';
import { EventsPage } from '../events/EventsPage.tsx';
import { ruleText, SeriesSection } from '../events/SeriesSection.tsx';
import { API, click, dialog, event, from, here, list, M, open, pick, plan, press, record, row, series, type } from './fixtures.tsx';

const E = `${API}/events/e1`;
const at = (step: string) => `POST ${E}/${step}`;
const show = (e: EventPage = event(), routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') => open(EventsPage, 'events/e1', { [`GET ${E}`]: e, ...routes }, role);

describe('the list of events', () => {
  it('opens one, has a tab for each status, and starts a new one', async () => {
    open(EventsPage, 'events', { [`GET ${M}/events`]: list(record('e1', { title: 'Yoga', status: 'draft', startsAt: from(2) })) });
    fireEvent.click(await screen.findByText('Yoga'));
    expect(here()).toBe('/events/e1');
  });

  it('is empty in the beginning', async () => {
    open(EventsPage, 'events', { [`GET ${M}/events`]: list() });
    await press('Drafts', 'tab');
    expect(await screen.findByText('No events here.')).toBeInTheDocument();
    click('New event');
    expect(here()).toMatch(/^\/events\/new/);
  });
});

describe('the form of an event', () => {
  const fill = () => { type(/^Title/, 'Yoga'); type(/^Starts/, '2027-03-01T18:00'); };

  it('checks what does not fit', () => {
    const { errors } = checkForm(eventSchema, { ...plan(), title: '', start: '2027-03-01T18:00', minGuests: 11, price: '', picture: [], every: 'week', interval: 1, weekdays: [], until: '2027-03-01' });
    expect(errors).toMatchObject({ title: 'Give it a title.', minGuests: 'Not more than there are places.', price: 'Enter 0 when it is free.' });
    expect(errors.until).toBeUndefined();
    expect(checkForm(eventSchema, { ...plan(), picture: [], every: 'week', interval: 1, weekdays: [], until: '2027-02-28' }).errors).toEqual({ until: 'Use a day after the first one.' });
  });

  it('makes a draft', async () => {
    const { api } = open(EventsPage, 'events/new', { [`POST ${API}/events`]: event({ status: 'draft' }), [`GET ${E}`]: event({ status: 'draft' }) });
    fill();
    await pick(/^Led by/, 'Ben');
    await pick(/^Room/, 'Studio');
    type(/^Link to join online/, 'https://meet.example.com/1');
    expect(await screen.findByText('Only people whose booking is confirmed get it.')).toBeInTheDocument();
    click('Save event');
    await waitFor(() => expect(here()).toBe('/events/e1'));
    expect(api.to(`POST ${API}/events`)[0]!.body).toMatchObject({ title: 'Yoga', start: '2027-03-01T18:00', minutes: 60, leader: 'r1', room: 'r2', seats: 10, price: 0, image: '', public: true });
    expect(api.to(`POST ${API}/events`)[0]!.body).not.toHaveProperty('every');
  });

  it('makes one that repeats on some days of the week', async () => {
    const { api } = open(EventsPage, 'events/new', { [`POST ${API}/series`]: series() });
    fill();
    await pick(/^Repeats/, 'Every week');
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Friday' }));
    type(/^Every how many weeks/, '2');
    type(/^Last day/, '2027-06-30');
    click('Save event');
    await waitFor(() => expect(here()).toBe('/series/x1'));
    expect(api.to(`POST ${API}/series`)[0]!.body).toMatchObject({ rule: { every: 'week', interval: 2, weekdays: ['fri'], until: '2027-06-30' }, plan: { title: 'Yoga' }, publish: false });
  });

  it('asks for no weekdays when it repeats each month', async () => {
    const { api } = open(EventsPage, 'events/new', { [`POST ${API}/series`]: series() });
    fill();
    await pick(/^Repeats/, 'Every month');
    expect(screen.queryByRole('checkbox', { name: 'Friday' })).toBeNull();
    click('Save event');
    await waitFor(() => expect(api.to(`POST ${API}/series`)[0]?.body).toMatchObject({ rule: { every: 'month', interval: 1, weekdays: [] } }));
  });

  it('can be left', () => {
    open(EventsPage, 'events/new');
    click('Cancel');
    expect(here()).toBe('/events');
  });
});

describe('changing an event', () => {
  const edit = (e: EventPage, routes: Record<string, unknown> = {}) => open(EventsPage, 'events/e1/edit', { [`GET ${E}`]: e, [`PUT ${E}`]: e, ...routes });
  const booked = (...status: string[]) => status.map((s, i) => ({ ...row({ id: `b${i}`, status: s }), email: 'ida@example.com', phone: '', price: 15, people: [], waitTeam: false }));

  it('keeps the picture and asks before people are told of a new time', async () => {
    const { api } = edit(event({ image: { id: 'f1', name: 'yoga.png', mime: 'image/png', size: 10 } }, { bookings: booked('confirmed', 'confirmed', 'cancelled'), plan: plan({ image: 'f1' }) }));
    expect(await screen.findByDisplayValue('Yoga')).toBeInTheDocument();
    type(/^Starts/, '2027-03-02T18:00');
    click('Save changes');
    let ask = await dialog();
    expect(ask.getByText('2 bookings move with it. They get a message now.')).toBeInTheDocument();
    fireEvent.click(ask.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`PUT ${E}`)).toHaveLength(0);
    await press('Save changes');
    ask = await dialog();
    fireEvent.click(ask.getByRole('button', { name: 'Save and tell them' }));
    await waitFor(() => expect(here()).toBe('/events/e1'));
    expect(api.to(`PUT ${E}`)[0]!.body).toMatchObject({ version: 2, plan: { start: '2027-03-02T18:00', image: 'f1' } });
  });

  it('counts one booking as one', async () => {
    edit(event({}, { bookings: booked('confirmed') }));
    await screen.findByDisplayValue('Yoga');
    type(/^How long/, '90');
    click('Save changes');
    expect((await dialog()).getByText(/^1 booking moves with it/)).toBeInTheDocument();
  });

  it('saves other changes at once', async () => {
    const { api } = edit(event());
    await screen.findByDisplayValue('Yoga');
    type(/^Title/, 'Yoga for all');
    click('Save changes');
    expect(await screen.findByText('The event is saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${E}`)[0]!.body).toMatchObject({ plan: { title: 'Yoga for all' } });
  });

  it('can be left, and says when it cannot be read', async () => {
    const { unmount } = edit(event());
    await press('Cancel');
    expect(here()).toBe('/events/e1');
    unmount();
    edit({ status: 404, body: { error: 'No such event.' } } as unknown as EventPage);
    expect(await screen.findByText('No such event.')).toBeInTheDocument();
  });
});

describe('one event', () => {
  const people = [
    { ...row({ id: 'b1', name: 'Ida Moe', attended: 1 }), email: 'ida@example.com', phone: '', price: 15, people: [], waitTeam: false }, { ...row({ id: 'b2', name: 'Olaf', guests: 2 }), email: 'olaf@example.com', phone: '+47 1', price: 0, people: [], waitTeam: false },
  ];
  const waitlist = [
    { id: 'w1', name: 'Zoe', email: 'zoe@example.com', guests: 1, ticketType: '', status: 'offered', offeredUntil: from(5) }, { id: 'w2', name: 'Max', email: 'max@example.com', guests: 2, ticketType: '', status: 'waiting', offeredUntil: '' },
    { id: 'w3', name: 'Tom', email: 'tom@example.com', guests: 1, ticketType: '', status: 'left', offeredUntil: '' },
  ];

  it('shows who comes and who waits', async () => {
    const { api } = show(event({}, { bookings: people, waitlist }), { [`POST ${API}/waitlist/w2/leave`]: {} });
    expect(await screen.findByText(/1 came/)).toBeInTheDocument();
    click(/^Waiting list/, 'tab');
    expect(await screen.findByText(/offered until/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Take off' })).toHaveLength(2);
    api.set(`GET ${E}`, event({}, { waitlist: [] }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Take off' })[1]!);
    expect(await screen.findByText('Nobody is waiting.')).toBeInTheDocument();
    expect(await screen.findByText('Max is off the list.')).toBeInTheDocument();
    click(/^Who booked/, 'tab');
    expect(await screen.findByText('Nobody has booked yet.')).toBeInTheDocument();
  });

  it('opens a booking, and the door', async () => {
    const { unmount } = show(event({}, { bookings: people }));
    await press('Olaf');
    expect(here()).toBe('/bookings/b2');
    unmount();
    show();
    await press('Check in');
    expect(here()).toBe('/check-in?event=e1');
  });

  it('tells all about itself', async () => {
    const { unmount } = show(event({ category: 'class', series: 'x1', image: { id: 'f1' } }, { plan: plan({ minGuests: 5 }) }));
    expect(await screen.findByText('3 more needed')).toBeInTheDocument();
    click('About', 'tab');
    expect(await screen.findByText('Bring a mat.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://bookings.example.com/p/acme/e/e1' })).toBeInTheDocument();
    click('See all dates');
    expect(here()).toBe('/series/x1');
    unmount();
    show(event({ status: 'cancelled', cancelReason: 'weather', cancelNote: 'Storm' }, { plan: plan({ description: '', public: false }) }));
    await press('About', 'tab');
    expect(await screen.findByText(/Storm$/)).toBeInTheDocument();
  });

  it('a cancelled one without words for it', async () => {
    show(event({ status: 'cancelled' }));
    await press('About', 'tab');
    expect(await screen.findByText('Interested')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open it again' })).toBeInTheDocument();
  });

  it('is opened for booking', async () => {
    show(event({ status: 'draft' }), { [at('publish')]: event() });
    await press('Open for booking');
    expect(await screen.findByText('It is open for booking.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open for booking' })).toBeNull();
    click('Change');
    expect(here()).toBe('/events/e1/edit');
  });

  it('is closed after asking, once it began', async () => {
    const begun = { startsAt: from(-1) };
    const { api } = show(event(begun), { [at('complete')]: event({ ...begun, status: 'completed' }) });
    await press('Close');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(at('complete'))).toHaveLength(0);
    click('Close');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Close' }));
    expect(await screen.findByText('The event is closed.')).toBeInTheDocument();
  });

  it('is copied to another day', async () => {
    const { api } = show(event(), { [at('copy')]: { ...event(), record: record('e9', {}) }, [`GET ${API}/events/e9`]: event() });
    await press('Copy');
    fireEvent.change((await dialog()).getByLabelText(/^The new one starts/), { target: { value: '2027-04-01T18:00' } });
    fireEvent.click((await dialog()).getByRole('button', { name: 'Copy' }));
    await waitFor(() => expect(here()).toBe('/events/e9'));
    expect(api.to(at('copy'))[0]!.body).toEqual({ start: '2027-04-01T18:00' });
  });

  it('writes one message to everybody who booked, and keeps what was sent', async () => {
    const said = [{ at: from(-2), by: 'asha@acme.com', text: 'Bring a mat.', to: 1 }, { at: from(-1), by: 'ben@acme.com', text: 'We start late.', to: 2 }];
    const booked = [{ ...row({ id: 'b2', status: 'confirmed' }), email: 'ida@example.com', phone: '', price: 15, people: [], waitTeam: false }];
    const { api, unmount } = show(event({}, { bookings: booked }), { [at('say')]: event({}, { bookings: booked, said }) }, 'member');
    await press('Write to everybody');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Write a message.')).toBeInTheDocument();
    fireEvent.change((await dialog()).getByLabelText(/^Message/), { target: { value: 'We start late.' } });
    fireEvent.click((await dialog()).getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('The message is on its way.')).toBeInTheDocument();
    expect(api.to(at('say'))[0]!.body).toEqual({ text: 'We start late.' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    click(/^Messages/, 'tab');
    expect(await screen.findByText(/ben@acme\.com · 2 bookings$/)).toBeInTheDocument();
    expect(screen.getByText(/asha@acme\.com · 1 booking$/)).toBeInTheDocument();
    click('Write to everybody');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    unmount();
    // Nobody comes: there is nobody to write to.
    show(event({}, { bookings: [{ ...booked[0]!, status: 'cancelled' }] }));
    expect(await screen.findByRole('button', { name: 'Copy' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Write to everybody' })).toBeNull();
  });

  it('is called off by owners with a reason, and members cannot', async () => {
    const { api, unmount } = show(event(), { [at('cancel')]: event({ status: 'cancelled' }) });
    await press('Call off');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Call it off' }));
    expect(await screen.findByText('Choose a reason.')).toBeInTheDocument();
    fireEvent.mouseDown((await dialog()).getByRole('combobox', { name: /^Reason/ }));
    fireEvent.click(within(await screen.findByRole('listbox')).getAllByRole('option')[0]!);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Call it off' }));
    await waitFor(() => expect(api.to(at('cancel'))).toHaveLength(1));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Call off' })).toBeNull());
    unmount();
    show(event(), {}, 'member');
    expect(await screen.findByRole('button', { name: 'Copy' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Call off' })).toBeNull();
  });

  it('dialogs close without doing anything', async () => {
    show();
    for (const name of ['Copy', 'Call off']) {
      await press(name);
      fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    }
  });

  it('says when it cannot be read', async () => {
    show({ status: 404, body: { error: 'No such event.' } } as unknown as EventPage);
    expect(await screen.findByText('No such event.')).toBeInTheDocument();
  });
});

describe('repeating events', () => {
  const X = `${API}/series/x1`;
  const one = (s: unknown = series(), routes: Record<string, unknown> = {}) => open(SeriesSection, 'series/x1', { [`GET ${X}`]: s, ...routes });

  it('are told in words', () => {
    const label = (d: string) => d.toUpperCase();
    expect(ruleText({ every: 'week', interval: 2, weekdays: ['mon', 'fri'], until: '2027-12-31' }, label)).toMatch(/^Every 2 weeks on MON, FRI until Friday, .*2027$/);
    expect(ruleText({ every: 'day', interval: 1, weekdays: [], until: '' }, label)).toBe('Every day');
  });

  it('are listed, and a new one is made with the form of an event', async () => {
    open(SeriesSection, 'series', { [`GET ${M}/series`]: list(record('x1', { title: 'Yoga', active: true })) });
    fireEvent.click(await screen.findByText('Yoga'));
    expect(here()).toBe('/series/x1');
  });

  it('starts at the form', async () => {
    open(SeriesSection, 'series', { [`GET ${M}/series`]: list() });
    expect(await screen.findByText('No event repeats yet.')).toBeInTheDocument();
    click('New event that repeats');
    expect(here()).toBe('/events/new');
  });

  it('show the dates to come and those that did not fit', async () => {
    one(series({ skipped: ['2027-03-08: Ben is busy.'] }));
    expect(await screen.findByText(/^Every week on Mon/)).toBeInTheDocument();
    expect(screen.getByText('2027-03-08: Ben is busy.')).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('list', { name: 'Dates to come' })).getByRole('button'));
    expect(here()).toBe('/events/e1');
  });

  it('end after asking', async () => {
    const { api } = one(series(), { [`POST ${X}/stop`]: {} });
    await press('End it');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${X}/stop`)).toHaveLength(0);
    api.set(`GET ${X}`, series({ record: record('x1', { title: 'Yoga', active: false, made: 8 }) }));
    click('End it');
    fireEvent.click((await dialog()).getByRole('button', { name: 'End it' }));
    expect(await screen.findByText('Ended')).toBeInTheDocument();
  });

  it('stay when ending them fails', async () => {
    one(series(), { [`POST ${X}/stop`]: { status: 500, body: { error: 'Broken.' } } });
    await press('End it');
    fireEvent.click((await dialog()).getByRole('button', { name: 'End it' }));
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    expect(screen.getByText('Goes on')).toBeInTheDocument();
  });

  it('change together', async () => {
    const { api } = one(series(), { [`PUT ${X}`]: { changed: 7 } });
    await press('Change all dates');
    await press('Cancel');
    await press('Change all dates');
    expect(await screen.findByDisplayValue('Yoga')).toBeInTheDocument();
    type(/^Title/, 'Morning yoga');
    click('Change all dates');
    expect(await screen.findByText('Changed: 7')).toBeInTheDocument();
    expect(api.to(`PUT ${X}`)[0]!.body).toMatchObject({ title: 'Morning yoga', seats: 10 });
  });

  it('say when they cannot be read', async () => {
    one({ status: 404, body: { error: 'No such rule.' } });
    expect(await screen.findByText('No such rule.')).toBeInTheDocument();
  });
});

describe('what an event costs', () => {
  const GET = `GET ${API}/events/e1`;

  it('shows how much the bookings do not pay for yet', async () => {
    open(EventsPage, 'events/e1', { [GET]: event({}, { plan: plan({ cost: 100 }), worth: 30 }) });
    await press('About', 'tab');
    expect(await screen.findByText('Not paid for by bookings yet')).toBeInTheDocument();
    expect(screen.getByText(/70/)).toBeInTheDocument();
  });

  it('may be left empty', async () => {
    const { api } = open(EventsPage, 'events/e1/edit', { [GET]: event({}, { plan: plan({ cost: 100 }) }), [`PUT ${API}/events/e1`]: event() });
    fireEvent.change(await screen.findByLabelText(/^What it costs you/), { target: { value: '' } });
    fireEvent.submit(screen.getByLabelText(/^What it costs you/).closest('form')!);
    await waitFor(() => expect(api.to(`PUT ${API}/events/e1`)[0]?.body).toMatchObject({ plan: { cost: 0, price: 15 } }));
  });
});
