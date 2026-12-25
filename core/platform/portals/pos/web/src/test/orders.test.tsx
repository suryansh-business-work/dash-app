import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import type { Menu, Order, OrderLine } from '../api.ts';
import { addSchema, lineSchema, mergeSchema, splitSchema } from '../OrderView.tsx';
import { Orders, orderSchema } from '../Orders.tsx';
import { API, catalog, click, dialog, here, list, M, open, pick, press, record, type } from './fixtures.tsx';

const line = (id: string, more: Partial<OrderLine> = {}): OrderLine => ({
  id, item: 'i1', name: 'Tea', variant: '', modifiers: [], qty: 1, price: 100, note: '', station: 'drinks', ticket: '', sale: '', ...more,
});
const order = (values: Partial<Order['values']> = {}, lines: OrderLine[] = [], more: Partial<Order> = {}): Order => ({
  id: 'o2', version: 3,
  values: { number: 'ORD-00002', kind: 'dine-in', table: 't1', status: 'open', origin: 'counter', total: 400, payment: 'due', placedAt: '2026-12-22T10:00:00Z', ...values },
  lines, pay: null, ...more,
});
const menu: Menu = {
  categories: [{ value: 'general', label: 'General' }], currency: 'INR',
  items: [
    { id: 'i1', name: 'Tea', description: '', price: 100, category: 'general', station: 'drinks', onMenu: true, photo: '', variants: [{ name: 'Small', price: 0 }, { name: 'Large', price: 20 }], modifiers: [{ name: 'Honey', price: 5 }], from: '', to: '', now: true },
    { id: 'i2', name: 'Cake', description: '', price: 250, category: 'general', station: 'kitchen', onMenu: true, photo: '', variants: [], modifiers: [], from: '22:00', to: '', now: false },
  ],
};
const O = `${API}/orders/o2`;

describe('what an order checks', () => {
  it('wants a table to eat in, an address to deliver, and what goes on the other bill', () => {
    const base = { kind: 'dine-in', table: '', guestName: '', guestPhone: 'abc', guests: '2', address: '', note: '' };
    expect(checkForm(orderSchema, base).errors).toEqual({ table: 'Choose the table.', guestPhone: 'Use a phone number like +91 98765 43210.' });
    expect(checkForm(orderSchema, { ...base, kind: 'delivery', guestPhone: '' }).errors).toEqual({ address: 'Write where it goes.' });
    expect(checkForm(orderSchema, { ...base, kind: '', guestPhone: '', guests: '101' }).errors).toEqual({ kind: 'Choose how it is served.', guests: 'Use 0 to 100' });
    expect(checkForm(addSchema, { item: '', variant: '', modifiers: [], qty: '0', note: '' }).errors).toEqual({ item: 'Choose the item.', qty: 'Enter 1 or more' });
    expect(checkForm(lineSchema, { qty: '-1', note: '' }).errors).toEqual({ qty: 'Use 0 to take it off' });
    expect(checkForm(mergeSchema, { from: '' }).errors).toEqual({ from: 'Choose the bill to bring in.' });
    const lines = [line('l1', { qty: 2 })];
    expect(checkForm(splitSchema(lines), { l1: '0' }).errors).toEqual({ l1: 'Choose what goes on the other bill.' });
    expect(checkForm(splitSchema(lines), { l1: '3' }).errors).toEqual({ l1: 'At most 2' });
    expect(checkForm(splitSchema([]), {}).errors).toEqual({ lines: 'Choose what goes on the other bill.' });
  });
});

describe('the orders desk', () => {
  const today = { orders: 3, open: 2, byStatus: {}, byKind: {}, takings: 500, kitchenMinutes: 12, rating: 4.5, rated: 2 };
  const orders = list(
    record('o1', { number: 'ORD-00001', kind: 'dine-in', status: 'placed', items: 'Tea', total: 100, placedAt: '2026-12-22T10:00:00Z' }),
    record('o3', { number: 'ORD-00003', kind: 'takeaway', status: 'open', total: 300, placedAt: '2026-12-22T09:00:00Z' }),
    record('o5', { number: 'ORD-00005', kind: 'dine-in', status: 'placed', total: 50, placedAt: '2026-12-22T08:00:00Z' }),
  );
  const routes = {
    [`GET ${API}/today`]: today, [`GET ${M}/orders`]: orders, [`POST ${API}/orders/o1/accept`]: {}, [`POST ${API}/orders/o1/decline`]: {},
    [`GET ${M}/tables`]: list(record('t1', { name: 'T1' })), [`POST ${API}/orders`]: { id: 'new1' },
  };

  it('shows today, answers guests and opens orders', async () => {
    const { api } = open(Orders, 'orders', routes);
    expect(await screen.findByText('12 min')).toBeInTheDocument();
    expect(screen.getByText('4.5 of 5 (2)')).toBeInTheDocument();
    expect(screen.getByText('ORD-00001 · Tea')).toBeInTheDocument();
    expect(screen.getByText(/^ORD-00005 ·/)).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Accept' })[0]!);
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/accept`)).toHaveLength(1));
    fireEvent.click(screen.getAllByRole('button', { name: 'Decline' })[0]!);
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/decline`)).toHaveLength(1));
    click('ORD-00003');
    expect(here()).toBe('/orders/o3');
  });

  it('opens a new order for a table, or a delivery', async () => {
    const { api } = open(Orders, 'orders', { ...routes, [`GET ${API}/today`]: { ...today, kitchenMinutes: null, rating: null } });
    expect(await screen.findAllByText('–')).toHaveLength(2);
    click('New order');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Open the order' }));
    expect(await screen.findByText('Choose the table.')).toBeInTheDocument();
    await pick(/^Served as/, 'Delivery');
    type(/^Deliver to/, 'Main street 4');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Open the order' }));
    await waitFor(() => expect(api.to(`POST ${API}/orders`)).toHaveLength(1));
    expect(api.to(`POST ${API}/orders`)[0]!.body).toMatchObject({ kind: 'delivery', address: 'Main street 4', guests: 2, lines: [] });
    await waitFor(() => expect(here()).toBe('/orders/new1'));
  });

  it('starts an order for the table it was opened from', async () => {
    const { api } = open(Orders, 'orders?table=t1', routes);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Open the order' }));
    await waitFor(() => expect(api.to(`POST ${API}/orders`)[0]!.body).toMatchObject({ kind: 'dine-in', table: 't1' }));
  });
});

describe('an order', () => {
  const lines = [line('l1', { qty: 2, ticket: 'k1' }), line('l2', { item: 'i2', name: 'Cake', price: 250, note: 'no nuts', station: 'kitchen' }), line('l3', { sale: 's1' })];
  const routes = (o: Order) => ({
    [`GET ${O}`]: o, [`GET ${API}/menu`]: menu, [`POST ${O}/lines`]: o, [`POST ${O}/lines/l2`]: o, [`POST ${O}/note`]: o, [`POST ${O}/send`]: o, [`POST ${O}/status`]: o,
    [`POST ${O}/accept`]: o, [`POST ${O}/decline`]: o, [`POST ${O}/split`]: { order: o, other: { ...o, id: 'o9', values: { ...o.values, number: 'ORD-00009' } } },
    [`POST ${O}/merge`]: o, [`GET ${API}/catalog`]: catalog(), [`POST ${O}/quote`]: { total: 300, due: 300 }, [`POST ${O}/bill`]: { order: o, sale: { values: { number: 'BILL-00007' } } },
    [`GET ${M}/orders`]: list(record('o2', { number: 'ORD-00002', status: 'open', total: 1 }), record('o3', { number: 'ORD-00003', status: 'served', total: 90 }), record('o4', { number: 'ORD-00004', status: 'billed', total: 5 })),
  });
  const open2 = (o: Order, role: 'admin' | 'member' = 'admin') => open(Orders, 'orders/o2', routes(o), role);
  const rich = order({ guestName: 'Ida', guestPhone: '+91 98765 43210', address: 'Main street', note: 'Window' }, lines, { pay: { status: 'open', url: 'https://pay.example', amount: 4 } });

  it('adds items with a size and extras, changes a line and writes a note', async () => {
    const { api } = open2(rich);
    expect(await screen.findByText('Ida · +91 98765 43210')).toBeInTheDocument();
    expect(screen.getByText('Deliver to Main street')).toBeInTheDocument();
    expect(screen.getByText('Online payment: open')).toBeInTheDocument();
    expect(screen.getByText('Note: no nuts · Not sent yet')).toBeInTheDocument();
    expect(screen.getByText('Sent to the kitchen')).toBeInTheDocument();
    expect(screen.getByText('Billed')).toBeInTheDocument();
    click('Add items');
    await pick(/^Item/, /^Tea/);
    await pick(/^Size/, /^Large/);
    fireEvent.click(screen.getByRole('checkbox', { name: /^Honey/ }));
    type(/^How many/, '2');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(api.to(`POST ${O}/lines`)).toHaveLength(1));
    expect(api.to(`POST ${O}/lines`)[0]!.body).toEqual({ lines: [{ item: 'i1', variant: 'Large', modifiers: ['Honey'], qty: 2, note: '' }] });
    await press('Add items');
    await pick(/^Item/, /Cake.*not served now/);
    expect(screen.queryByRole('combobox', { name: /^Size/ })).not.toBeInTheDocument();
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await press('Yes, close');
    await press('Change');
    type(/^How many/, '0');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${O}/lines/l2`)[0]!.body).toEqual({ qty: 0, note: 'no nuts' }));
    await press('Note for the kitchen');
    fireEvent.change((await dialog()).getByRole('textbox', { name: /^Note/ }), { target: { value: 'Quick please' } });
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${O}/note`)[0]!.body).toEqual({ note: 'Quick please' }));
  });

  it('is sent, moves on, is cancelled, split, merged and billed', async () => {
    localStorage.setItem('pos.register.acme', 'r2');
    const { api } = open2(rich);
    await press('Send to the kitchen');
    await waitFor(() => expect(api.to(`POST ${O}/send`)).toHaveLength(1));
    click('Ready');
    click('Served');
    click('Cancel the order');
    await waitFor(() => expect(api.to(`POST ${O}/status`).map((c) => c.body)).toEqual([{ status: 'ready' }, { status: 'served' }, { status: 'cancelled' }]));
    click('Merge a bill');
    await pick(/^Bill/, /^ORD-00003/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Merge' }));
    await waitFor(() => expect(api.to(`POST ${O}/merge`)[0]!.body).toEqual({ from: 'o3' }));
    await press('Bill');
    expect(await screen.findByRole('combobox', { name: /^Register/ })).toHaveTextContent('Till 2');
    await pick(/^Register/, 'Till 1');
    await press('Take payment');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    await waitFor(() => expect(api.to(`POST ${O}/bill`)).toHaveLength(1));
    expect(api.to(`POST ${O}/quote`)[0]!.body).toEqual({ register: 'r1' });
    expect(api.to(`POST ${O}/bill`)[0]!.body).toMatchObject({ register: 'r1', payments: [{ type: 'cash', amount: 300 }] });
    await press('Bill');
    await press('Not now');
    await press('Split the bill');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Split' }));
    expect(await screen.findByText('Choose what goes on the other bill.')).toBeInTheDocument();
    type(/^Cake/, '1');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Split' }));
    await waitFor(() => expect(api.to(`POST ${O}/split`)[0]!.body).toEqual({ parts: [{ line: 'l2', qty: 1 }] }));
    await waitFor(() => expect(here()).toBe('/orders/o9'));
  });

  it('from the table QR is accepted or declined first', async () => {
    const { api } = open2(order({ status: 'placed', origin: 'qr', guestName: 'Ida' }, [line('l2')]));
    expect(await screen.findByText('Ida')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Send to the kitchen' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Split the bill' })).toBeDisabled();
    click('Accept');
    await waitFor(() => expect(api.to(`POST ${O}/accept`)).toHaveLength(1));
    click('Decline');
    await waitFor(() => expect(api.to(`POST ${O}/decline`)).toHaveLength(1));
    click('Note for the kitchen');
    expect((await dialog()).getByRole('textbox', { name: /^Note/ })).toHaveValue('');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
  });

  it('that is billed is only read, and a till is needed to bill', async () => {
    localStorage.clear();
    const { unmount } = open2(order({ status: 'billed' }, [line('l3', { sale: 's1' })]));
    expect(await screen.findByText('Billed')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add items' })).not.toBeInTheDocument();
    unmount();
    const api = routes(order({}, [line('l1')]));
    open(Orders, 'orders/o2', { ...api, [`GET ${API}/catalog`]: catalog({ registers: [] }) });
    await press('Bill');
    expect(await screen.findByRole('button', { name: 'Take payment' })).toBeDisabled();
    click('Back');
    expect(here()).toBe('/orders');
  });
});
