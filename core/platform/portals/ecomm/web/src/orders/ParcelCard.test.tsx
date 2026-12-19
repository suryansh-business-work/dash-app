import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Order, Parcel } from '../api.ts';
import { click, dialog, open, order, parcel, SHOP, type } from '../test/fixtures.tsx';
import { OrdersPage } from './OrdersPage.tsx';

const ONE = `${SHOP}/orders/o1`;
const GET = `GET ${ONE}`;
const step = (what: string) => `POST ${ONE}/parcel/${what}`;
const prices: Parcel['prices'] = {
  currency: 'INR', rates: [
    { courier: '7', name: 'Fast', price: 90.5, days: 2, cod: false, recommended: true },
    { courier: '9', name: 'Steady', price: 60, days: 1, cod: true, recommended: false },
    { courier: '8', name: 'Plain', price: 50, days: null, cod: true, recommended: false },
  ],
};
const withParcel = (change: Parameters<typeof parcel>[0]): Order => order({ parcel: parcel(change) });
const show = async (data: Order, routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [GET]: data, ...routes });
  open(<OrdersPage title="Orders" />, '/o/acme/orders/o1');
  await screen.findByRole('heading', { name: 'ORD-1001' });
  return api;
};
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

test('each parcel of an order from two warehouses has its own card', async () => {
  const second = parcel({ n: 2, number: 'ORD-1001-2', warehouse: 'South store', lines: [{ title: 'Glass jar', sku: 'SKU-2', quantity: 3 }], can: { rates: true } });
  const both = order({ parcel: parcel({ warehouse: 'North store', status: 'booked', courier: 'Steady' }), otherParcels: [second] });
  const api = await show(both, { [step('rates')]: { ...both, otherParcels: [{ ...second, waiting: 'rates' }] } });
  expect(screen.getByText('Parcel ORD-1001')).toBeInTheDocument();
  expect(screen.getByText('Parcel ORD-1001-2')).toBeInTheDocument();
  expect(screen.getByText('Fetched at South store')).toBeInTheDocument();
  expect(screen.getByText('3 x Glass jar')).toBeInTheDocument();
  click('Ask couriers for prices');
  click('Ask for prices', await dialog());
  expect(await screen.findByText('Asking the couriers for their prices.')).toBeInTheDocument();
  expect(api.to(step('rates'))[0]!.query.get('n')).toBe('2');
});

test('a shop that does not book couriers has no parcel card', async () => {
  await show(order());
  expect(screen.queryByText('Parcel')).not.toBeInTheDocument();
});

test('says when a courier can be booked', async () => {
  await show(withParcel({}));
  expect(screen.getByText(/can be booked once the order is paid/)).toBeInTheDocument();
});

test('asks for prices with the weighed parcel, waits for the answer and books', async () => {
  const can = { rates: true };
  const api = await show(withParcel({ can }), { [step('rates')]: withParcel({ waiting: 'rates' }), [step('book')]: withParcel({ status: 'asked', waiting: 'book' }) });
  expect(screen.getByText('Weight and size: 0.8 kg, 20 x 15 x 10 cm')).toBeInTheDocument();
  click('Ask couriers for prices');
  const box = await dialog();
  type(/^Weight in grams/, '1250', box);
  click('Ask for prices', box);
  await gone();
  expect(api.to(step('rates'))[0]!.body).toEqual({ weight: 1250, length: 20, width: 15, height: 10 });
  expect(await screen.findByText('Asking the couriers for their prices.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Ask couriers for prices' })).not.toBeInTheDocument();

  api.set(GET, withParcel({ can: { ...can, book: true }, prices, collect: 190 }));
  const list = await screen.findByRole('list', { name: 'Couriers' }, { timeout: 10_000 });
  expect(within(list).getAllByRole('listitem').map((l) => l.textContent)).toEqual([
    'Fast₹90.50 · 2 days · Recommended · Does not collect money at the door', 'Steady₹60.00 · 1 dayBook', 'Plain₹50.00Book',
  ]);
  expect(screen.getByRole('button', { name: 'Ask again' })).toBeInTheDocument();
  click('Book Steady');
  let sure = await dialog();
  expect(within(sure).getByText(/It costs ₹60.00. The courier collects ₹190.00 at the door./)).toBeInTheDocument();
  click('Cancel', sure);
  await gone();
  expect(api.to(step('book'))).toHaveLength(0);
  click('Book Steady');
  sure = await dialog();
  click('Book the courier', sure);
  expect(await screen.findByText('Booking the courier.', {}, { timeout: 10_000 })).toBeInTheDocument();
  expect(api.to(step('book'))[0]!.body).toEqual({ courier: '9' });
  expect(screen.getByText('Being booked')).toBeInTheDocument();
});

test('a paid order can go with every courier; none may go there', async () => {
  const api = await show(withParcel({ can: { rates: true, book: true }, prices }), { [step('book')]: { status: 409, body: { error: 'This order already has a parcel at the courier.' } } });
  click('Book Fast');
  const sure = await dialog();
  expect(within(sure).queryByText(/collects/)).not.toBeInTheDocument();
  click('Book the courier', sure);
  expect(await screen.findByText('This order already has a parcel at the courier.', {}, { timeout: 10_000 })).toBeInTheDocument();
  expect(api.to(step('book'))).toHaveLength(1);
});

test('no courier goes there, and the last one said no', async () => {
  await show(withParcel({ status: 'failed', error: 'The wallet is empty.', can: { rates: true }, prices: { currency: 'INR', rates: [] } }));
  expect(screen.getByText('No courier takes this parcel there.')).toBeInTheDocument();
  expect(screen.getByText('Not booked')).toBeInTheDocument();
  expect(screen.getByText('The wallet is empty.')).toBeInTheDocument();
});

test('a booked parcel: label, where it is, calling it back', async () => {
  const booked: Parameters<typeof parcel>[0] = {
    status: 'booked', text: 'Booked', courier: 'Steady', price: 60, currency: 'INR', pickupAt: 'Monday', eta: '2026-12-22T10:00:00Z', labelUrl: 'https://label.example/1.pdf',
    can: { label: true, track: true, cancel: true }, steps: [{ at: '2026-12-19T10:00:00Z', text: 'Booked', place: 'Pune' }, { at: '', text: 'Asked', place: '' }],
  };
  const same = withParcel(booked);
  const api = await show(same, { [step('track')]: same, [step('label')]: same, [step('cancel')]: withParcel({ ...booked, waiting: 'odd' }) });
  expect(screen.getByRole('link', { name: 'Open the label' })).toHaveAttribute('href', 'https://label.example/1.pdf');
  expect(screen.getByText('Monday')).toBeInTheDocument();
  const places = within(screen.getByRole('list', { name: 'Where the parcel was' })).getAllByRole('listitem');
  expect(places[0]).toHaveTextContent(/· Booked · Pune$/);
  expect(places[1]).toHaveTextContent(/^Asked$/);
  click('Where is it?');
  await waitFor(() => expect(api.to(step('track'))).toHaveLength(1));
  click('New label');
  await waitFor(() => expect(api.to(step('label'))).toHaveLength(1));
  click('Cancel the parcel');
  const sure = await dialog();
  expect(within(sure).getByText(/does not fetch parcel ORD-1001/)).toBeInTheDocument();
  click('Cancel the parcel', sure);
  expect(await screen.findByText('Waiting for the courier.', {}, { timeout: 10_000 })).toBeInTheDocument();
});

test('nobody was there: the shop answers, and the order waits to be cancelled', async () => {
  const failed = withParcel({ status: 'failed-delivery', can: { answer: true } });
  const api = await show(failed, { [step('retry')]: withParcel({ status: 'failed-delivery', waiting: 'retry', cancelling: true }) });
  click('Try again: ORD-1001');
  click('Try again', await dialog());
  expect(await screen.findByText('Asking the courier to try again.')).toBeInTheDocument();
  expect(screen.getByText(/cancelled as soon as the courier says the parcel stays/)).toBeInTheDocument();
  expect(api.to(step('retry'))[0]!.body).toEqual({ date: '', note: '' });
});

test('cancelling an order with a parcel asks the courier first', async () => {
  const booked = order({ parcel: parcel({ status: 'booked' }), actions: { cancel: true } });
  await show(booked, { [`POST ${ONE}/cancel`]: order({ parcel: parcel({ status: 'booked', cancelling: true }) }) });
  click('Cancel order');
  click('Cancel the order', await dialog());
  expect(await screen.findByText(/The courier is asked to keep the parcel\./)).toBeInTheDocument();
});

test('a parcel of before, with a status nobody knows yet and no label', async () => {
  await show(withParcel({ on: false, status: 'odd', can: { label: true } }));
  expect(screen.getByText('odd')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Get the label' })).toBeInTheDocument();
  expect(screen.queryByRole('link', { name: 'Open the label' })).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Get the label' }));
  expect(await screen.findByRole('alert', {}, { timeout: 10_000 })).toBeInTheDocument();
});
