import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click, dialog, open, page, SHOP, type } from '../test/fixtures.tsx';
import { AT, seller } from '../test/vendors.tsx';
import type { Bank } from './Bank.tsx';
import { SellerPage } from './SellerPage.tsx';
import { SellersPage } from './SellersPage.tsx';

vi.mock('react-chartjs-2', () => import('../test/charts.tsx'));

const bank = (change: Partial<Bank> = {}): Bank => ({
  holder: 'Sofia Zed', bank: 'City Bank', code: 'CITI0001', last4: '9012', status: 'verified', registeredName: 'SOFIA ZED', note: '', by: 'sofia@acme.com', checkedAt: AT, ...change,
});
const list = <T,>(items: T[]) => ({ ...page(items), counts: {} });

describe('the bank account of a seller', () => {
  test('a seller gives it and reads how the check went', async () => {
    const MINE = `${SHOP}/seller/bank`;
    const api = mockApi({ [`GET ${SHOP}/seller`]: seller(), [`GET ${SHOP}/seller/owed`]: { orders: [], count: 0, sales: 0, commission: 0, net: 0 }, [`GET ${SHOP}/seller/payouts`]: list([]), [`GET ${MINE}`]: null, [`PUT ${MINE}`]: bank() });
    open(<SellerPage title="My seller pages" />, '/o/acme/seller?selectedtab=payouts', 'member');
    expect(await screen.findByText('No bank account given yet.')).toBeInTheDocument();
    click('Give the bank account');
    let box = await dialog();
    click('Save and check', box);
    expect(await within(box).findAllByText('Fill this in.')).toHaveLength(3);
    type(/^Name on the account/, 'Sofia Zed', box);
    type(/^Bank code/, 'CITI0001', box);
    type(/^Account number/, '123456789012', box);
    api.set(`GET ${MINE}`, bank());
    click('Save and check', box);
    await waitFor(() => expect(api.to(`PUT ${MINE}`)).toHaveLength(1));
    expect(api.to(`PUT ${MINE}`)[0]!.body).toEqual({ holder: 'Sofia Zed', bank: '', code: 'CITI0001', number: '123456789012' });
    expect(await screen.findByText('Saved. The bank confirmed the account.')).toBeInTheDocument();
    expect(await screen.findByText('Sofia Zed · City Bank · CITI0001 · ending 9012')).toBeInTheDocument();
    expect(screen.getByText('Name at the bank: SOFIA ZED')).toBeInTheDocument();
    api.set(`PUT ${MINE}`, bank({ status: 'unchecked', registeredName: '', note: 'Not allowed.' }));
    click('Change the bank account');
    box = await dialog();
    expect(within(box).getByLabelText(/^Name on the account/)).toHaveValue('Sofia Zed');
    type(/^Account number/, '123456789012', box);
    click('Save and check', box);
    expect(await screen.findByText('Saved, but the account is not confirmed.')).toBeInTheDocument();
  });

  test('staff read it in the seller and a manager changes it; a problem says so', async () => {
    const THEIRS = `${SHOP}/vendors/s1/bank`;
    const api = mockApi({ [`GET ${SHOP}/vendors`]: list([seller()]), [`GET ${SHOP}/vendors/s1`]: seller(), [`GET ${THEIRS}`]: bank({ status: 'mismatch', bank: '', note: 'The bank has this account in the name of B KUMAR.' }) });
    open(<SellersPage title="Sellers" />, '/o/acme/sellers?selectedtab=sellers');
    fireEvent.click(await screen.findByText('Zed Ceramics'));
    const box = await dialog();
    expect(await within(box).findByText('The bank has this account in the name of B KUMAR.')).toBeInTheDocument();
    expect(within(box).getByText('Sofia Zed · CITI0001 · ending 9012')).toBeInTheDocument();
    expect(within(box).getByRole('button', { name: 'Change the bank account' })).toBeInTheDocument();
    click('Close', box);
    api.set(`GET ${THEIRS}`, { status: 500, body: { error: 'Broken.' } });
    fireEvent.click(await screen.findByText('Zed Ceramics'));
    expect(await within(await dialog()).findByText('Broken.')).toBeInTheDocument();
  });
});
