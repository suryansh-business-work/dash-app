import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { address, click, dialog, home, open, parcel, SHOP, type } from '../test/fixtures.tsx';
import { GiftCardsPage } from './GiftCardsPage.tsx';
import type { GiftOrder } from './GiftOrders.tsx';

vi.mock('react-chartjs-2', () => import('../test/charts.tsx'));

const AT = '2026-12-01T10:00:00Z';
const order = (change: Partial<GiftOrder> = {}): GiftOrder => ({
  id: 'GIFT-1001', purchase: 'GIFT-1001', createdAt: AT, fromName: 'Asha', fromEmail: 'asha@example.com', cards: 2, amount: 1000, paid: true, method: 'card',
  delivery: 'email', status: 'sent', sendOn: null, to: 'Bela', ...change,
});
const item = { id: 'g1', number: 'GIFT-1001', amount: 500, status: 'active', toName: 'Bela', toEmail: 'bela@example.com', last4: 'WXYZ', delivery: 'email', delivered: 'sent', sendOn: null };
const paper = { ...item, id: 'g2', number: 'GIFT-1001-2', toName: '', toEmail: '', last4: null, delivery: 'print', delivered: 'printed' };
const LIST = `GET ${SHOP}/gift-card-orders`;
const ONE = `GET ${SHOP}/gift-card-orders/GIFT-1001`;
const RESEND = `POST ${SHOP}/gift-card-orders/GIFT-1001/resend`;
const show = (role: 'admin' | 'member' = 'admin') => open(<GiftCardsPage title="Gift cards" />, '/o/acme/gift-cards/orders', role);

describe('gift card orders', () => {
  test('are listed by status, read, and their codes sent again', async () => {
    const api = mockApi({
      [LIST]: { items: [order(), order({ id: 'GIFT-1002', purchase: 'GIFT-1002', fromName: '', fromEmail: '', delivery: 'print', status: 'printed', paid: false, method: null })], total: 2 },
      [ONE]: { ...order({ delivery: 'mixed', sendOn: '2026-12-24' }), items: [item, paper], canResend: true, parcel: null }, [RESEND]: {},
    });
    show();
    expect(await screen.findByText('GIFT-1001')).toBeInTheDocument();
    expect(screen.getByText('The shop')).toBeInTheDocument();
    expect(screen.getAllByText('On paper').length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole('tab', { name: 'Printed, not sold' }));
    await waitFor(() => expect(api.to(LIST).some((c) => c.query.get('status') === 'printed')).toBe(true));
    fireEvent.click(screen.getByRole('tab', { name: 'All' }));
    fireEvent.click(await screen.findByText('GIFT-1001'));
    const box = await dialog();
    expect(await within(box).findByText(/Email and paper · 2 cards/)).toBeInTheDocument();
    expect(within(box).getByText(/paid \(card\)/)).toBeInTheDocument();
    expect(within(box).getByText(/From Asha \(asha@example.com\), goes out on 2026-12-24/)).toBeInTheDocument();
    expect(within(box).getByText(/to Bela \(bela@example.com\)/)).toBeInTheDocument();
    expect(within(box).getByText(/code ends WXYZ/)).toBeInTheDocument();
    click('Send the codes again', box);
    click('Cancel', await dialog());
    expect(api.to(RESEND)).toHaveLength(0);
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    fireEvent.click(await screen.findByRole('button', { name: 'Send the codes again' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Send again' }));
    await waitFor(() => expect(api.to(RESEND)).toHaveLength(1));
    expect(await screen.findByText('The codes are on their way.')).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: 'Close' }));
    click('All gift cards');
    expect(address()).toBe('/o/acme/gift-cards');
  });

  test('a member reads an order without sending it again; a plain one says less', async () => {
    mockApi({
      [LIST]: { items: [order()], total: 1 },
      [ONE]: { ...order({ fromName: '', fromEmail: '', paid: false, method: null }), items: [{ ...item, toName: '', last4: null }], canResend: true, parcel: null },
    });
    show('member');
    fireEvent.click(await screen.findByText('GIFT-1001'));
    const box = await dialog();
    expect(await within(box).findByText(/not paid/)).toBeInTheDocument();
    expect(within(box).getByText('From the shop')).toBeInTheDocument();
    expect(within(box).getByText(/to bela@example.com \(bela@example.com\)/)).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Send the codes again' })).not.toBeInTheDocument();
  });

  test('a courier takes the cards on paper to somebody', async () => {
    const step = (what: string) => `POST ${SHOP}/gift-card-orders/GIFT-1001/parcel/${what}`;
    const one = (change: Parameters<typeof parcel>[0], more = {}) => ({
      ...order({ delivery: 'print', status: 'sold' }), items: [paper], canResend: false, parcel: { ...parcel({ number: 'GIFT-1001', size: { weight: 100, length: 22, width: 16, height: 1 }, ...change }), to: { ...home, name: '' }, email: '', ...more },
    });
    const sent = { to: home, email: 'bela@example.com' };
    const rates = [{ courier: '7', name: 'Fast', price: 60, days: 2, cod: false, recommended: true }];
    const api = mockApi({
      [LIST]: { items: [order()], total: 1 }, [ONE]: one({ can: { rates: true } }),
      [step('rates')]: one({ can: { rates: true, book: true }, prices: { currency: 'EUR', rates } }, sent), [step('book')]: one({ status: 'booked', courier: 'Fast', can: { track: true } }, sent),
    });
    show();
    fireEvent.click(await screen.findByText('GIFT-1001'));
    fireEvent.click(await screen.findByRole('button', { name: 'Ask couriers for prices' }));
    const box = await screen.findByRole('dialog', { name: 'Ask couriers for prices' });
    expect(within(box).getByText(/Weigh and measure the packed envelope/)).toBeInTheDocument();
    type('Name on the parcel', 'Bela Shah', box);
    type('Email', 'bela@example.com', box);
    click('Ask for prices', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Book Fast' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Book the courier' }));
    expect(await screen.findByRole('button', { name: 'Where is it?' })).toBeInTheDocument();
    expect(api.to(step('rates'))[0]!.body).toEqual({ parcel: { weight: 100, length: 22, width: 16, height: 1 }, address: { ...home, name: 'Bela Shah' }, email: 'bela@example.com' });
    expect(api.to(step('book'))[0]!.body).toEqual({ courier: '7' });
  });

  test('open from the gift cards', async () => {
    mockApi({ [`GET ${SHOP}/gift-cards`]: { items: [], total: 0, figures: {}, on: true }, [LIST]: { items: [], total: 0 } });
    open(<GiftCardsPage title="Gift cards" />, '/o/acme/gift-cards');
    fireEvent.click(await screen.findByRole('button', { name: 'Orders' }));
    expect(await screen.findByText('No gift card orders here.')).toBeInTheDocument();
    expect(address()).toBe('/o/acme/gift-cards/orders');
  });
});
