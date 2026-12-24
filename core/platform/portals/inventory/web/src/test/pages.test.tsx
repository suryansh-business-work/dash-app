import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { checkForm } from '@dashapp/platform-ui/testing';
import { custom } from '../custom.tsx';
import { orderSchema, receiveSchema } from '../Orders.tsx';
import { moveSchema, transferSchema } from '../Stock.tsx';
import { API, answer, click, countPage, here, itemPage, list, M, open, orderPage, pick, refused, type } from './fixtures.tsx';

const Stock = custom.stock!;
const Counts = custom.counts!;
const Orders = custom['purchase-orders']!;
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const names = () => within(screen.getByRole('table', { name: 'Items' })).getAllByRole('row').slice(1).map((r) => within(r).getAllByRole('cell')[0]!.textContent);

describe('stock', () => {
  it('is found by name, barcode and store', async () => {
    const { api } = open(Stock, 'stock', { [`GET ${API}/stock/i1`]: itemPage() });
    await screen.findByRole('table', { name: 'Items' });
    expect(names()).toEqual(['Rice', 'Salt']);
    type('Name, SKU or barcode', 'SAL');
    expect(names()).toEqual(['Salt']);
    type('Name, SKU or barcode', '890123');
    expect(names()).toEqual(['Rice']);
    type('Name, SKU or barcode', 'tea');
    expect(screen.getByText('No such items.')).toBeInTheDocument();
    type('Name, SKU or barcode', '');
    fireEvent.click(screen.getByLabelText('Only what runs low'));
    expect(names()).toEqual(['Rice']);
    await pick('Store', 'Shed');
    await waitFor(() => expect(api.to(`GET ${API}/stock`).at(-1)!.query.get('store')).toBe('s2'));
    fireEvent.click((await screen.findByRole('table', { name: 'Items' })).querySelectorAll('tbody tr')[0]!);
    await waitFor(() => expect(here()).toBe('/stock/i1'));
    await click('All items');
    await click('New item');
    expect(here()).toBe('/items/new');
  });

  it('goes in and out of a store', async () => {
    const { api } = open(Stock, 'stock/i1', { [`GET ${API}/stock/i1`]: itemPage(), [`POST ${API}/moves`]: refused('Only 3 kg of Rice are here.'), [`POST ${API}/transfers`]: {} });
    const lately = await screen.findByRole('table', { name: 'What happened lately' });
    expect(within(lately).getByText('+5 kg')).toBeInTheDocument();
    expect(within(lately).getByText('-1 kg')).toBeInTheDocument();
    await click('Goods in or out');
    await screen.findByRole('dialog');
    expect(screen.getByLabelText('Cost of one')).toBeInTheDocument();
    await pick(/^What happened/, 'Used');
    expect(screen.queryByLabelText('Cost of one')).not.toBeInTheDocument();
    type(/^How much/, '9');
    await answer('Save');
    expect(await screen.findByText('Only 3 kg of Rice are here.')).toBeInTheDocument();
    api.set(`POST ${API}/moves`, {});
    await answer('Save');
    await gone();
    expect(api.to(`POST ${API}/moves`).at(-1)!.body).toMatchObject({ item: 'i1', kind: 'used', store: 's1', quantity: 9 });
    await click('Bring to another store');
    await pick(/^To/, 'Shed');
    type(/^How much/, '2');
    await answer('Bring it there');
    await gone();
    expect(api.to(`POST ${API}/transfers`)[0]!.body).toMatchObject({ item: 'i1', from: 's1', to: 's2', quantity: 2 });
    await click('Goods in or out');
    await answer('Cancel');
    await gone();
    await click('Edit');
    expect(here()).toBe('/items/i1');
  });

  it('is nowhere at first', async () => {
    open(Stock, 'stock/i1', { [`GET ${API}/stock/i1`]: itemPage({ low: false, reorderAt: null, onHand: null }, { levels: [], moves: [] }) });
    expect(await screen.findByText('Nowhere yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Bring to another store' })).not.toBeInTheDocument();
    await click('Goods in or out');
    await answer('Save');
    expect(await screen.findByText('Choose the store.')).toBeInTheDocument();
  });

  it('checks what is written', () => {
    expect(checkForm(moveSchema, { kind: 'wasted', store: 's1', quantity: '0', cost: '', note: '' }).errors).toEqual({ quantity: 'Write how much, above 0.', note: 'Say what happened.' });
    expect(checkForm(transferSchema, { from: 's1', to: 's1', quantity: '1', note: '' }).errors).toEqual({ to: 'Choose another store.' });
  });
});

describe('stock counts', () => {
  it('start for a store', async () => {
    open(Counts, 'counts', { [`GET ${M}/counts`]: list(countPage().count), [`POST ${API}/counts`]: countPage(), [`GET ${API}/counts/c1`]: countPage() });
    fireEvent.click((await screen.findByText('Shop')).closest('tr')!);
    await waitFor(() => expect(here()).toBe('/counts/c1'));
    await click('All counts');
    await click('Count the stock');
    await answer('Cancel');
    await gone();
    await click('Count the stock');
    await pick(/^Store/, 'Shop');
    await answer('Start');
    await waitFor(() => expect(here()).toBe('/counts/c1'));
  });

  it('are written item by item and closed', async () => {
    const line = `POST ${API}/counts/c1/lines/n1`;
    const { api } = open(Counts, 'counts/c1', { [`GET ${API}/counts/c1`]: countPage(), [line]: {}, [`POST ${API}/counts/c1/close`]: refused('Somebody closed it.'), [`POST ${API}/counts/c1/cancel`]: {} });
    const field = await screen.findByLabelText('Counted: Rice');
    const write = (value: string) => { fireEvent.change(field, { target: { value } }); fireEvent.blur(field); };
    expect(screen.getByRole('button', { name: 'Close the count' })).toBeDisabled();
    write('-1');
    expect(screen.getByText('Use 0 or more.')).toBeInTheDocument();
    write('');
    expect(api.to(line)).toHaveLength(0);
    api.set(`GET ${API}/counts/c1`, countPage({}, { counted: 3.5, difference: -0.5 }));
    write('3.5');
    expect(await screen.findByText('-0.5 kg')).toBeInTheDocument();
    expect(api.to(line)[0]!.body).toEqual({ counted: 3.5 });
    api.set(line, refused('It is closed.'));
    write('');
    expect(await screen.findByText('It is closed.')).toBeInTheDocument();
    expect(api.to(line)[1]!.body).toEqual({ counted: null });
    await click('Close the count');
    expect(await screen.findByText('Somebody closed it.')).toBeInTheDocument();
    api.set(`GET ${API}/counts/c1`, countPage({ status: 'closed', lost: 25 }, { counted: 3.5, difference: -0.5 }));
    await click('Call it off');
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Call it off' })).not.toBeInTheDocument());
    expect(screen.queryByLabelText('Counted: Rice')).not.toBeInTheDocument();
    expect(screen.getByText('3.5')).toBeInTheDocument();
  });
});

describe('purchase orders', () => {
  it('are made for what runs low, or by hand', async () => {
    const { api } = open(Orders, 'purchase-orders', { [`GET ${M}/purchase-orders`]: list(orderPage().order), [`POST ${API}/orders/refill`]: { orders: [] }, [`POST ${API}/orders`]: orderPage(), [`GET ${API}/orders/o1`]: orderPage() });
    await click('Order what runs low');
    await waitFor(() => expect(api.to(`GET ${M}/purchase-orders`)).toHaveLength(2));
    fireEvent.click((await screen.findByText('PO1001')).closest('tr')!);
    await waitFor(() => expect(here()).toBe('/purchase-orders/o1'));
    await click('All orders');
    await click('New order');
    await screen.findByRole('button', { name: 'Save the draft' });
    await click('All orders');
    await click('New order');
    await pick(/^Supplier/, 'Farm');
    await pick(/^Item/, 'Rice (R1)');
    type(/^How much/, '10');
    await click('Add an item');
    expect(await screen.findByText('Item 2')).toBeInTheDocument();
    await click(/Remove.*2/);
    await click('Save the draft');
    await waitFor(() => expect(here()).toBe('/purchase-orders/o1'));
    expect(api.to(`POST ${API}/orders`)[0]!.body).toMatchObject({ supplier: 'p1', lines: [{ item: 'i1', quantity: 10 }] });
  });

  it('are sent, and goods come in', async () => {
    const at = `${API}/orders/o1`;
    const { api } = open(Orders, 'purchase-orders/o1', { [`GET ${at}`]: orderPage(), [`POST ${at}/cancel`]: refused('It is over.'), [`POST ${at}/send`]: {}, [`POST ${at}/receive`]: {} });
    await click('Cancel the order');
    expect(await screen.findByText('It is over.')).toBeInTheDocument();
    api.set(`GET ${at}`, orderPage({ status: 'sent', sentAt: '2026-12-24T10:00:00Z' }));
    await click('Send to the supplier');
    await click('Goods came');
    await answer('Cancel');
    await gone();
    await click('Goods came');
    const now = await screen.findByLabelText('Came now: Rice');
    expect(now).toHaveValue(6);
    expect(screen.getByLabelText('Came now: Salt')).toHaveValue(0);
    fireEvent.change(now, { target: { value: '' } });
    await answer('Take it in');
    expect(await screen.findByText('Write what came.')).toBeInTheDocument();
    fireEvent.change(now, { target: { value: '5' } });
    fireEvent.change(screen.getByLabelText('Came now: Salt'), { target: { value: '' } });
    type('Number on the bill', 'B-7');
    api.set(`GET ${at}`, orderPage({ status: 'received', receivedOn: '2026-12-25' }));
    await answer('Take it in');
    await gone();
    expect(api.to(`POST ${at}/receive`)[0]!.body).toEqual({ bill: 'B-7', last: false, lines: [{ line: 'n1', quantity: 5, price: 45 }, { line: 'n2', quantity: 0, price: 10 }] });
    expect(await screen.findByText('2026-12-25')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Goods came' })).not.toBeInTheDocument();
  });

  it('checks the lines', () => {
    const line = { item: 'i1', quantity: '1', price: '' };
    expect(checkForm(orderSchema, { supplier: 'p1', store: '', expectedOn: '', note: '', lines: [line, line] }).errors).toEqual({ lines: 'An item is there twice.' });
    expect(checkForm(receiveSchema, { bill: '', last: true, lines: [{ line: 'n1', quantity: '', price: '' }] }).errors).toEqual({});
  });
});

describe('the rules', () => {
  it('are saved', async () => {
    const rules = { belowZero: false, autoOrder: false, lowEmail: '', tellSuppliers: true, savedAt: '', savedBy: '' };
    const { api } = open(custom.settings!, 'settings', { [`GET ${API}/settings`]: rules, [`PUT ${API}/settings`]: rules });
    fireEvent.click(await screen.findByLabelText(/^Make drafts/));
    type('Send the list of what runs low to', 'ida@acme.com');
    await click('Save');
    await waitFor(() => expect(api.to(`PUT ${API}/settings`)[0]!.body).toEqual({ belowZero: false, autoOrder: true, lowEmail: 'ida@acme.com', tellSuppliers: true }));
  });
});
