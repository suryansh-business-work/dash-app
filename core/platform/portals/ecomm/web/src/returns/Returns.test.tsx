import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Return } from '../api.ts';
import { address, click, dialog, home, M, open, page, returned, SHOP, type } from '../test/fixtures.tsx';
import { ReturnsPage } from './ReturnsPage.tsx';

const ONE = `${SHOP}/returns/r1`;
const show = (path = '/o/acme/returns/r1', role: 'admin' | 'member' = 'admin') => open(<ReturnsPage title="Returns" />, path, role);
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

async function start(data: Return, button: string, routes: Record<string, unknown>) {
  const api = mockApi({ [`GET ${ONE}`]: data, ...routes });
  show();
  fireEvent.click(await screen.findByRole('button', { name: button }));
  return { api, box: await dialog() };
}

test('the desk lists returns by where they are', async () => {
  const api = mockApi({ [`GET ${M('returns')}`]: page([returned().record]), [`GET ${ONE}`]: returned() });
  show('/o/acme/returns');
  await screen.findByText('RET-1001');
  expect(api.to(`GET ${M('returns')}`)[0]!.query.get('f.status')).toBeNull();
  fireEvent.click(screen.getByRole('tab', { name: 'To refund' }));
  await waitFor(() => expect(api.to(`GET ${M('returns')}`).at(-1)!.query.get('f.status')).toBe('received'));
  fireEvent.click(await screen.findByText('RET-1001'));
  expect(address()).toBe('/o/acme/returns/r1');
  expect(await screen.findByRole('link', { name: 'ORD-1001' })).toHaveAttribute('href', '/o/acme/orders/o1');
});

test('photos of the customer open in full', async () => {
  const photos = ['f1', 'f2'].map((id) => ({ id, name: 'Return of ORD-1001', mime: 'image/jpeg', size: 1 }));
  mockApi({ [`GET ${ONE}`]: returned({ values: { photos } }) });
  show('/o/acme/returns/r1');
  const second = await screen.findByRole('img', { name: 'Photo 2' });
  expect(second.closest('a')).toHaveAttribute('href', second.getAttribute('src'));
});

test('approves, takes the goods in and refunds', async () => {
  const { api, box } = await start(returned({ actions: { approve: true, reject: true } }), 'Approve', { [`POST ${ONE}/status`]: returned({ version: 3, actions: { receive: true } }) });
  click('Approve the return', box);
  await gone();
  expect(api.to(`POST ${ONE}/status`)[0]!.body).toEqual({ version: 2, status: 'approved', note: '' });

  api.set(`POST ${ONE}/status`, { status: 422, body: { error: 'Look again.', fields: { 'restock.0': 'Only 2 came back.' } } });
  click('Goods are here');
  const receive = await dialog();
  type(/back in stock/, '3', receive);
  click('Take them in', receive);
  expect(await within(receive).findByText('Enter 0 to 2.')).toBeInTheDocument();
  type(/back in stock/, '1', receive);
  type('Note', 'One is torn', receive);
  click('Take them in', receive);
  expect(await within(receive).findByText('Only 2 came back.')).toBeInTheDocument();
  api.set(`POST ${ONE}/status`, returned({ version: 4, actions: { refund: true, close: true } }));
  click('Take them in', receive);
  await gone();
  expect(api.to(`POST ${ONE}/status`).at(-1)!.body).toEqual({ version: 3, status: 'received', restock: [{ variant: 'v1', quantity: 1 }], note: 'One is torn' });

  api.set(`POST ${ONE}/refund`, returned({ values: { status: 'refunded' } }));
  click('Refund');
  const refund = await dialog();
  expect(within(refund).getByLabelText(/^Amount/)).toHaveValue('190');
  click('Write down the refund', refund);
  await gone();
  expect(api.to(`POST ${ONE}/refund`)[0]!.body).toEqual({ amount: '190', method: 'cash', reference: '', note: '' });
});

test('goods that cannot be sold again do not go back in stock', async () => {
  const { api, box } = await start(returned({ actions: { receive: true } }), 'Goods are here', { [`POST ${ONE}/status`]: returned() });
  type(/back in stock/, '0', box);
  click('Take them in', box);
  await gone();
  expect(api.to(`POST ${ONE}/status`)[0]!.body).toMatchObject({ restock: [] });
});

test('a member sees no refund; an admin may close without one', async () => {
  mockApi({ [`GET ${ONE}`]: returned({ actions: { refund: true, close: true } }) });
  show(undefined, 'member');
  fireEvent.click(await screen.findByRole('button', { name: 'Close' }));
  click('Cancel', await dialog());
  await gone();
  expect(screen.queryByRole('button', { name: 'Refund' })).not.toBeInTheDocument();
});

test('one that does not load can be tried again, and a wrong address leads back', async () => {
  const api = mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'No such return.' } } });
  const { unmount } = show();
  expect(await screen.findByText('No such return.')).toBeInTheDocument();
  api.set(`GET ${ONE}`, returned());
  click('Try again');
  expect(await screen.findByRole('heading', { name: 'RET-1001' })).toBeInTheDocument();
  unmount();
  show('/o/acme/returns/r1/else');
  click('Back to the list');
  expect(address()).toBe('/o/acme/returns');
});

test('what was paid online goes back through the gateway', async () => {
  const { api, box } = await start(returned({ toOriginal: true, actions: { refund: true } }), 'Refund', { [`POST ${ONE}/refund`]: returned() });
  expect(within(box).getByText(/The gateway can send it back/)).toBeInTheDocument();
  click('Give it back', box);
  await gone();
  expect(api.to(`POST ${ONE}/refund`)[0]!.body).toMatchObject({ amount: '190', method: 'original' });
});

test('a customer who asked for store credit gets it', async () => {
  const { box } = await start(returned({ toCredit: true, actions: { refund: true } }), 'Refund', {});
  expect(screen.getByText('Store credit instead of the money')).toBeInTheDocument();
  expect(within(box).getByText(/The customer asked for store credit/)).toBeInTheDocument();
  expect(within(box).getByRole('combobox', { name: 'Paid by' })).toHaveTextContent('Store credit');
});

test('a courier fetches the goods: asking with the address, booking, following', async () => {
  const none = returned().parcel;
  const free = { ...none, on: true, from: home, warehouse: 'North store', can: { ...none.can, rates: true } };
  const prices = { currency: 'INR', rates: [{ courier: '7', name: 'Fast', price: 90, days: 2, cod: false, recommended: true }] };
  const { api, box } = await start(returned({ parcel: free }), 'Ask couriers for prices', { [`POST ${ONE}/parcel/rates`]: { status: 422, body: { error: 'Look again.', fields: { 'address.postalCode': 'Enter the postal code.' } } } });
  expect(screen.getByText('Brought to North store')).toBeInTheDocument();
  type(/^Weight in grams/, 'heavy', box);
  click('Ask for prices', box);
  expect(await within(box).findByText('Enter a whole number.')).toBeInTheDocument();
  type(/^Weight in grams/, '900', box);
  type('Postal code', '', box);
  click('Ask for prices', box);
  expect(await within(box).findByText('Enter the postal code.')).toBeInTheDocument();
  type('Postal code', '411002', box);
  api.set(`POST ${ONE}/parcel/rates`, returned({ parcel: { ...free, prices } }));
  click('Ask for prices', box);
  await gone();
  expect(api.to(`POST ${ONE}/parcel/rates`).at(-1)!.body).toEqual({ parcel: { weight: 900, length: 20, width: 15, height: 10 }, address: { ...home, postalCode: '411002' } });

  api.set(`POST ${ONE}/parcel/book`, returned({ parcel: { ...none, on: true, status: 'picked-up', courier: 'Fast', can: { ...none.can, track: true } } }));
  fireEvent.click(await screen.findByRole('button', { name: 'Book Fast' }));
  const sure = await dialog();
  expect(within(sure).getByText(/fetches the goods from the customer, who gets an email/)).toBeInTheDocument();
  click('Book the courier', sure);
  expect(await screen.findByText('Fetched from the customer')).toBeInTheDocument();
  expect(api.to(`POST ${ONE}/parcel/book`)[0]!.body).toEqual({ courier: '7' });
  expect(await screen.findByRole('button', { name: 'Where is it?' })).toBeInTheDocument();
});
