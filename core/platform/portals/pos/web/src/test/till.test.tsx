/** What the counter does around a bill: payment by QR, bills on hold, refund requests, the log, prints and order changes. */
import { checkForm, mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';
import { Activity } from '../Activity.tsx';
import type { Order, OrderLine, QrState } from '../api.ts';
import { takeUp } from '../cart.ts';
import { Counter } from '../Counter.tsx';
import { FloorPage } from '../Floor.tsx';
import { GuestPage } from '../GuestPage.tsx';
import { Kitchen } from '../Kitchen.tsx';
import { MenuPage } from '../Menu.tsx';
import { Orders } from '../Orders.tsx';
import { moveSchema, takeOffSchema } from '../OrderView.tsx';
import { isPaid, Paid } from '../Paid.tsx';
import { RefundRequests } from '../RefundRequests.tsx';
import { installIdb } from './fakeIdb.ts';
import { API, cake, catalog, click, dialog, list, M, open, pick, press, record, rules, sale, shift, tea, type } from './fixtures.tsx';

const withQr = catalog({ rules: { ...rules, counterQr: true, autoReceipt: true } });
const till = (extra: Record<string, unknown> = {}) => ({ [`GET ${API}/catalog`]: withQr, [`GET ${API}/shifts/current`]: { shift: shift() }, ...extra });
const code = (more: Partial<QrState> = {}): QrState => ({ id: 'q1', status: 'waiting', url: '', amount: 105, sale: '', ...more });
const no = (status: number, error: string) => ({ status, body: { error } });
const print = vi.fn();

beforeEach(() => {
  localStorage.clear();
  installIdb();
  print.mockClear();
  vi.spyOn(window, 'print').mockImplementation(print);
});

describe('payment by QR at the counter', () => {
  it('shows the code and prints the bill once it is paid', async () => {
    const { api } = open(Counter, 'counter', till({ [`POST ${API}/qr`]: code(), [`GET ${API}/qr/q1`]: code({ status: 'open', url: 'https://pay.example/1' }) }));
    await press(/^Tea/);
    click('Pay by QR');
    expect(await screen.findByRole('img', { name: /^QR code to pay/ })).toBeInTheDocument();
    expect(api.to(`POST ${API}/qr`)[0]!.body).toMatchObject({ register: 'r1', lines: [{ item: 'i1', qty: 1 }], payments: [] });
    api.set(`GET ${API}/qr/q1`, code({ status: 'paid', sale: sale() }));
    expect(await screen.findByText('BILL-00001', {}, { timeout: 8000 })).toBeInTheDocument();
    expect(print).toHaveBeenCalledTimes(1);
    expect(screen.getByText('The cart is empty.')).toBeInTheDocument();
  });

  it('asks a manager first where the server wants one, and is taken back', async () => {
    const { api } = open(Counter, 'counter', till({
      [`POST ${API}/qr`]: no(428, "A manager's PIN is needed for a discount this big."), [`GET ${API}/qr/q1`]: code(), [`POST ${API}/qr/q1/end`]: no(502, 'Try again.'),
    }));
    await press(/^Tea/);
    click('Pay by QR');
    await pick(/^Manager$/, 'Mina');
    type(/^Manager's PIN/, '2468');
    api.set(`POST ${API}/qr`, code());
    fireEvent.click((await dialog()).getByRole('button', { name: 'Approve' }));
    expect(await screen.findByText('The code is being made.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/qr`)[1]!.body).toMatchObject({ approval: { staff: 'st2', pin: '2468' } });
    click('Take the code back');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    api.set(`POST ${API}/qr/q1/end`, code({ status: 'ended' }));
    click('Take the code back');
    await waitFor(() => expect(screen.queryByText(/^Scan to pay/)).toBeNull());
  });

  it('says when a code failed or cannot be made', async () => {
    const { api } = open(Counter, 'counter', till({ [`POST ${API}/qr`]: no(409, 'Open a shift on this register first.'), [`GET ${API}/qr/q1`]: code({ status: 'failed' }) }));
    await press(/^Tea/);
    click('Pay by QR');
    expect(await screen.findByText('Open a shift on this register first.')).toBeInTheDocument();
    api.set(`POST ${API}/qr`, code());
    click('Pay by QR');
    expect(await screen.findByText(/^The code could not be made/)).toBeInTheDocument();
    click('Close');
    await waitFor(() => expect(screen.queryByText(/^Scan to pay/)).toBeNull());
    expect(api.to(`POST ${API}/qr/q1/end`)).toHaveLength(0);
  });

  it('ends on a page that says thank you', () => {
    expect([isPaid('/paid'), isPaid('/o/acme/paid')]).toEqual([true, false]);
    render(<Paid />);
    expect(screen.getByRole('heading', { name: 'Thank you!' })).toBeInTheDocument();
  });
});

describe('bills on hold', () => {
  const held = { id: 'h1', values: { number: 'HOLD-1', label: 'Blue shirt', items: '1 × Tea', total: 105, heldBy: 'x', heldAt: '2026-12-22T10:00:00Z' } };
  const back = { lines: [{ item: 'i1', qty: 3, discount: 0 }, { item: 'gone', qty: 1, discount: 0 }], discount: { kind: 'percent' as const, value: 5 }, coupon: { code: 'ONE', percent: 10, minBill: 0, perGuest: 1 }, customer: { name: 'Ida', phone: '' } };

  it('are put aside and taken up again', async () => {
    const { api } = open(Counter, 'counter', till({ [`POST ${API}/holds`]: held, [`GET ${API}/holds`]: { holds: [held] }, [`POST ${API}/holds/h1/resume`]: back }));
    await press(/^Tea/);
    click('Hold');
    type(/^Known as/, 'Blue shirt');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Hold' }));
    await waitFor(() => expect(api.to(`POST ${API}/holds`)[0]!.body).toMatchObject({ label: 'Blue shirt', register: 'r1', lines: [{ item: 'i1', qty: 1 }] }));
    expect(await screen.findByText('The cart is empty.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    click('Bills on hold');
    await press('Take up');
    expect(await screen.findByText('Coupon ONE: 10% off, 1 for each phone number')).toBeInTheDocument();
    expect(await screen.findByText(/^1 item\(s\) of this bill are no longer on sale/, {}, { timeout: 15_000 })).toBeInTheDocument();
    expect(screen.getByLabelText(/^Discount %/)).toHaveValue('5');
    expect(screen.getByLabelText(/^Customer/)).toHaveValue('Ida');
    api.set(`POST ${API}/holds/h1/resume`, { ...back, lines: [{ item: 'i2', qty: 1, discount: 0 }], coupon: null, discount: null });
    click('Bills on hold');
    await press('Take up');
    expect(await screen.findByRole('button', { name: 'One more Cake' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'One more Tea' })).toBeNull();
  });

  it('are discarded, and one another till took up says so', async () => {
    const { api } = open(Counter, 'counter', till({ [`GET ${API}/holds`]: { holds: [held] }, [`POST ${API}/holds/h1/resume`]: no(409, 'This bill was already taken up.'), [`POST ${API}/holds/h1/discard`]: back }));
    await screen.findByText('The cart is empty.');
    click('Bills on hold');
    await press('Take up');
    expect(await screen.findByText('This bill was already taken up.')).toBeInTheDocument();
    api.set(`GET ${API}/holds`, { holds: [] });
    await press('Discard');
    expect(await screen.findByText('No bill is on hold.')).toBeInTheDocument();
    click('Close');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(takeUp({ ...back, coupon: null }, [tea]).gone).toBe(1);
  });

  it('take only what is not sold out', async () => {
    open(Counter, 'counter', till({ [`GET ${API}/catalog`]: catalog({ items: [tea, { ...cake, soldOut: true }] }) }));
    expect(await screen.findByRole('button', { name: /^Cake/ })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Pay by QR' })).toBeNull();
    type(/^Find or scan/, 'C1');
    fireEvent.keyDown(screen.getByLabelText(/^Find or scan/), { key: 'Enter' });
    expect(screen.getByText('The cart is empty.')).toBeInTheDocument();
  });
});

describe('refund requests', () => {
  const ask = (id: string, v: Record<string, unknown> = {}) => record(id, { bill: `BILL-${id}`, amount: 105, items: '1 × Tea', status: 'waiting', reason: 'defective', method: 'cash', askedBy: 'till@acme.com', askedAt: '2026-12-22T10:00:00Z', ...v });

  it('are approved or declined by a manager', async () => {
    const { api } = open(RefundRequests, 'refund-requests', {
      [`GET ${M}/refund-requests`]: list(ask('q1'), ask('q2', { status: 'failed', items: '', answeredBy: 'Mina', answer: 'The bank said no.' })), [`POST ${API}/refund-requests/q1/approve`]: {}, [`POST ${API}/refund-requests/q1/decline`]: {},
    });
    expect(await screen.findByText('Refused by the gateway')).toBeInTheDocument();
    expect(screen.getByText(/answered by Mina · The bank said no\./)).toBeInTheDocument();
    for (const [name, what] of [['Approve', 'approve'], ['Decline', 'decline']] as const) {
      fireEvent.click(await screen.findByRole('button', { name }));
      await pick(/^Approved by/, 'Mina');
      type(/^Manager's PIN/, '2468');
      fireEvent.click((await dialog()).getByRole('button', { name }));
      await waitFor(() => expect(api.to(`POST ${API}/refund-requests/q1/${what}`)[0]!.body).toEqual({ note: '', approval: { staff: 'st2', pin: '2468' } }));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    }
  });
});

describe('the activity log', () => {
  const line = { at: '2026-12-22T10:00:00Z', who: 'till@acme.com', about: 'sales', text: 'Made BILL-00001', record: 'sa1' };

  it('is read page by page, by subject and by person', async () => {
    const { api } = open(Activity, 'activity', { [`GET ${API}/activity`]: { lines: [line], next: 1234 } });
    expect(await screen.findByText('Made BILL-00001')).toBeInTheDocument();
    const last = () => Object.fromEntries(api.to(`GET ${API}/activity`).at(-1)!.query);
    click('Older');
    await waitFor(() => expect(last()).toMatchObject({ before: '1234' }));
    await press('Newer');
    await pick(/^About/, 'Orders');
    type(/^Done by/, 'a@acme.com ');
    await waitFor(() => expect(last()).toEqual({ about: 'orders', who: 'a@acme.com', before: '0' }));
  });

  it('is not for members', async () => {
    const { api } = open(Activity, 'activity', {}, 'member');
    expect(await screen.findByText('Only owners and admins read the activity log.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/activity`)).toHaveLength(0);
  });
});

describe('an open order', () => {
  const line = (id: string, more: Partial<OrderLine> = {}): OrderLine => ({ id, item: 'i1', name: 'Tea', variant: '', modifiers: [], qty: 2, price: 100, note: '', station: 'drinks', ticket: 'k1', sale: '', ...more });
  const off = { reason: 'other', note: '', by: 'till@acme.com', approvedBy: 'Mina', at: '2026-12-22T10:00:00Z' };
  const order = (more: Partial<Order> = {}): Order => ({
    id: 'o2', version: 3, values: { number: 'ORD-2', kind: 'dine-in', table: 't1', status: 'preparing', origin: 'counter', total: 200, coupon: 'TEN', payment: 'due', placedAt: '2026-12-22T10:00:00Z' },
    lines: [line('l1'), line('l2', { name: 'Cake', voided: off }), line('l3', { name: 'Soup', voided: { ...off, note: 'cold' } })], pay: null, ...more,
  });
  const O = `${API}/orders/o2`;
  const floor = { areas: [], tables: [{ id: 't1', name: 'T1', status: 'busy' }, { id: 't2', name: 'T2', status: 'free' }] };
  const routes = (o: Order) => ({ [`GET ${O}`]: o, [`GET ${API}/catalog`]: withQr, [`GET ${API}/floor`]: floor, [`POST ${O}/move`]: o, [`POST ${O}/lines/l1/void`]: o, [`POST ${O}/quote`]: { total: 200, due: 0 }, [`POST ${O}/bill`]: { sale: sale() } });

  it('moves to another table, and loses a sent item with a manager', async () => {
    expect(checkForm(moveSchema, { table: '' }).errors).toEqual({ table: 'Choose the table.' });
    expect(checkForm(takeOffSchema(2), { qty: '3', cause: '', note: '', staff: '', pin: '' }).errors).toEqual({ qty: 'At most 2', cause: 'Choose why.', staff: 'Choose the manager.', pin: 'Enter the PIN.' });
    const { api } = open(Orders, 'orders/o2', routes(order()));
    expect(await screen.findByText('Taken off by Mina')).toBeInTheDocument();
    expect(screen.getByText('Taken off by Mina: cold')).toBeInTheDocument();
    expect(screen.getByText('Coupon TEN')).toBeInTheDocument();
    click('Move to another table');
    await pick(/^Table/, 'T2 (free)');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(api.to(`POST ${O}/move`)[0]!.body).toEqual({ table: 't2' }));
    await press('Take off');
    type(/^How many/, '1');
    await pick(/^Why/, 'Changed their mind');
    await pick(/^Approved by/, 'Mina');
    type(/^Manager's PIN/, '2468');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Take off' }));
    await waitFor(() => expect(api.to(`POST ${O}/lines/l1/void`)[0]!.body).toEqual({ qty: 1, cause: 'changed-mind', note: '', approval: { staff: 'st2', pin: '2468' } }));
  });

  it('is paid by QR, or only billed when it was paid online', async () => {
    const { api, unmount } = open(Orders, 'orders/o2', { ...routes(order()), [`POST ${O}/qr`]: code(), [`GET ${API}/qr/q1`]: code({ status: 'paid', sale: sale() }) });
    await press('Bill');
    await press('Pay by QR');
    expect(await screen.findByText('Billed as BILL-00001.')).toBeInTheDocument();
    expect(api.to(`POST ${O}/qr`)[0]!.body).toEqual({ register: 'r1' });
    unmount();
    const paid = open(Orders, 'orders/o2', routes(order({ pay: { status: 'paid', url: '', amount: 200 } })));
    await press('Bill');
    paid.api.set(`POST ${O}/quote`, no(409, 'Open a shift on this register first.'));
    await press('Make the bill');
    expect(await screen.findByText('Open a shift on this register first.')).toBeInTheDocument();
    paid.api.set(`POST ${O}/quote`, { total: 200, due: 0 });
    await press('Make the bill');
    await waitFor(() => expect(paid.api.to(`POST ${O}/bill`)[0]!.body).toMatchObject({ register: 'r1', payments: [] }));
  });
});

describe('prints', () => {
  const ticket = (id: string, more: Record<string, unknown> = {}) => ({ id, number: `KOT-${id}`, order: 'o1', station: 'kitchen', status: 'new', items: ['2 × Pizza'], note: '', recalled: false, sentAt: '2026-12-22T10:00:00Z', minutes: 2, table: 'T1', ...more });
  const board = { tickets: [ticket('k1', { note: 'hot' }), ticket('k2', { status: 'ready' })], done: [ticket('k8', { status: 'done' })], stations: [{ value: 'kitchen', label: 'Kitchen' }], paper: '58' };

  it('a kitchen ticket, once by itself and again when asked', async () => {
    const paper: string[] = [];
    print.mockImplementation(() => { paper.push(document.body.textContent!); });
    open(Kitchen, 'kitchen', { [`GET ${API}/kitchen`]: board });
    fireEvent.click(await screen.findByRole('switch', { name: /^Print new tickets/ }));
    await waitFor(() => expect(paper).toHaveLength(1));
    expect(paper[0]).toContain('KOT-k1 · T1Kitchen');
    expect(paper[0]).not.toContain('PRINTED AGAIN');
    click('Print again');
    await waitFor(() => expect(paper).toHaveLength(2));
    expect(paper[1]).toContain('PRINTED AGAIN');
    fireEvent.click(within(screen.getByRole('list', { name: 'Done lately' })).getByRole('button', { name: 'Print' }));
    await waitFor(() => expect(JSON.parse(localStorage.getItem('pos.printed')!)).toEqual(['k1', 'k8']));
    click(/^Print new tickets/, 'switch');
    expect(localStorage.getItem('pos.autoprint')).toBe('no');
    expect(screen.getAllByRole('button', { name: 'Print again' })).toHaveLength(2);
  });

  it('the QR code of every table together', async () => {
    const all = { shop: 'Corner Cafe', tables: [{ url: 'https://pos.example/s/1', table: 'T1' }], missing: ['T2'] };
    const { api } = open(FloorPage, 'floor', { [`GET ${API}/floor`]: { areas: [], tables: [] }, [`GET ${API}/tables/qr`]: all });
    await press('Print all QR codes');
    expect(await screen.findByRole('img', { name: 'QR code of T1' })).toBeInTheDocument();
    expect(screen.getByText(/^No code yet for T2/)).toBeInTheDocument();
    click('Print');
    expect(print).toHaveBeenCalled();
    api.set(`GET ${API}/tables/qr`, { shop: '', tables: [], missing: [] });
    click('Back to the floor');
    await press('Print all QR codes');
    expect(await screen.findByText('Add a table to the floor first.')).toBeInTheDocument();
  });
});

describe('sold out', () => {
  it('is switched by everybody on the menu', async () => {
    const items = list(record('i1', { name: 'Tea', price: 20, diet: 'veg', onMenu: true }), record('i2', { name: 'Cake', price: 50, diet: 'egg', soldOut: true }));
    const { api } = open(MenuPage, 'menu', { [`GET ${M}/items`]: items, [`POST ${API}/items/i1/sold-out`]: {}, [`POST ${API}/items/i2/sold-out`]: {} }, 'member');
    expect(await screen.findByRole('img', { name: 'Vegetarian' })).toBeInTheDocument();
    click('Sold out');
    await waitFor(() => expect(api.to(`POST ${API}/items/i1/sold-out`)[0]!.body).toEqual({ soldOut: true }));
    click('Back in stock');
    await waitFor(() => expect(api.to(`POST ${API}/items/i2/sold-out`)[0]!.body).toEqual({ soldOut: false }));
  });
});

describe('a guest at a table', () => {
  const LINK = '/api/t/tok';
  const item = { id: 'i1', name: 'Tea', description: '', price: 100, category: 'general', station: '', onMenu: true, photo: '', from: '', to: '', now: true, variants: [], modifiers: [], diet: 'veg', soldOut: false, rating: { average: 4.5, count: 2 } };
  const coupon = { code: 'TEN', description: 'For lunch', percent: 10, minBill: 50, auto: false, perGuest: 1 };
  const page = {
    kind: 'table', org: { name: 'Acme' }, page: {
      shop: 'Corner Cafe', table: { id: 't1', name: 'T1' }, ordering: true, payOnline: false, currency: 'INR', calls: [], asked: [],
      menu: { categories: [{ value: 'general', label: 'General' }], items: [item, { ...item, id: 'i2', name: 'Cake', diet: '', soldOut: true, rating: null }], currency: 'INR', rating: { average: 4, count: 9 } },
      coupons: [coupon, { ...coupon, code: 'AUTO', description: '', minBill: 0, perGuest: 0, auto: true }, { ...coupon, code: 'BIG', minBill: 5000 }],
      orders: [{ id: 'o1', number: 'ORD-1', status: 'billed', total: 90, payment: 'billed', rating: 5, coupon: 'TEN', billed: true, lines: [], pay: null }],
    },
  };

  it('sees marks, stars and what is sold out, uses a coupon and saves the bill', async () => {
    const files: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { files.push(b); return 'blob:x'; }, revokeObjectURL: () => undefined }));
    const api = mockApi({ [`GET ${LINK}`]: page, [`POST ${LINK}`]: { name: 'BILL-1.pdf', pdf: btoa('%PDF') } });
    render(<GuestPage token="tok" />);
    expect(await screen.findByText('★ 4.0 (9)')).toBeInTheDocument();
    expect(screen.getByText('★ 4.5 (2)')).toBeInTheDocument();
    expect(screen.getByText('Sold out')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Vegetarian' })).toBeInTheDocument();
    click('Download the bill');
    await waitFor(() => expect(files).toHaveLength(1));
    api.set(`POST ${LINK}`, no(409, 'This bill was voided.'));
    click('Download the bill');
    expect(await screen.findByText('This bill was voided.')).toBeInTheDocument();
    expect(files).toHaveLength(1);
    click('Add');
    await press('Add to the order');
    const box = within(await screen.findByLabelText('Coupons'));
    expect(box.getByText('For lunch · from ₹50.00 · 1 for each phone number')).toBeInTheDocument();
    const use = box.getAllByRole('button', { name: 'Use it' });
    expect(use[2]).toBeDisabled();
    api.set(`POST ${LINK}`, no(422, 'Write the phone number first.'));
    fireEvent.click(use[0]!);
    expect(await screen.findByText('Write the phone number first.')).toBeInTheDocument();
    type(/^WhatsApp number/, '9000000000');
    api.set(`POST ${LINK}`, { code: 'TEN', percent: 10, minBill: 50 });
    fireEvent.click(use[0]!);
    expect(await screen.findByText('TEN takes 10% off. It shows on your bill.')).toBeInTheDocument();
    click('Close');
    type(/^Coupon code/, 'big');
    api.set(`POST ${LINK}`, { code: 'BIG', percent: 10, minBill: 5000 });
    click('Apply');
    expect(await screen.findByText(/^BIG takes 10% off once the order comes to/)).toBeInTheDocument();
    type(/^Your name/, 'Ida');
    click('Place the order');
    await waitFor(() => expect(api.to(`POST ${LINK}`).at(-1)!.body).toMatchObject({ action: 'order', coupon: 'BIG', phone: '9000000000' }));
  });
});
