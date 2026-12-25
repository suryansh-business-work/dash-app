import { checkForm, mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';
import type { Board } from '../api.ts';
import { GuestPage, guestSchema, pickSchema, publicToken, rateSchema, type OfferView, type TableView } from '../GuestPage.tsx';
import { isKitchen, KitchenDevice, pairSchema } from '../KitchenDevice.tsx';
import { pick, type } from './fixtures.tsx';

const LINK = '/api/t/tok';
const tea = {
  id: 'i1', name: 'Tea', description: '', price: 100, category: 'general', station: 'drinks', onMenu: true, photo: '', from: '', to: '', now: true,
  variants: [{ name: 'Small', price: 0 }, { name: 'Large', price: 20 }], modifiers: [{ name: 'Honey', price: 5 }],
};
const cake = { ...tea, id: 'i2', name: 'Cake', description: 'Chocolate', price: 250, variants: [], modifiers: [] };
const served = { id: 'o1', number: 'ORD-00001', status: 'served', total: 100, payment: 'due', rating: null, lines: [{ name: 'Tea', qty: 1, note: 'hot' }, { name: 'Soup', qty: 1, note: '' }], pay: null };
const view = (more: Partial<TableView> = {}): TableView => ({
  shop: 'Corner Cafe', table: { id: 't1', name: 'T1' }, ordering: true, payOnline: true, currency: 'INR',
  menu: { categories: [{ value: 'general', label: 'General' }, { value: 'drinks', label: 'Drinks' }], items: [tea, cake], currency: 'INR' },
  calls: [{ value: 'waiter', label: 'Call a waiter' }, { value: 'bill', label: 'The bill, please' }], asked: ['bill'],
  orders: [
    served,
    { ...served, id: 'o2', number: 'ORD-00002', status: 'billed', payment: 'online', rating: 4, lines: [] },
    { ...served, id: 'o3', number: 'ORD-00003', status: 'placed', lines: [] },
    { ...served, id: 'o4', number: 'ORD-00004', status: 'open', rating: null, lines: [], pay: { status: 'open', url: 'https://pay.example/1' } },
  ],
  ...more,
});
const table = (more: Partial<TableView> = {}) => ({ kind: 'table', org: { name: 'Acme' }, page: view(more) });
const body = (api: ReturnType<typeof mockApi>) => api.to(`POST ${LINK}`).map((c) => c.body);

describe('what guests fill in', () => {
  it('is checked', () => {
    expect(publicToken('/s/abc_D-1')).toBe('abc_D-1');
    expect(publicToken('/o/acme/live')).toBeNull();
    expect(checkForm(pickSchema, { variant: '', modifiers: [], qty: '0', note: '' }).errors).toEqual({ qty: 'Enter 1 or more' });
    expect(checkForm(guestSchema, { name: '', phone: 'x', guests: '0', note: '' }).errors).toEqual({
      name: 'Tell us your name.', phone: 'Use a phone number like +91 98765 43210.', guests: 'Enter 1 or more',
    });
    expect(checkForm(rateSchema, { rating: '', note: '' }).errors).toEqual({ rating: 'Choose the stars.' });
    expect(checkForm(pairSchema, { org: 'Acme Co', code: '12' }).errors).toEqual({ org: 'Use the short name from the address, like acme.', code: 'The code is 8 digits.' });
    expect(checkForm(pairSchema, { org: '', code: '' }).errors).toEqual({ org: 'Enter the short name of your organization.', code: 'Enter the code.' });
    expect(isKitchen('/kitchen')).toBe(true);
    expect(isKitchen('/o/acme/kitchen')).toBe(false);
  });
});

describe('a table QR page', () => {
  it('orders from the menu with a size and extras', async () => {
    const api = mockApi({ [`GET ${LINK}`]: table(), [`POST ${LINK}`]: { order: 'o5', number: 'ORD-00005' } });
    render(<GuestPage token="tok" />);
    expect(await screen.findByRole('heading', { name: 'Corner Cafe' })).toBeInTheDocument();
    expect(screen.getByText('Chocolate')).toBeInTheDocument();
    expect(screen.queryByText('Drinks')).not.toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Add' })[0]!);
    await pick(/^Size/, /^Large/);
    fireEvent.click(screen.getByRole('checkbox', { name: /^Honey/ }));
    type(/^How many/, '2');
    fireEvent.click(screen.getByRole('button', { name: 'Add to the order' }));
    expect(await screen.findByText('2 × Tea (Large) + Honey')).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Add' })[1]!);
    fireEvent.click(await screen.findByRole('button', { name: 'Back' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Add' })[1]!);
    fireEvent.click(await screen.findByRole('button', { name: 'Add to the order' }));
    expect(await screen.findByText('1 × Cake')).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Remove' })[1]!);
    expect(screen.queryByText('1 × Cake')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Place the order' }));
    expect(await screen.findByText('Tell us your name.')).toBeInTheDocument();
    type(/^Your name/, 'Ida');
    fireEvent.click(screen.getByRole('button', { name: 'Place the order' }));
    expect(await screen.findByText('Your order is sent. The staff will confirm it.')).toBeInTheDocument();
    expect(body(api)[0]).toEqual({ action: 'order', name: 'Ida', phone: '', guests: 2, note: '', coupon: '', lines: [{ item: 'i1', qty: 2, variant: 'Large', modifiers: ['Honey'], note: '' }] });
  });

  it('calls the staff, pays online and rates the order', async () => {
    const open = vi.fn();
    vi.stubGlobal('open', open);
    const api = mockApi({ [`GET ${LINK}`]: table(), [`POST ${LINK}`]: { call: 'r1' } });
    render(<GuestPage token="tok" />);
    expect(await screen.findByRole('button', { name: 'The bill, please (asked)' })).toBeDisabled();
    expect(screen.getByText('1 × Tea (hot)')).toBeInTheDocument();
    expect(screen.getByText('Paid online. Thank you!')).toBeInTheDocument();
    expect(screen.getByText('You rated it ★★★★')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Call a waiter' }));
    expect(await screen.findByText('Call a waiter: the staff is told.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    api.set(`POST ${LINK}`, { status: 'waiting', url: '' });
    fireEvent.click(screen.getByRole('button', { name: 'Pay online' }));
    expect(await screen.findByText(/payment page is being made/)).toBeInTheDocument();
    api.set(`POST ${LINK}`, { status: 'open', url: 'https://pay.example/2' });
    fireEvent.click(screen.getByRole('button', { name: 'Pay online again' }));
    await waitFor(() => expect(open).toHaveBeenCalledWith('https://pay.example/2', '_self'));
    api.set(`POST ${LINK}`, { rating: 5 });
    const rate = within(screen.getByRole('form', { name: 'Rate your order' }));
    fireEvent.mouseDown(rate.getByRole('combobox', { name: /^How was it/ }));
    fireEvent.click(await screen.findByRole('option', { name: '★★★★★' }));
    fireEvent.change(await screen.findByLabelText(/^Tell us more/), { target: { value: 'Lovely' } });
    fireEvent.click(rate.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(body(api).at(-1)).toEqual({ action: 'rate', order: 'o1', rating: 5, note: 'Lovely' }));
    expect(body(api).slice(0, 3)).toEqual([{ action: 'call', kind: 'waiter' }, { action: 'pay', order: 'o1' }, { action: 'pay', order: 'o4' }]);
  });

  it('says what went wrong, and sends guests to the staff when ordering is off', async () => {
    const api = mockApi({ [`GET ${LINK}`]: table({ ordering: false, payOnline: false, menu: null }), [`POST ${LINK}`]: { status: 409, body: { error: 'Please order with the staff.' } } });
    render(<GuestPage token="tok" />);
    expect(await screen.findByText('Please order with the staff.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pay online' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Call a waiter' }));
    await waitFor(() => expect(screen.getAllByText('Please order with the staff.')).toHaveLength(2));
    expect(screen.queryByText(/the staff is told/)).not.toBeInTheDocument();
    api.set(`GET ${LINK}`, table());
  });

  it('keeps quiet when paying fails', async () => {
    mockApi({ [`GET ${LINK}`]: table(), [`POST ${LINK}`]: { status: 409, body: { error: 'Please pay at the counter.' } } });
    render(<GuestPage token="tok" />);
    fireEvent.click(await screen.findByRole('button', { name: 'Pay online' }));
    expect(await screen.findByText('Please pay at the counter.')).toBeInTheDocument();
    expect(screen.queryByText(/payment page is being made/)).not.toBeInTheDocument();
  });

  it('says why a link does not open', async () => {
    const api = mockApi({ [`GET ${LINK}`]: { status: 410, body: { error: 'Expired', status: 'expired' } } });
    const says = async (text: RegExp) => {
      const { unmount } = render(<GuestPage token="tok" />);
      expect(await screen.findByText(text)).toBeInTheDocument();
      unmount();
    };
    await says(/This link has expired/);
    api.set(`GET ${LINK}`, { status: 404, body: null });
    await says(/not valid any more/);
    api.set(`GET ${LINK}`, { status: 500, body: { error: 'x' } });
    await says(/could not be opened/);
    api.set(`GET ${LINK}`, () => { throw new TypeError('Failed to fetch'); });
    await says(/could not be opened/);
  });
});

describe('an offer opened from its email', () => {
  const offer = (more: Partial<OfferView> = {}) => ({
    kind: 'offer', org: { name: 'Acme' },
    page: { shop: 'Corner Cafe', title: 'Milk supply', kind: 'Contract', party: 'Dairy Co', amount: 1200, counterAmount: null, terms: 'Net 30', validUntil: '2026-12-31', status: 'draft', currency: 'INR', ...more },
  });

  it('is accepted once', async () => {
    const api = mockApi({ [`GET ${LINK}`]: offer(), [`POST ${LINK}`]: { status: 'accepted' } });
    render(<GuestPage token="tok" />);
    expect(await screen.findByText('Net 30')).toBeInTheDocument();
    expect(screen.getByText('Open until 2026-12-31')).toBeInTheDocument();
    api.set(`GET ${LINK}`, offer({ status: 'accepted' }));
    fireEvent.click(screen.getByRole('button', { name: 'Accept' }));
    expect(await screen.findByText('This offer is accepted.')).toBeInTheDocument();
    expect(body(api)).toEqual([{ answer: 'accept' }]);
  });

  it('says when an answer is not taken', async () => {
    mockApi({ [`GET ${LINK}`]: offer({ status: 'countered', counterAmount: 1100, terms: '', validUntil: '' }), [`POST ${LINK}`]: { status: 410, body: { error: 'This link is used.' } } });
    render(<GuestPage token="tok" />);
    fireEvent.click(await screen.findByRole('button', { name: 'Decline' }));
    expect(await screen.findByText('This link is used.')).toBeInTheDocument();
    expect(screen.getByText(/Contract for Dairy Co: .*1,100/)).toBeInTheDocument();
  });
});

const P = '/api/public/pos/acme';
const ticket = { id: 'k1', number: 'KOT-1', order: 'o1', station: 'kitchen', status: 'new', items: ['1 × Pizza'], note: '', recalled: false, sentAt: '', minutes: 1, table: 'T1' };
const board = (device: Board['device']): Board => ({ tickets: [ticket], done: [], stations: [{ value: 'kitchen', label: 'Kitchen' }, { value: 'drinks', label: 'Drinks' }], paper: '80', device });

describe('a kitchen display', () => {
  beforeEach(() => localStorage.clear());

  it('pairs with a code and bumps its station', async () => {
    const api = mockApi({ [`POST ${P}/pair`]: { token: 'dev-tok', name: 'Kitchen screen', device: 'd1' }, [`GET ${P}/device/kitchen`]: board({ name: 'Kitchen screen', station: 'kitchen' }), [`POST ${P}/device/tickets/k1/bump`]: {} });
    render(<KitchenDevice />);
    type(/^Organization/, 'acme');
    type(/^Code/, '12345678');
    fireEvent.click(screen.getByRole('button', { name: 'Pair' }));
    expect(await screen.findByText('Kitchen screen')).toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem('pos.kitchen')!)).toEqual({ org: 'acme', token: 'dev-tok', name: 'Kitchen screen' });
    expect(await screen.findByText('1 × Pizza')).toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: /^Station/ })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    await waitFor(() => expect(api.to(`POST ${P}/device/tickets/k1/bump`)).toHaveLength(1));
    expect(api.to(`POST ${P}/pair`)[0]!.body).toEqual({ code: '12345678' });
    fireEvent.click(screen.getByRole('button', { name: 'Unpair' }));
    expect(await screen.findByRole('button', { name: 'Pair' })).toBeInTheDocument();
  });

  it('chooses a station when it has none, and says what went wrong', async () => {
    localStorage.setItem('pos.kitchen', JSON.stringify({ org: 'acme', token: 'dev-tok', name: 'Pass' }));
    const api = mockApi({ [`GET ${P}/device/kitchen`]: board({ name: 'Pass', station: '' }), [`POST ${P}/device/tickets/k1/bump`]: { status: 409, body: { error: 'This ticket is done.' } } });
    render(<KitchenDevice />);
    await pick(/^Station/, 'Drinks');
    await waitFor(() => expect(api.to(`GET ${P}/device/kitchen`).at(-1)!.query.get('station')).toBe('drinks'));
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    expect(await screen.findByText('This ticket is done.')).toBeInTheDocument();
    api.set(`POST ${P}/device/tickets/k1/bump`, {});
    api.set(`GET ${P}/device/kitchen`, new Response('oops', { status: 502 }));
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    expect(await screen.findByText('This did not work. Please try again.')).toBeInTheDocument();
    api.set(`GET ${P}/device/kitchen`, { status: 401, body: { error: 'Pair again.' } });
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    expect(await screen.findByRole('button', { name: 'Pair' })).toBeInTheDocument();
    expect(localStorage.getItem('pos.kitchen')).toBeNull();
  });

  it('says when a code is wrong', async () => {
    mockApi({ [`POST ${P}/pair`]: { status: 401, body: { error: 'This code is not right, or it has expired.' } } });
    render(<KitchenDevice />);
    type(/^Organization/, 'acme');
    type(/^Code/, '12345678');
    fireEvent.click(screen.getByRole('button', { name: 'Pair' }));
    expect(await screen.findByText('This code is not right, or it has expired.')).toBeInTheDocument();
  });
});
