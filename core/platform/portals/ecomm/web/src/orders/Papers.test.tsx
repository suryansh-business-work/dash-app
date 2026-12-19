import { formatMoney } from '@dashapp/platform-ui';
import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Order } from '../api.ts';
import { click, dialog, home, M, open, order, page, parcel, SHOP } from '../test/fixtures.tsx';
import { OrdersPage } from './OrdersPage.tsx';

const numbered = (id: string, change: Parameters<typeof order>[0]): Order => {
  const made = order({ ...change, values: { number: `ORD-${id}`, ...change?.values } });
  return { ...made, record: { ...made.record, id } };
};
const shop = { ...order().shop, legalName: 'Acme Ltd', address: '1 Mill Lane', phone: '555' };
const orders = [
  numbered('1', { shop, parcel: parcel({ courier: 'Steady', awb: 'AWB1' }), values: { payOnDelivery: true } }),
  numbered('2', { shop, parcel: parcel({ courier: 'Steady' }), values: { trackingNumber: 'T2', payOnDelivery: false } }),
  numbered('3', { delivery: { ...home, name: '', phone: '99' } }),
];
const PAPERS = `POST ${SHOP}/shipping/papers`;
const BOOK = `POST ${SHOP}/shipping/book`;
const LABELS = `POST ${SHOP}/shipping/labels`;
const list = { [`GET ${M('orders')}`]: page(orders.map((o) => o.record)) };
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const start = async (ids = ['1', '2', '3']) => {
  open(<OrdersPage title="Orders" />, '/o/acme/orders');
  await screen.findByText('ORD-1');
  for (const id of ids) fireEvent.click(screen.getByRole('checkbox', { name: `Select ORD-${id}` }));
};

test('prints the papers of many orders', async () => {
  const print = vi.spyOn(window, 'print').mockImplementation(() => undefined);
  const api = mockApi({ ...list, [PAPERS]: { status: 500, body: { error: 'Broken.' } } });
  await start();
  click('Print papers');
  const box = await dialog();
  expect(await within(box).findByText('Broken.')).toBeInTheDocument();
  expect(within(box).getByRole('button', { name: 'Print or save as PDF' })).toBeDisabled();
  api.set(PAPERS, { orders });
  click('Try again', box);
  expect(await within(box).findByRole('article', { name: 'Invoice ORD-1' })).toBeInTheDocument();
  expect(within(box).getAllByRole('article')).toHaveLength(3);
  expect(api.to(PAPERS)[1]!.body).toEqual({ orders: ['1', '2', '3'] });
  click('Print or save as PDF', box);
  expect(print).toHaveBeenCalled();
  click('Packing slips', box);
  // Pressed again it stays.
  click('Packing slips', box);
  expect(within(box).getByRole('article', { name: 'Packing slip ORD-2' })).toBeInTheDocument();

  click('Address labels', box);
  const first = within(box).getByRole('article', { name: 'Address label ORD-1' });
  expect(first).toHaveTextContent(`Collect ${formatMoney(190)}`);
  expect(within(first).getByRole('img', { name: 'Barcode of AWB1' })).toBeInTheDocument();
  expect(first).toHaveTextContent('Steady · ORD-1 · 0.8 kg');
  expect(first).toHaveTextContent('From Acme Ltd, 1 Mill Lane, 555');
  const third = within(box).getByRole('article', { name: 'Address label ORD-3' });
  expect(third).not.toHaveTextContent('Collect');
  expect(third).toHaveTextContent('Asha Rao');
  expect(within(third).getByRole('img', { name: 'Barcode of ORD-3' })).toBeInTheDocument();

  click('Courier list', box);
  const steady = within(box).getByRole('article', { name: 'Steady' });
  expect(steady).toHaveTextContent('2 parcels');
  const rows = within(steady).getAllByRole('row').map((r) => r.textContent);
  expect(rows[2]).toBe('ORD-2T2Asha Rao, Pune, 41100120.8 kg');
  expect(rows[3]).toBe(`Together41.6 kg${formatMoney(190)}`);
  expect(within(box).getByRole('article', { name: 'No courier yet' })).toHaveTextContent('1 parcel');
  click('Close', box);
  await gone();
});

test('an order from two warehouses has a label and a line for each parcel', async () => {
  const lines = [{ title: 'Glass jar', sku: 'SKU-2', quantity: 3 }];
  const two = numbered('1', {
    shop, values: { payOnDelivery: true, trackingNumber: 'A1' }, parcel: parcel({ courier: 'Steady', awb: 'A1', collect: 100, number: 'ORD-1' }),
    otherParcels: [parcel({ n: 2, courier: 'Steady', collect: 90, number: 'ORD-1-2', lines })],
  });
  mockApi({ ...list, [PAPERS]: { orders: [two] } });
  await start(['1']);
  click('Print papers');
  const box = await dialog();
  await within(box).findByRole('article', { name: 'Invoice ORD-1' });
  click('Address labels', box);
  expect(within(box).getByRole('article', { name: 'Address label ORD-1' })).toHaveTextContent(`Collect ${formatMoney(100)}`);
  const second = within(box).getByRole('article', { name: 'Address label ORD-1-2' });
  expect(second).toHaveTextContent(`Collect ${formatMoney(90)}`);
  expect(within(second).getByRole('img', { name: 'Barcode of ORD-1-2' })).toBeInTheDocument();
  click('Courier list', box);
  const rows = within(within(box).getByRole('article', { name: 'Steady' })).getAllByRole('row').map((r) => r.textContent);
  expect(rows[2]).toBe(`ORD-1-2Asha Rao, Pune, 41100130.8 kg${formatMoney(90)}`);
  expect(rows[3]).toBe(`Together51.6 kg${formatMoney(190)}`);
});

test('books couriers for many orders and names those that cannot go', async () => {
  const api = mockApi({ ...list, [BOOK]: { results: [{ id: '1', number: 'ORD-1', ok: true, done: 'asked' }, { id: '2', number: 'ORD-2', ok: false, error: 'It is not paid.' }, { id: 'x', number: '', ok: false, error: 'There is no such order.' }] } });
  await start(['1', '2']);
  click('Book couriers');
  let sure = await dialog();
  expect(within(sure).getByText(/for these 2 orders\?/)).toBeInTheDocument();
  click('Book couriers', sure);
  expect(await screen.findByText('ORD-2: It is not paid. An order: There is no such order.')).toBeInTheDocument();
  expect(screen.getByText('Couriers were asked for 1 parcel. They answer in a moment.')).toBeInTheDocument();
  expect(api.to(BOOK)[0]!.body).toEqual({ orders: ['1', '2'] });

  await gone();
  api.set(BOOK, { results: [{ id: '1', number: 'ORD-1', ok: false, error: 'It is cancelled.' }] });
  fireEvent.click(screen.getByRole('checkbox', { name: 'Select ORD-1' }));
  click('Book couriers');
  sure = await dialog();
  expect(within(sure).getByText(/for this order\?/)).toBeInTheDocument();
  click('Book couriers', sure);
  expect(await screen.findByText('ORD-1: It is cancelled.')).toBeInTheDocument();
});

test('opens the labels that are there and asks for the others', async () => {
  const api = mockApi({ ...list, [LABELS]: { status: 500, body: { error: 'Broken.' } } });
  await start(['1', '2']);
  click('Courier labels');
  const box = await dialog();
  expect(await screen.findByText('Broken.')).toBeInTheDocument();
  api.set(LABELS, { results: [
    { id: '1', n: 1, number: 'ORD-1', ok: true, done: { url: 'https://label.example/1.pdf', courier: 'Steady', awb: 'AWB1' } }, { id: '1', n: 2, number: 'ORD-1-2', ok: true, done: { waiting: true } },
    { id: '3', number: '', ok: false, error: 'There is no parcel.' }, { id: '4', number: 'ORD-4', ok: true },
  ] });
  click('Look again', box);
  expect(await within(box).findByRole('link', { name: 'Open the label of ORD-1' })).toHaveAttribute('href', 'https://label.example/1.pdf');
  expect(within(box).getAllByText('The courier is asked. Look again in a moment.')).toHaveLength(2);
  expect(within(box).getByText('There is no parcel.')).toBeInTheDocument();
  expect(within(box).getByText('An order')).toBeInTheDocument();
  click('Close', box);
  await gone();
});
