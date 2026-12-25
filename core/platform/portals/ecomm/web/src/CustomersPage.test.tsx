import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { CustomersPage } from './CustomersPage.tsx';
import { address, buyer, click, customer, dialog, M, open, order, page, returned, SHOP, type } from './test/fixtures.tsx';

const ONE = `${SHOP}/customers/c1`;
const show = (path = '/o/acme/customers/c1', role: 'admin' | 'member' = 'admin') => open(<CustomersPage title="Customers" />, path, role);

test('lists customers and adds one', async () => {
  const api = mockApi({ [`GET ${M('customers')}`]: page([buyer]), [`GET ${ONE}`]: customer(), [`POST ${SHOP}/customers`]: { status: 422, body: { error: 'Look again.', fields: { email: 'Another customer already uses this email.' } } } });
  show('/o/acme/customers');
  fireEvent.click(await screen.findByText('Asha Rao'));
  expect(address()).toBe('/o/acme/customers/c1');
  fireEvent.click(await screen.findByRole('button', { name: 'Customers' }));
  click('New customer');
  const box = await dialog();
  click('Save', box);
  expect(await within(box).findByText('Name is required')).toBeInTheDocument();
  type(/^Name/, ' Ravi ', box);
  type(/^Email/, 'asha@acme.com', box);
  click('Save', box);
  expect(await within(box).findByText('Another customer already uses this email.')).toBeInTheDocument();
  api.set(`POST ${SHOP}/customers`, customer());
  click('Save', box);
  await waitFor(() => expect(address()).toBe('/o/acme/customers/c1'));
  expect(api.to(`POST ${SHOP}/customers`)[1]!.body).toMatchObject({ values: { name: 'Ravi', email: 'asha@acme.com', phone: null, tags: null, marketing: false } });
});

test('shows everything about a customer', async () => {
  mockApi({
    [`GET ${ONE}`]: customer({
      orders: [order().record], returns: [returned().record], reviews: [record({ rating: '4', status: 'published', comment: 'Lovely' }, { id: 'rev' })],
      points: [record({ kind: 'adjusted', points: 20, balance: 120, note: 'A gift' }, { id: 'l1' }), record({ kind: 'earned', points: 100, balance: 100, orderNumber: 'ORD-1001' }, { id: 'l2' })],
    }),
  });
  show();
  expect(await screen.findByRole('link', { name: 'ORD-1001' })).toHaveAttribute('href', '/o/acme/orders/o1');
  expect(screen.getByText('#vip')).toBeInTheDocument();
  expect(screen.getByText('Worth ₹12.00')).toBeInTheDocument();
  const tab = (name: RegExp) => fireEvent.click(screen.getByRole('tab', { name }));
  tab(/Returns/);
  expect(screen.getByRole('link', { name: 'RET-1001' })).toBeInTheDocument();
  tab(/Reviews/);
  expect(screen.getByText('Lovely')).toBeInTheDocument();
  tab(/Points/);
  expect(screen.getByText('A gift')).toBeInTheDocument();
});

test('a customer who did nothing yet, in a shop without points', async () => {
  mockApi({ [`GET ${ONE}`]: customer({ loyaltyOn: false, record: record({ name: 'Ravi', marketing: false }, { id: 'c1' }) }) });
  show();
  expect(await screen.findByText('No orders yet.')).toBeInTheDocument();
  expect(screen.queryByText(/^Worth/)).not.toBeInTheDocument();
  for (const [tab, text] of [[/Returns/, 'Nothing was sent back.'], [/Reviews/, 'No reviews yet.'], [/Points/, 'No points yet.'], [/Store credit/, 'No store credit yet.']] as const) {
    fireEvent.click(screen.getByRole('tab', { name: tab }));
    expect(screen.getByText(text)).toBeInTheDocument();
  }
});

test('edits a customer and shows the change', async () => {
  const api = mockApi({ [`GET ${ONE}`]: customer(), [`PUT ${ONE}`]: customer() });
  show();
  fireEvent.click(await screen.findByRole('button', { name: 'Edit' }));
  const box = await dialog();
  expect(within(box).getByRole('heading', { level: 2 })).toHaveTextContent('Edit Asha Rao');
  type(/^City/, '', box);
  api.set(`GET ${ONE}`, customer({ record: { ...buyer, values: { ...buyer.values, name: 'Asha R' } } }));
  click('Save', box);
  expect(await screen.findByRole('heading', { name: 'Asha R' })).toBeInTheDocument();
  expect(api.to(`PUT ${ONE}`)[0]!.body).toMatchObject({ version: 5, values: { name: 'Asha Rao', city: null, tags: ['vip'], marketing: true } });
});

test('an admin deletes a customer without orders; a member cannot', async () => {
  const api = mockApi({ [`GET ${ONE}`]: customer(), [`GET ${M('customers')}`]: page([]), [`DELETE ${ONE}`]: { status: 409, body: { error: 'This customer has orders, so their record stays with them.' } } });
  const { unmount } = show(undefined, 'member');
  await screen.findByRole('button', { name: 'Edit' });
  expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
  unmount();
  show();
  const remove = async (answer: string) => {
    fireEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    click(answer, await dialog());
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  };
  await remove('Cancel');
  expect(api.to(`DELETE ${ONE}`)).toHaveLength(0);
  await remove('Delete');
  expect(await screen.findByText(/has orders/)).toBeInTheDocument();
  api.set(`DELETE ${ONE}`, new Response(null, { status: 204 }));
  await remove('Delete');
  await waitFor(() => expect(address()).toBe('/o/acme/customers'));
});

test('one that does not load can be tried again, and a wrong address leads back', async () => {
  const api = mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'No such customer.' } } });
  const { unmount } = show();
  expect(await screen.findByText('No such customer.')).toBeInTheDocument();
  api.set(`GET ${ONE}`, customer());
  click('Try again');
  expect(await screen.findByRole('heading', { name: 'Asha Rao' })).toBeInTheDocument();
  unmount();
  show('/o/acme/customers/c1/else');
  click('Back to the list');
  expect(address()).toBe('/o/acme/customers');
});

test('shows the account and its store credit, which an admin changes', async () => {
  const CREDIT = `POST ${SHOP}/credit`;
  const entry = { id: 'e1', customer: 'c1', customerName: 'Asha Rao', kind: 'given', amount: 50, balance: 50, order: null, note: 'Sorry', until: '2027-01-31', by: 'asha@acme.com', at: '2026-12-01T10:00:00Z' };
  const place = { name: 'Asha Rao', phone: '', line1: '9 Low Street', line2: '', city: 'Goa', region: '', postalCode: '', country: 'India' };
  const data = customer({
    record: { ...buyer, values: { ...buyer.values, account: true } }, credit: 30, creditLog: [entry, { ...entry, id: 'e2', kind: 'used', amount: -20, balance: 30, order: 'ORD-9', note: '', until: null }],
    addresses: [{ id: 'a1', label: 'Office', main: true, address: place }, { id: 'a2', label: '', main: false, address: place }],
  });
  const api = mockApi({ [`GET ${ONE}`]: data, [CREDIT]: { customer: 'c1', credit: 55 } });
  show();
  expect(await screen.findByText('Office (first choice)')).toBeInTheDocument();
  expect(screen.getAllByText(/9 Low Street/)).toHaveLength(2);
  expect(screen.getByText('₹30.00')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('tab', { name: /Store credit/ }));
  const log = screen.getByRole('table', { name: 'Store credit' });
  for (const text of ['Sorry', 'ORD-9']) expect(within(log).getByText(text)).toBeInTheDocument();
  click('Give or take credit');
  const box = await dialog();
  expect(within(box).queryByRole('combobox', { name: /Customer/ })).not.toBeInTheDocument();
  type(/^Amount/, '25', box);
  type(/^Why/, 'A gift', box);
  click('Save the credit', box);
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(api.to(CREDIT)[0]!.body).toMatchObject({ customer: 'c1', amount: '25', take: false, note: 'A gift' });
  await waitFor(() => expect(api.to(`GET ${ONE}`)).toHaveLength(2));
});
