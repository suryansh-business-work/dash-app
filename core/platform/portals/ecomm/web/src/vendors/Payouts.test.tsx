import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click, dialog, open, page, SHOP, type } from '../test/fixtures.tsx';
import { AT, seller } from '../test/vendors.tsx';
import { SellerPage } from './SellerPage.tsx';
import { SellersPage } from './SellersPage.tsx';
import type { Owed, Payout } from './types.ts';

vi.mock('react-chartjs-2', () => import('../test/charts.tsx'));

const line = { id: 'o1', number: 'ORD-1001', at: AT, sales: 200, commission: 20, payout: 180 };
const owed = (change: Partial<Owed> = {}): Owed => ({ orders: [line], count: 1, sales: 200, commission: 20, net: 180, ...change });
const payout = (change: Partial<Payout> = {}): Payout => ({
  id: 'p1', number: 'SP-1001', vendor: 's1', vendorName: 'Zed Ceramics', payeeEmail: 'sofia@acme.com', orders: [line], count: 1, sales: 200, commission: 20, fee: 5, net: 175,
  currency: 'INR', from: AT, until: AT, status: 'pending', reference: '', note: '', createdBy: 'olga@acme.com', createdAt: AT, paidAt: null, finance: '',
  history: [{ at: AT, by: 'olga@acme.com', kind: 'created', text: 'Made and sent to Finance' }], ...change,
});
const list = <T,>(items: T[]) => ({ ...page(items), counts: {} });

describe('seller payouts for staff', () => {
  const GET = `GET ${SHOP}/vendor-payouts`;
  const ONE = `GET ${SHOP}/vendor-payouts/p1`;
  const MARK = `POST ${SHOP}/vendor-payouts/p1/status`;

  test('an admin pays a seller what is owed', async () => {
    const api = mockApi({ [`GET ${SHOP}/vendors`]: list([seller()]), [`GET ${SHOP}/vendors/s1`]: seller({ profile: { ...seller().profile, logo: 'https://zed.example/logo.png' } }), [`GET ${SHOP}/vendors/s1/owed`]: owed(), [`POST ${SHOP}/vendors/s1/payouts`]: payout() });
    open(<SellersPage title="Sellers" />, '/o/acme/sellers?selectedtab=sellers');
    fireEvent.click(await screen.findByText('Zed Ceramics'));
    click('Change', await dialog());
    const change = await dialog();
    expect(within(change).getByLabelText(/^Address of the logo/)).toHaveValue('https://zed.example/logo.png');
    click('Cancel', change);
    click('Pay out', await dialog());
    const box = await dialog();
    expect(await within(box).findByText(/Owed now: ₹180.00 for 1 delivered orders/)).toBeInTheDocument();
    expect(within(box).getByText(/ORD-1001/)).toBeInTheDocument();
    type(/^Fee the shop keeps/, '5', box);
    type(/^What the seller reads/, 'December', box);
    click('Pay out', box);
    await waitFor(() => expect(api.to(`POST ${SHOP}/vendors/s1/payouts`)).toHaveLength(1));
    expect(api.to(`POST ${SHOP}/vendors/s1/payouts`)[0]!.body).toEqual({ fee: 5, until: '', note: 'December' });
    click('Pay out', await dialog());
    const again = await dialog();
    api.set(`GET ${SHOP}/vendors/s1/owed`, owed({ orders: [], count: 0, net: 0 }));
    click('Pay out', again);
    await waitFor(() => expect(api.to(`POST ${SHOP}/vendors/s1/payouts`)).toHaveLength(2));
    expect(api.to(`POST ${SHOP}/vendors/s1/payouts`)[1]!.body).toEqual({ fee: 0, until: '', note: '' });
  });

  test('payouts are listed, read and moved on', async () => {
    const api = mockApi({ [GET]: list([payout()]), [ONE]: payout({ note: 'December' }), [MARK]: {} });
    open(<SellersPage title="Sellers" />, '/o/acme/sellers?selectedtab=payouts');
    fireEvent.click(await screen.findByText('SP-1001'));
    let box = await dialog();
    expect(within(box).getByText('December')).toBeInTheDocument();
    expect(within(box).getByText('Made and sent to Finance')).toBeInTheDocument();
    click('Paid', box);
    box = await dialog();
    click('Paid', box);
    expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
    type(/^Reference of the transfer/, 'UTR9', box);
    api.set(ONE, payout({ status: 'paid', reference: 'UTR9', paidAt: AT }));
    click('Paid', box);
    await waitFor(() => expect(api.to(MARK)).toHaveLength(1));
    expect(api.to(MARK)[0]!.body).toEqual({ status: 'paid', reference: 'UTR9', note: '' });
    box = await dialog();
    await waitFor(() => expect(within(box).getByText(/Reference: UTR9, paid/)).toBeInTheDocument());
    expect(within(box).queryByRole('button', { name: 'Cancel the payout' })).not.toBeInTheDocument();
    api.set(ONE, payout({ status: 'odd', reference: 'R1' }));
    click('Close', box);
    fireEvent.click(await screen.findByText('SP-1001'));
    box = await dialog();
    expect(await within(box).findByText('Reference: R1')).toBeInTheDocument();
    click('Close', box);
    api.set(ONE, payout({ status: 'failed' }));
    fireEvent.click(await screen.findByText('SP-1001'));
    box = await dialog();
    click('Cancel the payout', box);
    box = await dialog();
    click('Cancel the payout', box);
    await waitFor(() => expect(api.to(MARK)).toHaveLength(2));
    expect(api.to(MARK)[1]!.body).toEqual({ status: 'cancelled', reference: '', note: '' });
    click('Close', await dialog());
    fireEvent.click(screen.getByRole('tab', { name: 'Paid' }));
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('status')).toBe('paid'));
  });
});

describe('seller payouts for the seller', () => {
  test('a seller sees what is owed and their own payouts', async () => {
    mockApi({
      [`GET ${SHOP}/seller`]: seller(), [`GET ${SHOP}/seller/owed`]: owed({ orders: [], count: 0, net: 0 }),
      [`GET ${SHOP}/seller/payouts`]: list([payout({ status: 'processing' })]), [`GET ${SHOP}/seller/payouts/p1`]: payout({ status: 'processing', orders: [] }),
    });
    open(<SellerPage title="My seller pages" />, '/o/acme/seller?selectedtab=payouts', 'member');
    expect(await screen.findByText('0 delivered orders not paid out yet')).toBeInTheDocument();
    fireEvent.click(await screen.findByText('SP-1001'));
    const box = await dialog();
    expect(within(box).getByText('No delivered order waits for a payout.')).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Paid' })).not.toBeInTheDocument();
  });
});
