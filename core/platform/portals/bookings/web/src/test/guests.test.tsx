/** The people a booking brings along: their addresses, and the invite they open. */
import { downloadBlob } from '@dashapp/platform-ui';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { BookingsPage } from '../bookings/BookingsPage.tsx';
import type { Invite } from '../public/page.ts';
import { API, booking, click, dialog, from, open, pick, press, type } from './fixtures.tsx';
import { eventFacts, GET, here, mine, POST, prove, visit } from './visit.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...await original<object>(), downloadBlob: vi.fn() }));

const invite = (change: Partial<Invite> = {}): Invite => ({
  what: 'Yoga', by: 'Ida Moe', startsAt: from(48), endsAt: from(49), timeZone: 'UTC', status: 'confirmed', place: { name: 'Harbour', address: '', city: 'Bergen', map: '', directions: 'Second door.' }, with: 'Ben',
  prepare: 'Bring a mat.', link: 'https://meet.example.com/1', ticket: { name: 'Bo', code: 'CCCC2222DDDD3333', qr: ['10', '01'] }, ...change,
});

describe('guests of a booking', () => {
  it('are invited while booking', async () => {
    const { api } = visit('/e/e1', { [GET('/events/e1')]: eventFacts(), [POST('/book')]: { ...mine(), key: 'key1' }, [GET('/my')]: mine() });
    await pick('How many people?', '3 people');
    await prove();
    type(await screen.findByLabelText(/^Your name/).then(() => /^Your name/), 'Ida Moe');
    expect(screen.getByText(/at most 2\. They get the invite once/)).toBeInTheDocument();
    type('Guests to invite', 'bo@example.com, cy@example.com\n');
    click('I accept these rules', 'checkbox');
    click('Book');
    await waitFor(() => expect(here()).toBe('/my#key1'));
    expect(api.to(POST('/book'))[0]!.body).toMatchObject({ guests: 3, invites: ['bo@example.com', 'cy@example.com'] });
  });

  it('are changed later', async () => {
    const { api } = visit('/my#key1', { [GET('/my')]: mine({ invites: ['bo@example.com'], invitesMost: 10 }), [POST('/my/invites')]: mine({ invitesMost: 10 }) });
    expect(await screen.findByLabelText('Guests to invite')).toHaveValue('bo@example.com');
    type('Guests to invite', 'cy@example.com');
    click('Save the guests');
    expect(await screen.findByText('Your guests are saved.')).toBeInTheDocument();
    expect(api.to(POST('/my/invites'))[0]!.body).toEqual({ invites: ['cy@example.com'] });
  });

  it('are seen and changed by the team', async () => {
    const B = `${API}/bookings/b1`;
    const { api } = open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: booking({}, { invites: ['bo@example.com'] }), [`PUT ${B}`]: booking() });
    expect(await screen.findByText('bo@example.com')).toBeInTheDocument();
    click('Change');
    const ask = await dialog();
    fireEvent.change(ask.getByLabelText('Guests to invite'), { target: { value: 'cy@example.com' } });
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${B}`)[0]?.body).toMatchObject({ invites: ['cy@example.com'] }));
  });

  it('are not asked for when nobody comes along', async () => {
    const B = `${API}/bookings/b1`;
    const { api } = open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: booking({}, { invitesMost: 0 }), [`PUT ${B}`]: booking() });
    await press('Change');
    const ask = await dialog();
    expect(ask.queryByLabelText('Guests to invite')).toBeNull();
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${B}`)[0]?.body).not.toHaveProperty('invites'));
  });
});

describe('the invite', () => {
  const show = (i: unknown, routes = {}) => visit('/invite#guest1', { [GET('/invite')]: i, ...routes });

  it('shows the visit and the own ticket', async () => {
    show(invite(), { [GET('/invite/calendar')]: new Response('ics') });
    expect(await screen.findByText('Ida Moe invites you.')).toBeInTheDocument();
    for (const text of ['Harbour', 'Second door.', 'Bring a mat.', 'CCCC 2222 DDDD 3333']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Your ticket' })).getByRole('img', { name: 'Your ticket' })).toBeInTheDocument();
    click('Add to my calendar');
    await waitFor(() => expect(downloadBlob).toHaveBeenCalledWith(expect.anything(), 'invite.ics'));
  });

  it('says when it is not sure yet or was called off', async () => {
    const less = { place: null, with: null, prepare: '', link: '', ticket: null };
    const { unmount } = show(invite({ status: 'pending', ...less }), { [GET('/invite/calendar')]: { status: 500, body: { error: 'Broken.' } } });
    expect(await screen.findByText('This is not confirmed yet.')).toBeInTheDocument();
    click('Add to my calendar');
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    unmount();
    show(invite({ status: 'cancelled', ticket: { name: 'Bo', code: 'CCCC2222', qr: null } }));
    expect(await screen.findByText('This was cancelled.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add to my calendar' })).toBeNull();
  });

  it('needs its link, and tries again after a failure', async () => {
    const { unmount } = visit('/invite');
    expect(await screen.findByText(/^Open the invite with the link/)).toBeInTheDocument();
    unmount();
    const { api } = show({ status: 404, body: { error: 'This link does not work any more.' } });
    expect(await screen.findByText('This link does not work any more.')).toBeInTheDocument();
    api.set(GET('/invite'), invite());
    click('Try again');
    expect(await screen.findByRole('heading', { name: 'Yoga' })).toBeInTheDocument();
  });
});
