import { dates } from '@dashapp/platform-ui';
import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { BookingsPage } from '../bookings/BookingsPage.tsx';
import { newBookingSchema } from '../bookings/NewBooking.tsx';
import { API, booking, click, dialog, from, here, list, M, open, pick, press, quote, record, slots, type } from './fixtures.tsx';

const B = `${API}/bookings/b1`;
const at = (step: string) => `POST ${B}/${step}`;
const show = (b = booking(), routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') => open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: b, ...routes }, role);

describe('the list of bookings', () => {
  it('opens one', async () => {
    open(BookingsPage, 'bookings', { [`GET ${M}/bookings`]: list(record('b1', { number: 'BK-1', name: 'Ida Moe', status: 'pending', startsAt: from(2) })) });
    fireEvent.click(await screen.findByText('Ida Moe'));
    expect(here()).toBe('/bookings/b1');
  });

  it('has a tab for those that wait, and starts a new one', async () => {
    open(BookingsPage, 'bookings', { [`GET ${M}/bookings`]: list() });
    await press('Waiting', 'tab');
    expect(await screen.findByText('No bookings here.')).toBeInTheDocument();
    click('New booking');
    expect(here()).toMatch(/^\/bookings\/new/);
  });
});

describe('booking for somebody', () => {
  const who = () => { type(/^Name/, 'Ida Moe'); type(/^Email/, 'ida@example.com'); };
  const event = async () => { click('A place at an event', 'radio'); await pick(/^Event/, 'Yoga'); };

  it('needs a service or an event, a time and who it is for', () => {
    const nothing = { kind: 'service', guests: '1', name: '', email: '' };
    expect(checkForm(newBookingSchema, nothing).errors).toMatchObject({ service: 'Choose a service.', start: 'Choose a time.', name: 'Who is it for?', email: 'The confirmation goes to this address.' });
    expect(checkForm(newBookingSchema, { ...nothing, kind: 'event' }).errors).toMatchObject({ event: 'Choose an event.' });
  });

  it('books a free time with the person they want', async () => {
    const { api } = open(BookingsPage, 'bookings/new', { [`POST ${API}/book`]: booking(), [`GET ${B}`]: booking() });
    await pick(/^Service/, 'Haircut');
    await pick(/^With/, 'Ben');
    await press(/^09:00/);
    expect(await screen.findByText(/^Price: /)).toBeInTheDocument();
    who();
    click('Book');
    await waitFor(() => expect(here()).toBe('/bookings/b1'));
    expect(api.to(`POST ${API}/book`)[0]!.body).toMatchObject({ service: 's1', start: '2027-03-01T09:00:00Z', with: 'r1', guests: 1, name: 'Ida Moe', email: 'ida@example.com', overlapOk: false });
    expect(await screen.findByText('BK-1 is booked. They get a message.')).toBeInTheDocument();
  });

  it('forgets the time when more people come, and asks for another', async () => {
    const { api } = open(BookingsPage, 'bookings/new');
    await pick(/^Service/, 'Haircut');
    await press(/^10:00/);
    expect(screen.getByRole('button', { name: /^10:00/ })).toHaveAttribute('aria-pressed', 'true');
    type(/^How many people/, '3');
    who();
    click('Book');
    expect(await screen.findByText('Choose a time.')).toBeInTheDocument();
    const guests = () => api.to(`GET ${API}/services/s1/slots`).at(-1)!.query.get('guests');
    expect(guests()).toBe('3');
    type(/^How many people/, '');
    await waitFor(() => expect(guests()).toBe('1'));
  });

  it('books an event, and asks first when they are busy then', async () => {
    const busy = { status: 409, body: { error: 'They are busy.', overlap: { what: 'Pilates' } } };
    const { api } = open(BookingsPage, 'bookings/new', {
      [`GET ${B}`]: booking(), [`POST ${API}/book`]: ({ body }: { body: { overlapOk: boolean } }) => (body.overlapOk ? booking() : busy), [`POST ${API}/quote`]: { status: 400, body: { error: 'No.', fields: { coupon: 'This code is not known.' } } },
    });
    await event();
    who();
    type('Coupon', 'TEN');
    expect(await screen.findByText('This code is not known.')).toBeInTheDocument();
    click('Book');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByText('They are busy.')).toBeInTheDocument();
    await press('Book');
    const ask = await dialog();
    expect(ask.getByText('They have Pilates at that time.')).toBeInTheDocument();
    fireEvent.click(ask.getByRole('button', { name: 'Book' }));
    await waitFor(() => expect(here()).toBe('/bookings/b1'));
    expect(api.to(`POST ${API}/book`).at(-1)!.body).toMatchObject({ event: 'e1', overlapOk: true });
  });

  it('says why it did not work, and goes back', async () => {
    open(BookingsPage, 'bookings/new', { [`POST ${API}/book`]: { status: 409, body: { error: 'This time was just taken.' } }, [`POST ${API}/quote`]: quote({ total: 0 }) });
    await event();
    expect(await screen.findByText('Nothing to pay')).toBeInTheDocument();
    who();
    click('Book');
    expect(await screen.findByText('This time was just taken.')).toBeInTheDocument();
    click('Back to the list');
    expect(here()).toBe('/bookings');
  });
});

describe('choosing a time', () => {
  const picker = async (answer: unknown) => {
    const view = open(BookingsPage, 'bookings/new', { [`GET ${API}/services/s1/slots`]: answer });
    await pick(/^Service/, 'Haircut');
    return view;
  };

  it('goes week by week and never into the past', async () => {
    const { api } = await picker(slots({ slots: [] }));
    expect(await screen.findByText(/^No free time from/)).toBeInTheDocument();
    const days = () => api.to(`GET ${API}/services/s1/slots`).map((c) => c.query.get('from')!);
    const first = days()[0]!;
    expect(screen.getByRole('button', { name: 'Earlier' })).toBeDisabled();
    click('Later');
    await waitFor(() => expect(days().at(-1)! > first).toBe(true));
    click('Earlier');
    await waitFor(() => expect(days().at(-1)).toBe(first));
    type('From', '2001-01-01');
    expect(screen.getByLabelText('From')).toHaveValue(first);
    type('From', '2090-01-04');
    await waitFor(() => expect(days().at(-1)).toBe('2090-01-04'));
    click('Earlier');
    await waitFor(() => expect(days().at(-1)).toBe('2089-12-28'));
    type('From', dates.addDays(first, 3));
    await waitFor(() => expect(days().at(-1)).toBe(dates.addDays(first, 3)));
    click('Earlier');
    await waitFor(() => expect(days().at(-1)).toBe(first));
  });

  it('tries again after a failure', async () => {
    const { api } = await picker({ status: 500, body: { error: 'Broken.' } });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(`GET ${API}/services/s1/slots`, slots());
    click(/try again|retry/i);
    expect(await screen.findByRole('button', { name: /^10:00 ?room for 3 people/ })).toBeInTheDocument();
  });
});

describe('one booking', () => {
  it('shows what was agreed', async () => {
    show(booking({ event: 'e1', phone: '+49 30 1', note: 'Window seat', teamNote: 'Regular' }, { answers: [{ question: 'Allergies?', answer: 'Nuts' }], accepted: '2026-12-01T10:00:00Z', owed: 40 }));
    for (const text of ['Nuts', 'Window seat', 'Regular', 'Free until 24 hours before.', 'Main Street', /^Accepted /, /to pay before/]) expect(await screen.findByText(text)).toBeInTheDocument();
    click('Haircut');
    expect(here()).toBe('/events/e1');
  });

  it('says what is wrong when it cannot be read', async () => {
    open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: { status: 404, body: { error: 'No such booking.' } } });
    expect(await screen.findByText('No such booking.')).toBeInTheDocument();
  });

  it('a cancelled one says why and has only its history', async () => {
    const { unmount } = show(booking({ status: 'cancelled', cancelReason: 'ill', cancelNote: 'Get well soon', refundDue: 10 }, { log: [{ at: from(-1), by: 'Visitor', what: 'Cancelled by them' }] }));
    expect(await screen.findByText(/Get well soon/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).toBeNull();
    click('History', 'tab');
    expect(await screen.findByText('Cancelled by them')).toBeInTheDocument();
    unmount();
    show(booking({ status: 'cancelled' }));
    await press('History', 'tab');
    expect(await screen.findByText('Nothing yet.')).toBeInTheDocument();
  });

  it('is confirmed after asking when the money is missing', async () => {
    const { api } = show(booking({ status: 'pending' }, { waitPay: true, owed: 40 }), { [at('confirm')]: booking() });
    await press('Confirm');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(at('confirm'))).toHaveLength(0);
    click('Confirm');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Confirm' }));
    expect(await screen.findByText('The booking is confirmed.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Confirm' })).toBeNull());
  });

  it('a request is confirmed at once, and a failure is told', async () => {
    const { api } = show(booking({ status: 'pending' }, { waitTeam: true }), { [at('confirm')]: { status: 409, body: { error: 'Somebody was faster.' } } });
    await press('Accept');
    expect(await screen.findByText('Somebody was faster.')).toBeInTheDocument();
    api.set(at('confirm'), booking());
    click('Accept');
    expect(await screen.findByText('The request is accepted.')).toBeInTheDocument();
    expect(api.to(at('confirm'))).toHaveLength(2);
  });

  it('is marked as done or not come once it began, and sent again', async () => {
    const { api } = show(booking({ startsAt: from(-2) }), { [at('finish')]: booking({ startsAt: from(-2), status: 'completed' }), [at('resend')]: booking({ startsAt: from(-2) }) });
    await press('Send again');
    await waitFor(() => expect(api.to(at('resend'))).toHaveLength(1));
    click('They came');
    await waitFor(() => expect(screen.queryByRole('button', { name: 'They came' })).toBeNull());
    click('Did not come');
    await waitFor(() => expect(api.to(at('finish')).map((c) => c.body)).toEqual([{ came: true }, { came: false }]));
  });

  it('ticks off who came', async () => {
    const { api } = show(booking(), { [at('came')]: booking({}, { guests: [{ name: 'Ida Moe', code: 'A', came: from(0) }, { name: '', code: 'B', came: '' }] }) });
    await press('People and tickets', 'tab');
    fireEvent.click(await screen.findByRole('switch', { name: 'Ida Moe came' }));
    await waitFor(() => expect(api.to(at('came'))[0]?.body).toEqual({ guest: 0, came: true }));
    expect(await screen.findByText('1 came')).toBeInTheDocument();
    expect(screen.getByText('Person 2')).toBeInTheDocument();
  });

  it('is talked about', async () => {
    const said = [{ at: from(-2), from: 'visitor' as const, name: 'Ida Moe', text: 'Is there parking?' }, { at: from(-1), from: 'team' as const, name: 'Asha Rao', text: 'Behind the house.' }];
    const { api } = show(booking(), { [at('say')]: booking({}, { talk: said }) });
    await press('Messages', 'tab');
    expect(await screen.findByText(/^Nothing was written yet/)).toBeInTheDocument();
    click('Send');
    expect(await screen.findByText('Write something first.')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('textbox', { name: /^Message/ }), { target: { value: 'Behind the house.' } });
    click('Send');
    expect(await screen.findByText('Is there parking?')).toBeInTheDocument();
    expect(within(screen.getByRole('list', { name: 'Messages' })).getAllByRole('listitem')).toHaveLength(2);
    expect(api.to(at('say'))[0]!.body).toEqual({ text: 'Behind the house.' });
  });
});

describe('what the team does with a booking', () => {
  const paid = booking({ paid: 40, payment: 'paid' }, { kept: 40, back: 20 });

  it('cancels it with the money the owner chooses', async () => {
    const { api } = show(paid, { [at('cancel')]: booking({ status: 'cancelled' }) });
    await press('Cancel');
    const ask = await dialog();
    expect(ask.getByText(/Their rules give .*20.* back/)).toBeInTheDocument();
    fireEvent.change(ask.getByLabelText(/^Give back/), { target: { value: '50' } });
    fireEvent.click(ask.getByRole('button', { name: 'Cancel booking' }));
    expect(await ask.findByText(/^They paid [^.]*40[^T]*\.$/)).toBeInTheDocument();
    fireEvent.change(ask.getByLabelText(/^Give back/), { target: { value: '10' } });
    fireEvent.click(ask.getByRole('button', { name: 'Cancel booking' }));
    await waitFor(() => expect(api.to(at('cancel'))[0]?.body).toEqual({ reason: '', note: '', refund: 10 }));
    expect(await screen.findByText('The booking is cancelled.')).toBeInTheDocument();
  });

  it('members give everything back', async () => {
    const { api } = show(paid, { [at('cancel')]: booking({ status: 'cancelled' }) }, 'member');
    await press('Cancel');
    const ask = await dialog();
    expect(ask.getByLabelText(/^Give back/)).toBeDisabled();
    fireEvent.click(ask.getByRole('button', { name: 'Cancel booking' }));
    await waitFor(() => expect(api.to(at('cancel'))[0]?.body).toEqual({ reason: '', note: '' }));
  });

  it('moves it to another time with somebody else', async () => {
    const { api } = show(booking(), { [at('move')]: booking() });
    await press('Move');
    await pick(/^With/, 'Ben');
    await press(/^10:00/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(api.to(at('move'))[0]?.body).toMatchObject({ start: '2027-03-01T10:00:00Z', with: 'r1' }));
    expect(await screen.findByText('The booking is moved.')).toBeInTheDocument();
  });

  it('moves it to another event', async () => {
    const { api } = show(booking({ event: 'e1', service: undefined }), { [at('move')]: booking() });
    await press('Move');
    await pick(/^To this event/, 'Pilates');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(api.to(at('move'))[0]?.body).toMatchObject({ event: 'e2' }));
  });

  it('writes down money that came and money given back', async () => {
    const payments = [{ id: 'y1', number: 'PAY-1', kind: 'payment' as const, amount: 30, method: 'cash', reference: 'R1', note: '', tax: 0, at: from(-1) }, { id: 'y2', number: 'PAY-2', kind: 'refund' as const, amount: 3, method: 'cash', reference: '', note: 'Late', tax: 0, at: from(-1) }];
    const kept = booking({ paid: 30, discount: 5, coupon: 'FIVE' }, { kept: 30, rule: 'Weekend', payments });
    const { api } = show(kept, { [at('pay')]: kept, [at('refund')]: kept });
    await press('Money', 'tab');
    expect(await screen.findByText(/with FIVE$/)).toBeInTheDocument();
    expect(screen.getByText(/^− /)).toBeInTheDocument();
    click('Payment received');
    let ask = await dialog();
    expect(ask.getByLabelText(/^Amount/)).toHaveValue('10');
    fireEvent.change(ask.getByLabelText(/^Reference/), { target: { value: 'R2' } });
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(at('pay'))[0]?.body).toMatchObject({ amount: 10, reference: 'R2' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    click('Give money back');
    ask = await dialog();
    expect(ask.getByLabelText(/^Amount/)).toHaveValue('30');
    fireEvent.change(ask.getByLabelText(/^Amount/), { target: { value: '0' } });
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    expect(await ask.findByText('Enter an amount above 0.')).toBeInTheDocument();
    fireEvent.change(ask.getByLabelText(/^Amount/), { target: { value: '5' } });
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The refund is written down.')).toBeInTheDocument();
  });

  it('a refund that is due is filled in', async () => {
    const { unmount } = show(booking({ refundDue: 12 }, { kept: 40 }));
    await press('Money', 'tab');
    await press('Give money back');
    expect((await dialog()).getByLabelText(/^Amount/)).toHaveValue('12');
    unmount();
    show(booking({ price: 10 }, { kept: 10 }));
    await press('Money', 'tab');
    expect(await screen.findByText('No money was written down yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Payment received' })).toBeNull();
  });

  it('of somebody who did not come can still be put right', async () => {
    show(booking({ startsAt: from(-2), status: 'no-show' }));
    await press('People and tickets', 'tab');
    expect(await screen.findByRole('switch', { name: 'Ida Moe came' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: 'Did not come' })).toBeNull();
  });

  it('changes the names and the note of the team', async () => {
    const { api } = show(booking(), { [`PUT ${B}`]: booking({ teamNote: 'VIP' }) });
    await press('Change');
    const ask = await dialog();
    fireEvent.change(ask.getByLabelText(/^Note of the team/), { target: { value: 'VIP' } });
    fireEvent.change(ask.getByLabelText('Name on ticket 2'), { target: { value: 'Olaf' } });
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${B}`)[0]?.body).toEqual({ name: 'Ida Moe', phone: '', teamNote: 'VIP', link: '', invites: [], names: ['Ida Moe', 'Olaf'] }));
    expect(await screen.findByText('VIP')).toBeInTheDocument();
  });

  it('a member asks for money back, and takes the question back', async () => {
    const asked = { amount: 15, why: 'She was ill', by: 'ravi@acme.com', at: from(-1), status: 'pending' as const, decidedBy: '', answer: '' };
    const { api, unmount } = show(paid, { [at('ask-refund')]: { ...paid, ask: asked }, [at('unask')]: { ...paid, ask: { ...asked, status: 'withdrawn' } } }, 'member');
    await press('Money', 'tab');
    expect(screen.queryByRole('button', { name: 'Give money back' })).toBeNull();
    await press('Ask to give money back');
    const ask = await dialog();
    expect(ask.getByLabelText(/^Amount/)).toHaveValue('40');
    fireEvent.change(ask.getByLabelText(/^Amount/), { target: { value: '41' } });
    fireEvent.click(ask.getByRole('button', { name: 'Ask' }));
    expect(await ask.findByText('Say why they should get it back.')).toBeInTheDocument();
    expect(ask.getByText(/^They paid /)).toBeInTheDocument();
    fireEvent.change(ask.getByLabelText(/^Amount/), { target: { value: '15' } });
    fireEvent.change(ask.getByLabelText(/^Why/), { target: { value: 'She was ill' } });
    fireEvent.click(ask.getByRole('button', { name: 'Ask' }));
    expect(await screen.findByText('Waiting for a yes')).toBeInTheDocument();
    expect(api.to(at('ask-refund'))[0]!.body).toEqual({ amount: 15, note: 'She was ill' });
    expect(screen.queryByRole('button', { name: 'Ask to give money back' })).toBeNull();
    click('Take it back');
    expect(await screen.findByText('Not needed any more')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask to give money back' })).toBeInTheDocument();
    unmount();

    show({ ...paid, ask: { ...asked, status: 'approved', decidedBy: 'asha@acme.com', answer: 'Fine' } }, {}, 'member');
    await press('Money', 'tab');
    expect(await screen.findByText('Fine')).toBeInTheDocument();
    click('Give money back');
    expect((await dialog()).getByLabelText(/^Amount/)).toHaveValue('15');
  });

  it('says yes or no after the visit', async () => {
    const past = { startsAt: from(-2), endsAt: from(-1) };
    const outcome = { result: 'denied', note: 'No room this year', by: 'asha@acme.com', at: from(0) };
    const { api, unmount } = show(booking(past), { [at('decide')]: booking({ ...past, status: 'completed' }, { outcome }) });
    await press('Approve or deny');
    let ask = await dialog();
    await pick(/^Result/, 'Denied');
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    expect(await ask.findByText('Say why.')).toBeInTheDocument();
    fireEvent.change(ask.getByLabelText(/^Why/), { target: { value: 'No room this year' } });
    fireEvent.click(ask.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The result is saved.')).toBeInTheDocument();
    expect(api.to(at('decide'))[0]!.body).toEqual({ reason: 'denied', note: 'No room this year' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByText('No room this year')).toBeInTheDocument();
    click('Change the result');
    ask = await dialog();
    expect(ask.getByLabelText(/^Why/)).toHaveValue('No room this year');
    unmount();
    show(booking(past, { outcome: { ...outcome, result: 'approved', note: '' }, link: 'https://meet.test/a' }));
    expect(await screen.findByText('Approved')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'https://meet.test/a' })).toHaveAttribute('target', '_blank');
  });

  it('a single person has no list of names', async () => {
    show(booking({ guests: 1 }, { guests: [{ name: '', code: 'A', came: '' }] }));
    await press('Change');
    expect((await dialog()).queryByLabelText(/^Name on ticket/)).toBeNull();
  });
});
