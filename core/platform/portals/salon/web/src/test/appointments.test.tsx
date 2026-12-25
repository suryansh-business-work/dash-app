import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { billSchema, moveSchema, paySchema } from '../Appointments.tsx';
import { custom } from '../custom.tsx';
import { answer, API, at, click, here, late, list, M, open, page, pick, rec, refused, type } from './fixtures.tsx';

const Appointments = custom.appointments!;

describe('an appointment', () => {
  const One = (status: string, more = {}, routes = {}, role: 'admin' | 'member' = 'admin') => open(Appointments, 'appointments/a1', {
    [`GET ${API}/appointments/a1`]: page({ status, ...more }), [`POST ${API}/appointments/a1/status`]: page(),
    [`POST ${API}/appointments/a1/quote`]: { lines: [{ id: 'l1', what: 'Haircut', price: 500, net: 450, covered: 'membership' }, { id: 'l2', what: 'Facial', price: 800, net: 800, covered: 'client' }], subtotal: 1300, discount: 50, tip: 0, total: 1250 },
    ...routes,
  }, role);

  it('is listed and opened', async () => {
    open(Appointments, 'appointments', { [`GET ${M}/appointments`]: list(rec('a1', { number: 'S1001', startsAt: at('10:00'), clientName: 'Ida Moe', what: 'Haircut', status: 'no-show', total: 500 }, { branch: 'Main' })), [`GET ${API}/appointments/a1`]: page() });
    expect(await screen.findByText('Did not come')).toBeInTheDocument();
    fireEvent.click(screen.getByText('S1001'));
    expect(here()).toBe('/appointments/a1');
    await click('All appointments');
    expect(here()).toBe('/appointments');
  });

  it('moves on step by step', async () => {
    const { api } = One('confirmed', { notes: 'Window seat' });
    expect(await screen.findByText('Window seat')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Client confirmed' })).not.toBeInTheDocument();
    await click('Client is here');
    await waitFor(() => expect(api.to(`GET ${API}/appointments/a1`)).toHaveLength(2));
    expect(api.to(`POST ${API}/appointments/a1/status`)[0]!.body).toEqual({ status: 'arrived' });
    await click('Did not come');
    await answer('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await click('Cancel the appointment');
    await answer('Yes');
    expect(await screen.findByText('The appointment is cancelled.')).toBeInTheDocument();
    await click('The client');
    expect(here()).toBe('/clients?client=c1');
  });

  it('says why a step was refused', async () => {
    const { api } = One('booked', {}, { [`POST ${API}/appointments/a1/status`]: refused('The appointment has not started yet.') });
    await click('Did not come');
    await answer('Yes');
    expect(await screen.findByText('The appointment has not started yet.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/appointments/a1`)).toHaveLength(1);
  });

  it('moves to another time and person', async () => {
    expect(checkForm(moveSchema, { startsAt: '', staff: [''] }).errors).toEqual({ startsAt: 'Choose a time.', 'staff.0': 'Choose who does it.' });
    const { api } = One('booked', {}, { [`POST ${API}/appointments/a1/move`]: page() });
    await click('Move or change people');
    const dialog = within(await screen.findByRole('dialog'));
    fireEvent.change(dialog.getByLabelText(/^Starts at/), { target: { value: '2026-12-28T12:00' } });
    await pick(/^Haircut/, 'Bela');
    fireEvent.click(dialog.getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(api.to(`POST ${API}/appointments/a1/move`)[0]!.body).toEqual({ startsAt: at('12:00'), staff: { l1: 'p2', l2: 'p2' } }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await click('Move or change people');
    await answer('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('is finished with its bill', async () => {
    const { api } = One('in-service', {}, { [`POST ${API}/appointments/a1/checkout`]: page() });
    expect(await screen.findByText(/To pay: .*1,250/)).toBeInTheDocument();
    expect(screen.getByText('Member price')).toBeInTheDocument();
    type('Discount', '10');
    await click('All of it is paid');
    await click('Finish the visit');
    expect(await screen.findByText('The visit is finished.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/appointments/a1/checkout`)[0]!.body).toEqual({ discount: 10, tip: 0, usePackages: true, payments: [{ amount: 1250, method: 'cash' }] });
    expect(checkForm(billSchema, { discount: '', tip: '', usePackages: true, amount: '', method: 'cash' }).errors).toEqual({});
  });

  it('may be finished unpaid by a member, who gives no discount', async () => {
    const { api } = One('arrived', {}, { [`POST ${API}/appointments/a1/checkout`]: refused('Move it to today first.'), [`POST ${API}/appointments/a1/quote`]: refused('No.') }, 'member');
    await click('Finish the visit');
    expect(await screen.findByText('Move it to today first.')).toBeInTheDocument();
    expect(screen.queryByLabelText('Discount')).not.toBeInTheDocument();
    expect(screen.queryByText(/To pay:/)).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/appointments/a1/checkout`)[0]!.body).toMatchObject({ payments: [] });
  });

  it('takes what is still due after the visit', async () => {
    expect(checkForm(paySchema, { amount: '', method: 'cash' }).errors).toEqual({ amount: 'Enter an amount.' });
    let fail = true;
    const { api } = One('done', { due: 300, paid: 1000, payment: 'partly' }, {
      [`GET ${API}/appointments/a1`]: page({ status: 'done', due: 300, paid: 1000, payment: 'partly' }, { payments: [{ id: 'y1', amount: 1000, method: 'upi', at: at('11:20'), by: 'asha@acme.com' }] }),
      [`POST ${API}/appointments/a1/pay`]: () => { const now = fail; fail = false; return now ? refused('Too much.') : page(); },
    });
    expect(await screen.findByText(/1,000.* by upi/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start' })).not.toBeInTheDocument();
    await click('Save the payment');
    expect(await screen.findByText('Too much.')).toBeInTheDocument();
    await click('Save the payment');
    expect(await screen.findByText('The payment is saved.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/appointments/a1/pay`)[1]!.body).toEqual({ amount: 300, method: 'cash' });
  });

  it('shows why it was cancelled, and a paid one asks for nothing', async () => {
    const { unmount } = One('cancelled', { cancelReason: 'Ill' });
    expect(await screen.findByText('Cancelled: Ill')).toBeInTheDocument();
    unmount();
    One('done', { due: 0, payment: 'paid' });
    expect(await screen.findByText('Subtotal')).toBeInTheDocument();
    expect(screen.queryByText(/Still due/)).not.toBeInTheDocument();
  });

  it('may be left before its bill is worked out', async () => {
    const quote = late({ lines: [], subtotal: 0, discount: 0, tip: 0, total: 0 });
    const { api, unmount } = One('arrived', {}, { [`POST ${API}/appointments/a1/quote`]: quote.route });
    await waitFor(() => expect(api.to(`POST ${API}/appointments/a1/quote`)).toHaveLength(1));
    unmount();
    quote.come();
    await quote.route();
    expect(screen.queryByText('Bill')).not.toBeInTheDocument();
  });
});
