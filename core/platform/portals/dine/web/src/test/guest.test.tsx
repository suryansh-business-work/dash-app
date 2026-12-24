import { mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor } from '@testing-library/react';
import type { TablePage } from '../api.ts';
import { GuestPage, tableOf } from '../Guest.tsx';
import { click, menu, refused, type } from './fixtures.tsx';

const at = { org: 'acme', code: 'abcdefabcdef' };
const T = '/api/public/dine/acme/table/abcdefabcdef';
const page = (change: Partial<TablePage> = {}): TablePage => ({ ...menu, table: { name: 'T1', call: '' }, payOnline: true, currency: 'INR', orders: [], ...change });
const order = { id: 'o1', number: 'D1001', status: 'preparing', items: '1 × Cola', total: 59, due: 59, page: null };

function visit(routes: Record<string, unknown>) {
  const api = mockApi(routes);
  return { api, ...render(<GuestPage at={at} />) };
}

describe('the page of a table', () => {
  it('opens from the address of a QR code only', () => {
    expect(tableOf('/t/acme/abcdefabcdef')).toEqual(at);
    expect(tableOf('/o/acme/orders')).toBeNull();
  });

  it('orders and calls the staff', async () => {
    const { api } = visit({ [`GET ${T}`]: page({ table: { name: 'T1', call: 'water' } }), [`POST ${T}/orders`]: refused('Casa is closed now.'), [`POST ${T}/call`]: { call: 'bill' } });
    expect(await screen.findByRole('heading', { name: 'Casa' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask for water' })).toBeDisabled();
    await click('Ask for the bill');
    expect(await screen.findByText('The staff knows.')).toBeInTheDocument();
    await click('Close');
    expect(screen.queryByText('The staff knows.')).not.toBeInTheDocument();
    await click('Add Cola');
    await click('Add it');
    await screen.findByLabelText('Your name');
    type('Your name', 'Bo');
    await click('Order');
    expect(await screen.findByText('Casa is closed now.')).toBeInTheDocument();
    api.set(`POST ${T}/orders`, order);
    api.set(`GET ${T}`, page({ orders: [{ ...order, status: 'placed' }] }));
    await click('Order');
    expect(await screen.findByText('Your order is with the staff.')).toBeInTheDocument();
    expect(api.to(`POST ${T}/orders`).at(-1)!.body).toMatchObject({ guestName: 'Bo', lines: [{ dish: 'd2', quantity: 1, choices: [], note: '' }] });
    expect(await screen.findByText('Waiting for the staff')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pay online' })).not.toBeInTheDocument();
  });

  it('pays online', async () => {
    const { api } = visit({ [`GET ${T}`]: page({ orders: [order, { ...order, id: 'o2', number: 'D1002', status: 'served', due: 0 }], restaurant: { ...menu.restaurant, open: false } }), [`POST ${T}/pay/o1`]: refused('Pay at the restaurant.') });
    expect(await screen.findByText(/It opens at 10:00/)).toBeInTheDocument();
    expect(screen.getByText('With tax: ₹59.00, paid')).toBeInTheDocument();
    await click('Pay online');
    expect(await screen.findByText('Pay at the restaurant.')).toBeInTheDocument();
    api.set(`POST ${T}/pay/o1`, { status: 'waiting' });
    api.set(`GET ${T}`, page({ orders: [{ ...order, page: { status: 'open', url: 'https://pay.test/1' } }] }));
    await click('Pay online');
    await waitFor(async () => expect(await screen.findByRole('link', { name: 'Pay ₹59.00' })).toHaveAttribute('href', 'https://pay.test/1'));
  });

  it('says when a code is over or the server is away', async () => {
    const { unmount } = visit({});
    expect(await screen.findByText(/no longer in use/)).toBeInTheDocument();
    unmount();
    visit({ [`GET ${T}`]: { status: 500, body: { error: 'x' } } });
    expect(await screen.findByText(/could not be opened/)).toBeInTheDocument();
  });
});
