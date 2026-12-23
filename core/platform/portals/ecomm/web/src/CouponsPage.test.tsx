import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Coupon } from './api.ts';
import { CouponsPage } from './CouponsPage.tsx';
import { click, dialog, M, open, page, pick, search, SHOP, type } from './test/fixtures.tsx';

const ONE = `${SHOP}/coupons/k1`;
const LIST = `GET ${M('coupons')}`;
const row = record({ code: 'TEN', discountPct: 10, validFrom: '2026-12-01', validUntil: '2026-12-31', maxUses: 50, minOrder: 100 }, { id: 'k1' });
const coupon = (change: Partial<Coupon> = {}): Coupon => ({ record: row, rules: { products: [], categories: [], brands: [], collections: [] }, mostOff: 0, firstOrder: false, forAll: true, orders: 3, sales: 900, given: 90, ...change });
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const show = async (data: unknown, ready: string, role: 'admin' | 'member' = 'admin') => {
  const api = mockApi({ [LIST]: page([row]), [`GET ${ONE}`]: data });
  open(<CouponsPage title="Coupons" />, '/o/acme/coupons', role);
  fireEvent.click(await screen.findByText('TEN'));
  // The dialog of the coupon takes the place of the one that waits for it.
  await screen.findByText(ready);
  return { api, box: await dialog() };
};

test('a manager says what a coupon counts for', async () => {
  const { api, box } = await show(coupon({ rules: { products: [{ id: 'p1', name: 'Mug' }], categories: [], brands: [], collections: [] }, mostOff: 15, forAll: false }), '3 of 50');
  expect(within(box).getByText('3 of 50')).toBeInTheDocument();
  expect(within(box).getByText('10%')).toBeInTheDocument();
  expect(within(box).getByLabelText(/Takes off at most/)).toHaveValue('15');
  api.set(`GET ${M('brands')}`, page([record({ name: 'Indigo' }, { id: 'b1' })]));
  await pick('Brands', 'ind', 'Indigo', box);
  expect(api.to(`GET ${M('brands')}`).at(-1)!.query.get('pageSize')).toBe('25');
  api.set(`GET ${M('collections')}`, { status: 500, body: { error: 'Broken.' } });
  search('Collections', 'x', box);
  fireEvent.mouseDown(within(box).getByRole('combobox', { name: 'Collections' }));
  expect(await screen.findByText('Broken.')).toBeInTheDocument();
  fireEvent.blur(within(box).getByRole('combobox', { name: 'Collections' }));
  type(/Takes off at most/, '', box);
  fireEvent.click(within(box).getByLabelText('Only for a customer’s first order'));
  api.set(`PUT ${ONE}`, { status: 422, body: { error: 'Look again.', fields: { products: 'One of them is gone.' } } });
  click('Save', box);
  expect(await within(box).findByText('One of them is gone.')).toBeInTheDocument();
  api.set(`PUT ${ONE}`, coupon());
  click('Save', box);
  await gone();
  expect(api.to(`PUT ${ONE}`)[1]!.body).toEqual({ products: ['p1'], categories: [], brands: ['b1'], collections: [], mostOff: '0', firstOrder: true });
  await waitFor(() => expect(api.to(LIST)).toHaveLength(2));
});

test('one that takes off as much as it likes', async () => {
  const { box } = await show(coupon(), '3 of 50');
  expect(within(box).getByLabelText(/Takes off at most/)).toHaveValue('');
});

test('a member reads it', async () => {
  const rules = { products: [], categories: [{ id: 'c1', name: 'Kitchen' }, { id: 'c2', name: 'Garden' }], brands: [], collections: [] };
  const any = record({ code: 'TEN', discountPct: 10 }, { id: 'k1' });
  const { box } = await show(coupon({ record: any, rules, forAll: false, mostOff: 15, firstOrder: true }), 'Kitchen, Garden', 'member');
  expect(within(box).getByText('Kitchen, Garden')).toBeInTheDocument();
  for (const text of ['Any day', '₹15.00', 'Yes', '3']) expect(within(box).getByText(text)).toBeInTheDocument();
  click('Close', box);
  await gone();
});

test('one without limits, and one that does not load', async () => {
  const { api, box } = await show({ status: 404, body: { error: 'No such coupon.' } }, 'No such coupon.', 'member');
  expect(within(box).getByText('No such coupon.')).toBeInTheDocument();
  click('Close', box);
  await gone();
  api.set(`GET ${ONE}`, coupon());
  fireEvent.click(screen.getByText('TEN'));
  expect(await screen.findByText('It counts for every product.')).toBeInTheDocument();
  expect(screen.getByText('No limit')).toBeInTheDocument();
});
