import { formatDate } from '@dashapp/platform-ui';
import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { CodLedger, CodOrder, Need, Needs } from '../api.ts';
import { choose, click, dialog, open, order, page, SHOP, type } from '../test/fixtures.tsx';
import { CodPage } from './CodPage.tsx';
import { ShippingPage } from './ShippingPage.tsx';

const AT = '2026-12-01T10:00:00Z';
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('parcels that need somebody', () => {
  const GET = `GET ${SHOP}/shipping`;
  const BOOK = `POST ${SHOP}/shipping/book`;
  const step = (id: string, what: string) => `POST ${SHOP}/orders/${id}/parcel/${what}`;
  const need = (id: string, change: Partial<Need> = {}): Need => ({
    id, order: id, n: 1, number: `ORD-${id}`, customerName: 'Asha Rao', phone: '98765', city: 'Pune', total: 190, payOnDelivery: true, orderStatus: 'shipped', case: 'delivery', status: 'failed-delivery', text: 'Nobody home', error: '',
    courier: 'Steady', awb: 'AWB1', trackingUrl: 'https://track.example/1', since: Date.parse(AT), waiting: null, ...change,
  });
  const needs = (...items: Need[]): Needs => ({ ...page(items), counts: { booking: 1, pickup: 0, delivery: 7, back: 0 }, courier: null });
  const all = needs(
    need('1'), need('2', { case: 'booking', status: 'failed', text: '', error: 'The wallet is empty.', courier: '', awb: '', trackingUrl: '', phone: null, city: null }),
    need('3', { waiting: 'retry', text: '', case: 'back' }),
  );
  const show = async (routes: Record<string, unknown> = {}) => {
    const api = mockApi({ [GET]: all, ...routes });
    open(<ShippingPage title="Parcels" />, '/o/acme/shipping');
    await screen.findByText('ORD-1');
    return api;
  };

  test('stand under how the courier connection does', async () => {
    const low = { text: 'Main has 12.00 INR left.', at: Date.parse(AT) };
    await show({ [GET]: { ...all, courier: { state: 'attention', message: 'Main is low on credit.', provider: 'Shiprocket', low } } });
    expect(screen.getByText(/Courier connection \(Shiprocket\): Main is low on credit. Main has 12.00 INR left. That was on/)).toBeInTheDocument();
  });

  test('come without a warning while the courier connection works', async () => {
    await show({ [GET]: { ...all, courier: { state: 'working', message: 'Sends through Main.', provider: '', low: null } } });
    expect(screen.getByText('Courier connection: Sends through Main.')).toBeInTheDocument();
  });

  test('are tried again, brought back or seen to', async () => {
    const api = await show({ [step('1', 'retry')]: order(), [step('1', 'return')]: order(), [step('1', 'done')]: { status: 409, body: { error: 'It was delivered.' } } });
    expect(screen.getByText('7')).toBeInTheDocument();
    expect(screen.getByText('Nobody home')).toBeInTheDocument();
    expect(screen.getByText('The wallet is empty.')).toBeInTheDocument();
    expect(screen.getByText('Waiting for the courier')).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: '98765' })[0]).toHaveAttribute('href', 'tel:98765');
    expect(screen.getAllByRole('link', { name: 'Steady AWB1' })[0]).toHaveAttribute('href', 'https://track.example/1');

    click('Try again: ORD-1');
    let box = await dialog();
    type(/On which day/, '2026-12-21', box);
    type('A word for the courier', 'Gate 3', box);
    click('Try again', box);
    expect(await screen.findByText('The courier was asked to try again.')).toBeInTheDocument();
    expect(api.to(step('1', 'retry'))[0]!.body).toEqual({ date: '2026-12-21', note: 'Gate 3' });
    expect(api.to(step('1', 'retry'))[0]!.query.get('n')).toBe('1');
    await waitFor(() => expect(api.to(GET)).toHaveLength(2));
    await gone();
    click('Bring it back: ORD-1');
    box = await dialog();
    expect(within(box).getByText(/may charge for the way back/)).toBeInTheDocument();
    click('Cancel', box);
    await gone();
    click('Bring it back: ORD-1');
    click('Bring it back', await dialog());
    await waitFor(() => expect(api.to(GET)).toHaveLength(3));
    await gone();

    click('Seen to: ORD-1');
    expect(await screen.findByText('It was delivered.')).toBeInTheDocument();
    expect(api.to(GET)).toHaveLength(3);
    api.set(step('1', 'done'), order());
    click('Seen to: ORD-1');
    expect(await screen.findByText('ORD-1 is off the list.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(GET)).toHaveLength(4));
  });

  test('are booked again, one or many', async () => {
    const api = await show({ [BOOK]: { results: [{ id: '2', number: 'ORD-2', ok: false, error: 'It is cancelled.' }] } });
    click('Book again: ORD-2');
    expect(await screen.findByText('ORD-2: It is cancelled.')).toBeInTheDocument();
    api.set(BOOK, { results: [{ id: '1', number: 'ORD-1', ok: true }, { id: '2', number: 'ORD-2', ok: true }] });
    for (const id of ['1', '2']) fireEvent.click(screen.getByRole('checkbox', { name: `Select ORD-${id}` }));
    click('Book the courier again');
    const sure = await dialog();
    expect(within(sure).getByText(/for these 2 orders\?/)).toBeInTheDocument();
    click('Book the courier again', sure);
    expect(await screen.findByText('Couriers were asked for 2 parcels. They answer in a moment.')).toBeInTheDocument();
    expect(api.to(BOOK)[1]!.body).toEqual({ orders: ['1', '2'] });
    await gone();
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Select ORD-1' }));
    click('Book the courier again');
    expect(within(await dialog()).getByText(/for this order\?/)).toBeInTheDocument();
  });
});

describe('money at the door', () => {
  const GET = `GET ${SHOP}/cod`;
  const PAYOUTS = `GET ${SHOP}/cod/payouts`;
  const PAY = `POST ${SHOP}/cod/payouts`;
  const one = (id: string, change: Partial<CodOrder> = {}): CodOrder => ({
    id, number: `ORD-${id}`, customerName: 'Asha Rao', status: 'delivered', stage: 'with-courier', amount: 100.1, courier: 'Steady', trackingNumber: 'T1', shippedAt: AT, deliveredAt: AT, units: 1, reference: '', receivedOn: '', ...change,
  });
  const ledger: CodLedger = {
    ...page([one('1'), one('2', { amount: 99.9 }), one('3', { stage: 'on-the-way', deliveredAt: null, trackingNumber: null }), one('4', { stage: 'received', reference: 'UTR9', shippedAt: null })]), days: 30,
    totals: { 'on-the-way': { orders: 1, amount: 100.1 }, 'with-courier': { orders: 2, amount: 200 }, received: { orders: 0, amount: 0 } },
  };
  const select = (...ids: string[]) => ids.forEach((id) => fireEvent.click(screen.getByRole('checkbox', { name: `Select ORD-${id}` })));

  test('is written down once the courier paid', async () => {
    const api = mockApi({ [GET]: ledger, [PAY]: { status: 422, body: { error: 'Look again.', fields: { date: 'Not in the future.' } } } });
    open(<CodPage title="Money at the door" />, '/o/acme/cod');
    expect(await screen.findByText('₹200.00')).toBeInTheDocument();
    expect(screen.getByText('1 order')).toBeInTheDocument();
    expect(screen.getByText('2 orders')).toBeInTheDocument();
    await screen.findByText('ORD-1');
    select('1', '3');
    click('The courier paid');
    expect(await screen.findByText('Only money the courier holds can be passed on. Take these out: ORD-3.')).toBeInTheDocument();
    select('3', '2');
    click('The courier paid');
    const box = await dialog();
    expect(within(box).getByText(/^2 orders, ₹200.00 collected at the door/)).toBeInTheDocument();
    expect(within(box).getByLabelText(/What arrived/)).toHaveValue('200');
    type(/What arrived/, '201', box);
    click('Write it down', box);
    expect(await within(box).findByText('Only ₹200.00 was collected for these orders.')).toBeInTheDocument();
    type(/What arrived/, '190.50', box);
    type('Reference', 'UTR1', box);
    type('Came on', '2026-12-18', box);
    click('Write it down', box);
    expect(await within(box).findByText('Not in the future.')).toBeInTheDocument();
    api.set(PAY, { id: 'x1' });
    type('Came on', '2026-12-17', box);
    const asked = api.to(GET).length;
    click('Write it down', box);
    await gone();
    expect(api.to(PAY)[1]!.body).toEqual({ method: 'cash', reference: 'UTR1', date: '2026-12-17', received: '190.5', note: '', orders: ['1', '2'] });
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(asked));
  });

  test('one order, another time, one state and the payouts', async () => {
    const payout = { id: 'x1', reference: 'UTR1', date: '2026-12-17', amount: 400, received: 380.5, kept: 19.5, orders: [{ id: '1', number: 'ORD-1', amount: 200 }, { id: '2', number: 'ORD-2', amount: 200 }], note: 'Fee', by: 'asha@acme.com', at: AT };
    const api = mockApi({ [GET]: ledger, [PAYOUTS]: page([payout, { ...payout, id: 'x2', kept: 0, reference: 'UTR2' }]) });
    open(<CodPage title="Money at the door" />, '/o/acme/cod');
    await screen.findByText('ORD-1');
    select('1');
    click('The courier paid');
    const box = await dialog();
    expect(within(box).getByText(/^1 order, ₹100.10 collected/)).toBeInTheDocument();
    click('Cancel', box);
    await gone();
    await choose('Sent in the last', '90 days');
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('days')).toBe('90'));
    fireEvent.click(screen.getByRole('tab', { name: 'With the courier' }));
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('status')).toBe('with-courier'));
    fireEvent.click(screen.getByRole('tab', { name: 'Payouts' }));
    expect(await screen.findByText('UTR1')).toBeInTheDocument();
    expect(screen.getAllByText('ORD-1, ORD-2')).toHaveLength(2);
    expect(screen.getAllByText(formatDate('2026-12-17'))).toHaveLength(2);
    expect(screen.getAllByText('₹19.50')).toHaveLength(1);
  });
});
