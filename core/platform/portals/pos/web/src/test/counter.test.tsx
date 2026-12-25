import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { vi } from 'vitest';
import { Counter } from '../Counter.tsx';
import { custom } from '../custom.tsx';
import { named } from '../common.tsx';
import { approveSchema, openSchema, paySchema } from '../Dialogs.tsx';
import { enqueue } from '../queue.ts';
import { API, catalog, click, dialog, M, open, pick, press, sale, shift, type } from './fixtures.tsx';
import { installIdb, type FakeIdb } from './fakeIdb.ts';

const ready = (extra: Record<string, unknown> = {}) => ({ [`GET ${API}/catalog`]: catalog(), [`GET ${API}/shifts/current`]: { shift: shift() }, ...extra });
const tea = () => press(/^Tea/);
let idb: FakeIdb;

beforeEach(() => {
  localStorage.clear();
  idb = installIdb();
  vi.spyOn(window, 'print').mockImplementation(() => undefined);
});

describe('what the counter checks', () => {
  it('takes a payment that fits the bill, and a PIN of digits', () => {
    expect(checkForm(paySchema(100), { type: 'cash', amount: '100', tendered: '', reference: '', restType: '' }).errors).toEqual({});
    expect(checkForm(paySchema(100), { type: '', amount: '0', tendered: '', reference: '', restType: '' }).errors).toMatchObject({ type: 'Choose how it is paid.', amount: 'Enter an amount above 0' });
    expect(checkForm(paySchema(100), { type: 'cash', amount: '150', tendered: '', reference: '', restType: '' }).errors).toEqual({ amount: 'This is more than the bill.' });
    expect(checkForm(paySchema(100), { type: 'cash', amount: '60', tendered: '', reference: '', restType: '' }).errors).toEqual({ restType: 'Choose how the rest is paid.' });
    expect(checkForm(paySchema(100), { type: 'cash', amount: '100', tendered: '50', reference: '', restType: '' }).errors).toEqual({ tendered: 'Cash given must be at least the amount.' });
    expect(checkForm(paySchema(100), { type: 'cash', amount: '', tendered: '5', reference: '', restType: '' }).errors).not.toEqual({});
    expect(checkForm(paySchema(100), { type: 'cash', amount: '100', tendered: '0', reference: '', restType: '' }).errors).toEqual({});
    expect(checkForm(approveSchema, { staff: '', pin: '12' }).errors).toEqual({ staff: 'Choose the manager.', pin: 'A PIN is 4 to 8 digits.' });
    expect(checkForm(openSchema, { staff: '', pin: '', openingCash: '' }).errors).toMatchObject({ staff: 'Choose who is at the counter.', pin: 'Enter your PIN.', openingCash: 'Count the cash in the drawer.' });
  });

});

describe('the pages', () => {
  it('are all named, and a value without a name is shown as it is', () => {
    expect(Object.keys(custom)).toEqual(['activity', 'counter', 'devices', 'floor', 'kitchen', 'live', 'menu', 'offers', 'orders', 'poster', 'refund-requests', 'report', 'requests', 'sales', 'shifts', 'staff', 'settings']);
    expect(named([{ value: 'a', label: 'A' }], 'b')).toBe('b');
    expect(named([{ value: 'a', label: 'A' }], 'a')).toBe('A');
  });
});

describe('the counter', () => {
  it('shows what is on sale, finds items and scans a code', async () => {
    open(Counter, 'counter', ready());
    expect(await screen.findByText('The cart is empty.')).toBeInTheDocument();
    await tea();
    type(/^Find or scan/, 'cak');
    expect(screen.queryByRole('button', { name: /^Tea/ })).toBeNull();
    type(/^Find or scan/, 'nothing');
    expect(screen.getByText('No item matches.')).toBeInTheDocument();
    type(/^Find or scan/, 'c1');
    fireEvent.keyDown(screen.getByLabelText(/^Find or scan/), { key: 'Enter' });
    expect(screen.getByRole('button', { name: 'One more Cake' })).toBeInTheDocument();
    type(/^Find or scan/, 'zzz');
    fireEvent.keyDown(screen.getByLabelText(/^Find or scan/), { key: 'Enter' });
    fireEvent.keyDown(screen.getByLabelText(/^Find or scan/), { key: 'a' });
    expect(screen.getByLabelText(/^Find or scan/)).toHaveValue('zzz');
  });

  it('says so when nothing is on sale or no register exists', async () => {
    open(Counter, 'counter', ready({ [`GET ${API}/catalog`]: catalog({ items: [], registers: [] }) }));
    expect(await screen.findByText('No item is on sale yet. Add items under Catalog.')).toBeInTheDocument();
    expect(screen.getByText('Add a register under Setup first.')).toBeInTheDocument();
  });

  it('counts the cart, a discount and a coupon, and takes cash with change', async () => {
    const { api } = open(Counter, 'counter', ready({ [`POST ${API}/sales`]: sale(), [`GET ${API}/coupon`]: { code: 'TEN', percent: 10, minBill: 0 } }));
    await tea();
    click(/^Tea/);
    click('One more Tea');
    click('One less Tea');
    await press(/^Cake/);
    expect(screen.getByText(/^Total/)).toHaveTextContent('460');
    type(/^Discount %/, '10');
    expect(screen.getByText(/^Discount −/)).toBeInTheDocument();
    type(/^Discount %/, '0');
    type(/^Coupon/, 'TEN');
    click('Apply');
    expect(await screen.findByText('Coupon TEN: 10% off')).toBeInTheDocument();
    fireEvent.click(screen.getByTestId('CancelIcon'));
    expect(screen.queryByText('Coupon TEN: 10% off')).toBeNull();
    type(/^Customer/, 'Ida');
    type(/^Phone/, '9999');
    click(/^Charge/);
    type(/^Amount/, '460');
    type(/^Cash given/, '500');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    expect(await screen.findByText('BILL-00001')).toBeInTheDocument();
    expect(api.to(`POST ${API}/sales`)[0]!.body).toMatchObject({
      register: 'r1', coupon: '', customer: { name: 'Ida' }, lines: [{ item: 'i1', qty: 2, price: 100, discount: 0 }, { item: 'i2', qty: 1, price: 250, discount: 0 }],
      payments: [{ type: 'cash', amount: 460, tendered: 500 }],
    });
    click('Print');
    expect(window.print).toHaveBeenCalled();
    click('New sale');
    expect(screen.getByText('The cart is empty.')).toBeInTheDocument();
    await tea();
    click(/^Charge/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    await screen.findByText('BILL-00001');
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('still opens the payment when no way to pay is set up', async () => {
    open(Counter, 'counter', ready({ [`GET ${API}/catalog`]: catalog({ paymentTypes: [] }) }));
    await tea();
    click(/^Charge/);
    expect(await dialog()).toBeTruthy();
  });

  it('refuses a coupon the server refuses', async () => {
    open(Counter, 'counter', ready({ [`GET ${API}/coupon`]: { status: 422, body: { error: 'This coupon has been used up.' } } }));
    await tea();
    type(/^Coupon/, 'OLD');
    click('Apply');
    expect(await screen.findByText('This coupon has been used up.')).toBeInTheDocument();
  });

  it('splits a bill between two ways to pay', async () => {
    const { api } = open(Counter, 'counter', ready({ [`POST ${API}/sales`]: sale() }));
    await tea();
    click(/^Charge/);
    type(/^Amount/, '60');
    await pick(/^The rest is paid with/, 'UPI');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    await screen.findByText('BILL-00001');
    expect(api.to(`POST ${API}/sales`)[0]!.body).toMatchObject({ payments: [{ type: 'cash', amount: 60 }, { type: 'upi', amount: 45 }] });
  });

  it('asks a manager when the server wants one, then sends the bill with the PIN', async () => {
    let calls = 0;
    const { api } = open(Counter, 'counter', ready({ [`POST ${API}/sales`]: () => (++calls === 1 ? { status: 428, body: { error: "A manager's PIN is needed for a discount this big." } } : sale()) }));
    await tea();
    click(/^Charge/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    await pick(/^Manager$/, 'Mina');
    type(/^Manager's PIN/, '2468');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Approve' }));
    await screen.findByText('BILL-00001');
    expect(api.to(`POST ${API}/sales`)[1]!.body).toMatchObject({ approval: { staff: 'st2', pin: '2468' } });
    expect(api.to(`POST ${API}/sales`)[0]!.body).not.toHaveProperty('approval');
  });

  it('closes the approval and the payment when they are given up', async () => {
    open(Counter, 'counter', ready({ [`POST ${API}/sales`]: { status: 428, body: { error: 'A manager is needed.' } } }));
    await tea();
    click(/^Charge/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    await screen.findByText('A manager is needed');
    fireEvent.click((await dialog()).getByRole('button', { name: /^Cancel/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('keeps a bill on the device while the browser is offline, and says so on the receipt', async () => {
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const { api } = open(Counter, 'counter', ready());
    await tea();
    click(/^Charge/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    expect(await screen.findByText(/Saved on this device/)).toBeInTheDocument();
    expect(idb.rows.size).toBe(1);
    expect(api.to(`POST ${API}/sales`)).toHaveLength(0);
    expect(screen.getByText(/^OFFLINE-/)).toBeInTheDocument();
  });

  it('keeps a bill when the connection fails in the middle, but not a discount that needs a manager', async () => {
    open(Counter, 'counter', ready({ [`POST ${API}/sales`]: () => { throw new TypeError('Failed to fetch'); } }));
    await tea();
    type(/^Discount %/, '50');
    click(/^Charge/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    expect(await screen.findByText(/needs a connection/)).toBeInTheDocument();
    expect(idb.rows.size).toBe(0);
    fireEvent.click((await dialog()).getByRole('button', { name: /^Cancel/ }));
    type(/^Discount %/, '5');
    click(/^Charge/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    expect(await screen.findByText(/Saved on this device/)).toBeInTheDocument();
    expect(idb.rows.size).toBe(1);
  });

  it('shows what the server refused in the payment', async () => {
    open(Counter, 'counter', ready({ [`POST ${API}/sales`]: { status: 409, body: { error: 'Open a shift on this register first.' } } }));
    await tea();
    click(/^Charge/);
    fireEvent.click((await dialog()).getByRole('button', { name: 'Complete the sale' }));
    expect(await screen.findByText('Open a shift on this register first.')).toBeInTheDocument();
  });

  it('opens a shift with a PIN and the cash in the drawer', async () => {
    const { api } = open(Counter, 'counter', ready({ [`GET ${API}/shifts/current`]: { shift: null }, [`POST ${API}/shifts`]: shift() }));
    await press('Open a shift');
    fireEvent.click((await dialog()).getByRole('button', { name: /^Cancel/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Open a shift');
    await pick(/^Cashier/, 'Carl');
    type(/^PIN/, '1357');
    type(/^Cash in the drawer/, '100');
    api.set(`GET ${API}/shifts/current`, { shift: shift() });
    fireEvent.click((await dialog()).getByRole('button', { name: 'Open' }));
    expect(await screen.findByText(/Shift open since/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/shifts`)[0]!.body).toEqual({ register: 'r1', staff: 'st1', pin: '1357', openingCash: 100 });
  });

  it('remembers the register that was chosen', async () => {
    open(Counter, 'counter', ready());
    await tea();
    await pick(/^Register/, 'Till 2');
    expect(localStorage.getItem('pos.register.acme')).toBe('r2');
  });

  it('sends the bills that waited, warns about changed prices, and keeps refused ones to look at', async () => {
    await enqueue('acme', { clientId: 'a1', register: 'r1', lines: [{ item: 'i1', qty: 1, price: 90, discount: 0 }], coupon: '', payments: [{ type: 'cash', amount: 90 }], customer: { name: '', phone: '', email: '' } });
    await enqueue('acme', { clientId: 'b2', register: 'r1', lines: [], coupon: '', payments: [], customer: { name: '', phone: '', email: '' } });
    await enqueue('acme', { clientId: 'c3', register: 'r1', lines: [], coupon: '', payments: [], customer: { name: '', phone: '', email: '' } });
    const answer = (call: { body: unknown }) => {
      const id = (call.body as { clientId: string }).clientId;
      if (id === 'a1') return sale({}, { detail: { ...sale().detail, warnings: ['Tea was sold at 90 and now costs 100.'] } });
      if (id === 'b2') return { status: 409, body: { error: 'Open a shift on this register first.' } };
      throw new TypeError('Failed to fetch');
    };
    const { api } = open(Counter, 'counter', ready({ [`POST ${API}/sales`]: answer }));
    await press('Send now');
    expect(await screen.findByText('Tea was sold at 90 and now costs 100.')).toBeInTheDocument();
    expect(await screen.findByText(/A saved bill was refused: Open a shift/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/sales`)[0]!.body).toMatchObject({ offline: true, clientId: 'a1' });
    expect(screen.getByText('1 bill(s) wait for a connection.')).toBeInTheDocument();
    window.dispatchEvent(new Event('online'));
    await waitFor(() => expect(api.to(`POST ${API}/sales`)).toHaveLength(4));
    click('Discard');
    await waitFor(() => expect(idb.rows.size).toBe(1));
  });

  it('sends several waiting bills when the connection returns', async () => {
    const bill = (clientId: string) => ({ clientId, register: 'r1', lines: [], coupon: '', payments: [], customer: { name: '', phone: '', email: '' } });
    await enqueue('acme', bill('a1'));
    await enqueue('acme', bill('a2'));
    const { api } = open(Counter, 'counter', ready({ [`POST ${API}/sales`]: sale() }));
    await screen.findByText('2 bill(s) wait for a connection.');
    window.dispatchEvent(new Event('online'));
    expect(await screen.findByText('2 bills sent.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/sales`)).toHaveLength(2);
  });
});

describe('the counter without the server', () => {
  it('uses the catalogue kept on the device', async () => {
    localStorage.setItem('pos.catalog.acme', JSON.stringify(catalog()));
    open(Counter, 'counter', { [`GET ${API}/catalog`]: { status: 500, body: { error: 'down' } } });
    await tea();
    expect(screen.getByText('No connection: bills are kept on this device and sent later.')).toBeInTheDocument();
    expect(screen.queryByText('No shift is open on this register.')).toBeNull();
  });

  it('needs a connection the first time', async () => {
    open(Counter, 'counter', { [`GET ${API}/catalog`]: { status: 500, body: { error: 'down' } } });
    expect(await screen.findByText(/The first time needs a connection/)).toBeInTheDocument();
    expect(M).toBeTruthy();
  });
});
