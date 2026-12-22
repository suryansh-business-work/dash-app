import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';
import type { Advice, Quote } from '../api.ts';
import { Counter, intakeSchema, quoteOf } from '../counter/Counter.tsx';
import { API, click, dialog, here, item, M, open, order, pick, press, record, refused, type } from './fixtures.tsx';

const quote = (change: Partial<Quote> = {}): Quote => ({
  pieces: [
    { line: 0, garment: 'g1', service: 's1', fabric: '', price: 100, weightKg: 0.5, covered: false, garmentName: 'Shirt', serviceName: 'Wash and iron', fabricName: '' },
    { line: 0, garment: 'g1', service: 's1', fabric: 'f1', price: 0, weightKg: 0.5, covered: true, garmentName: 'Shirt', serviceName: 'Wash and iron', fabricName: 'Silk' },
  ],
  weightKg: 1, subtotal: 200, quotaValue: 100, discount: 0, total: 100, hours: 48, package: { piecesLeft: 9, kgLeft: 0 }, ...change,
});
const taken = (due = 150) => ({ order: order({ due }), items: [item('i1', { express: true }), item('i2')] });

/** Chooses a branch and the first line's garment and service. */
async function line() {
  await pick(/^Branch/, 'Andheri');
  await pick(/^Garment/, 'Shirt');
  await pick(/^Service/, 'Wash and iron');
}

async function customer() {
  fireEvent.mouseDown(screen.getByRole('combobox', { name: /^Customer/ }));
  fireEvent.click(await screen.findByRole('option', { name: 'Ida Moe' }));
}

describe('what the counter checks', () => {
  it('needs a customer, a branch and a garment with its service', () => {
    const empty = { who: 'known', customer: '', branch: '', items: [], express: false, usePackage: true, method: 'cash' };
    expect(checkForm(intakeSchema, empty).errors).toMatchObject({ customer: 'Find the customer, or add a new one.', branch: 'Choose the branch.', items: 'Add at least one garment.' });
    const fresh = { ...empty, who: 'new', name: '', phone: '', items: [{ garment: '', service: '', qty: '0' }] };
    expect(checkForm(intakeSchema, fresh).errors).toMatchObject({
      name: 'Write the customer’s name.', phone: 'A phone number finds them next time.', 'items.0.garment': 'Choose a garment.', 'items.0.service': 'Choose a service.', 'items.0.qty': 'Use 1 to 100 pieces.',
    });
  });

  it('asks a price only when every line is chosen', () => {
    const v = { who: 'new', customer: 'c1', branch: 'b1', items: [{ garment: 'g1', service: 's1', fabric: '', qty: '', weightKg: '2', color: ' Blue ', brand: '', remarks: [] }], express: true, usePackage: false, discount: '' };
    expect(quoteOf(v as never)).toEqual({ customer: '', branch: 'b1', items: [{ garment: 'g1', service: 's1', fabric: '', qty: 1, weightKg: 2, color: 'Blue', brand: '', remarks: [] }], express: true, usePackage: false, discount: 0 });
    expect(quoteOf({ ...v, branch: '' } as never)).toBeNull();
  });
});

describe('the counter', () => {
  it('prices what is chosen and takes in an order for a known customer', async () => {
    const { api } = open(Counter, 'counter', { [`POST ${API}/quote`]: quote(), [`POST ${API}/orders`]: taken() });
    expect(screen.getByText('Choose the branch, the garments and their services to see the price.')).toBeInTheDocument();
    await customer();
    await line();
    const price = await screen.findByRole('status', { name: 'Price' });
    expect(within(price).getByText('In package')).toBeInTheDocument();
    expect(within(price).getByText('9 pieces, 0 kg')).toBeInTheDocument();
    expect(within(price).getByText('Shirt · Wash and iron · Silk')).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('Stain'));
    type(/^Weight in kg/, '1');
    type('Colour', 'Blue');
    type('Discount', '10');
    type('Paid now', '50');
    type('Deliver at', '2026-12-25T10:00');
    click('Take in');
    await waitFor(() => expect(api.to(`POST ${API}/orders`)).toHaveLength(1));
    expect(api.to(`POST ${API}/orders`)[0]!.body).toMatchObject({
      customer: 'c1', branch: 'b1', items: [{ garment: 'g1', service: 's1', qty: 1, weightKg: 1, color: 'Blue', remarks: ['stain'] }], usePackage: true, discount: 10, paid: 50, method: 'cash',
      deliveryAt: new Date('2026-12-25T10:00').toISOString(),
    });
    expect(await screen.findByText(/Order AND1024 is taken in: 2 pieces, .*150.* still to pay\./)).toBeInTheDocument();
    expect(screen.getAllByText('EXPRESS')).toHaveLength(1);
    const print = vi.fn();
    vi.stubGlobal('print', print);
    click('Print tags');
    expect(print).toHaveBeenCalled();
    click('Open the order');
    expect(here()).toBe('/orders/o1');
  });

  it('takes in an order for a new customer, paid in full, and starts the next one', async () => {
    const { api } = open(Counter, 'counter', { [`POST ${API}/quote`]: quote({ package: null, pieces: quote().pieces.slice(0, 1) }), [`POST ${API}/orders`]: { order: order({ due: 0, dueAt: undefined, pieces: 1 }), items: [item('i1')] } }, 'member');
    click('A new customer', 'radio');
    expect(screen.queryByLabelText('Discount')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Use the customer’s package')).not.toBeInTheDocument();
    type(/^Name/, 'Ben Roy');
    fireEvent.change(screen.getByRole('textbox', { name: /^Phone/ }), { target: { value: '9876543210' } });
    type('Email', 'ben@example.com');
    await line();
    expect(await screen.findByText('No package')).toBeInTheDocument();
    click('Take in');
    await waitFor(() => expect(api.to(`POST ${API}/orders`)).toHaveLength(1));
    const body = api.to(`POST ${API}/orders`)[0]!.body as Record<string, unknown>;
    expect(body).toMatchObject({ customer: '', newCustomer: { name: 'Ben Roy', email: 'ben@example.com', address: '' }, paid: 0, deliveryAt: '' });
    expect(String((body.newCustomer as { phone: string }).phone)).toContain('9876543210');
    expect(await screen.findByText(/1 piece, .*nothing left to pay\./)).toBeInTheDocument();
    click('Take in the next order');
    expect(await screen.findByRole('button', { name: 'Take in' })).toBeInTheDocument();
  });

  it('shows why a price cannot be given, and what the server says about a line', async () => {
    open(Counter, 'counter', {
      [`POST ${API}/quote`]: refused('Weigh the shirts.'), [`POST ${API}/orders`]: refused('Check the garments.', { 'items.0': 'Weigh the shirts first.' }),
    });
    await customer();
    await line();
    expect(await screen.findByText('Weigh the shirts.')).toBeInTheDocument();
    click('Take in');
    expect(await screen.findByText('Weigh the shirts first.')).toBeInTheDocument();
  });

  it('keeps the newest price when an older one comes late', async () => {
    let late: (value: Quote) => void = () => {};
    let calls = 0;
    open(Counter, 'counter', {
      [`POST ${API}/quote`]: () => {
        calls += 1;
        return calls === 1 ? new Promise<Quote>((resolve) => { late = resolve; }) : quote({ total: 777 });
      },
    });
    await line();
    await waitFor(() => expect(calls).toBe(1));
    type(/^Pieces/, '2');
    expect(await screen.findByText(/To pay: .*777/)).toBeInTheDocument();
    late(quote({ total: 111 }));
    await new Promise((r) => { setTimeout(r, 50); });
    expect(screen.queryByText(/To pay: .*111/)).not.toBeInTheDocument();
  });

  it('asks AI for care advice about a garment', async () => {
    const advice: Advice = { stages: ['washing', 'ironing'], maxTemp: 30, warnings: ['Colours may run.'], customerNote: 'Wash it apart.' };
    const { api } = open(Counter, 'counter', { [`POST ${API}/care`]: advice, [`GET ${M}/garments`]: { items: [record('g1', { name: 'Shirt' })], total: 1, page: 1, pageSize: 200 } });
    expect(screen.getByRole('button', { name: 'AI care advice' })).toBeDisabled();
    await pick(/^Garment/, 'Shirt');
    click('AI care advice');
    const d = await dialog();
    expect(await d.findByText('Colours may run.')).toBeInTheDocument();
    expect(d.getByText(/30 °C/)).toBeInTheDocument();
    expect(d.getByText('Tell the customer: Wash it apart.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/care`)[0]!.body).toEqual({ garment: 'g1', fabric: '', remarks: [], notes: '' });
    fireEvent.keyDown(d.getByRole('heading', { name: 'Care advice' }), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when care advice says little, or is not available', async () => {
    const { api } = open(Counter, 'counter', { [`POST ${API}/care`]: { stages: [], maxTemp: 0, warnings: [], customerNote: '' } });
    await pick(/^Garment/, 'Shirt');
    click('AI care advice');
    expect(await (await dialog()).findByText(/None named/)).toBeInTheDocument();
    expect(screen.queryByText(/Hottest wash/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.calls.length = 0;
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ error: 'AI is off.' }), { status: 503 })));
    click('AI care advice');
    expect(await screen.findByText(/AI care advice is not available now\. AI is off\./)).toBeInTheDocument();
  });

  it('shows a waiting price while advice loads', async () => {
    open(Counter, 'counter', { [`POST ${API}/care`]: () => new Promise(() => {}) });
    await pick(/^Garment/, 'Shirt');
    await press('AI care advice');
    expect(await screen.findByLabelText('Asking for advice')).toBeInTheDocument();
  });
});
