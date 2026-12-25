import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click, dialog, home, open, SHOP, type } from '../test/fixtures.tsx';
import type { Warehouse } from './warehouses.tsx';
import { WarehousesPage } from './WarehousesPage.tsx';

const ALL = `${SHOP}/warehouses`;
const GET = `GET ${ALL}`;
const ONE = `${ALL}/w1`;
const one = (change: Partial<Warehouse> = {}): Warehouse => ({
  id: 'w1', name: 'North store', pickup: 'North store', address: { ...home, phone: '9876543210' }, email: '', main: true, courier: '', note: '', waiting: false, products: 1, ...change,
});
const south = (change: Partial<Warehouse> = {}) => one({ id: 'w2', name: 'South store', pickup: 'SOUTH', main: false, courier: 'ready', products: 3, ...change });
const show = async (items: Warehouse[], routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') => {
  const api = mockApi({ [GET]: { items }, ...routes });
  open(<WarehousesPage title="Warehouses" />, '/o/acme/warehouses', role);
  await screen.findByRole('list', { name: 'Warehouses' });
  return api;
};
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const place = (name: string) => screen.getByRole('listitem', { name });

test('the first one becomes the main one, with its mistakes under the fields', async () => {
  const api = await show([], { [`POST ${ALL}`]: { status: 422, body: { error: 'Look again.', fields: { 'address.city': 'Not known.' } } } });
  expect(screen.getByText(/No warehouse yet/)).toBeInTheDocument();
  click('Add a warehouse');
  const box = await dialog();
  click('More options', box);
  expect(within(box).getByRole('switch', { name: 'The main warehouse' })).toBeDisabled();
  type('Phone at the address', '12345', box);
  click('Save', box);
  expect(await within(box).findByText('Name the warehouse.')).toBeInTheDocument();
  expect(within(box).getByText('Say who hands the parcels over.')).toBeInTheDocument();
  expect(within(box).getByText('Use a phone number with at least 10 digits.')).toBeInTheDocument();
  expect(within(box).getByText('Use 3 to 10 characters.')).toBeInTheDocument();
  expect(api.to(`POST ${ALL}`)).toHaveLength(0);

  type(/Name of the warehouse/, 'North store', box);
  for (const [label, value] of [['Name on the parcel', 'Ravi'], ['Phone at the address', '98765 43210'], ['Address', '1 Mill Lane'], ['City', 'Pune'], ['State or region', 'MH'], ['Postal code', '411001'], ['Country', 'India']] as const) type(label, value, within(box).getByRole('group', { name: 'Address' }));
  click('Save', box);
  expect(await within(box).findByText('Not known.')).toBeInTheDocument();
  api.set(`POST ${ALL}`, one());
  api.set(GET, { items: [one()] });
  click('Save', box);
  await gone();
  expect(api.to(`POST ${ALL}`)[1]!.body).toEqual({
    name: 'North store', pickup: '', email: '', main: true,
    address: { name: 'Ravi', phone: '98765 43210', line1: '1 Mill Lane', line2: '', city: 'Pune', region: 'MH', postalCode: '411001', country: 'India' },
  });
  expect(await screen.findByText('1 product lies here')).toBeInTheDocument();
});

test('shows what the courier knows of each', async () => {
  await show([one({ courier: 'failed', note: 'The phone is wrong.' }), south({ note: 'Seen on Monday.' }), one({ id: 'w3', name: 'Third', main: false, courier: 'odd', note: 'Old', waiting: true }), one({ id: 'w4', name: 'Fourth', main: false, courier: 'odd' })]);
  expect(place('North store')).toHaveTextContent(/MainCould not be registered.*The phone is wrong\./);
  expect(place('South store')).toHaveTextContent(/Registered.*3 products lie here · The courier calls it SOUTHSeen on Monday\./);
  expect(place('Third')).toHaveTextContent('Asking the courier');
  expect(place('Third')).not.toHaveTextContent('Old');
  expect(screen.queryByRole('button', { name: 'Register Third' })).not.toBeInTheDocument();
  expect(place('Fourth')).toHaveTextContent('odd');
});

test('one is changed, registered and deleted', async () => {
  const api = await show([one(), south()], { [`PUT ${ALL}/w2`]: south(), [`POST ${ONE}/register`]: one({ waiting: true }), [`DELETE ${ALL}/w2`]: { status: 409, body: { error: 'Products lie there.' } } });
  click('Change South store');
  const box = await dialog();
  expect(within(box).getByLabelText('What the courier calls it')).toHaveValue('SOUTH');
  click('More options', box);
  fireEvent.click(within(box).getByRole('switch', { name: 'The main warehouse' }));
  click('Save', box);
  await gone();
  expect(api.to(`PUT ${ALL}/w2`)[0]!.body).toMatchObject({ name: 'South store', main: true });

  api.set(GET, { items: [one({ waiting: true }), south()] });
  click('Register North store');
  expect(await screen.findByText('Asking the courier')).toBeInTheDocument();
  api.set(GET, { items: [one({ courier: 'waiting' }), south()] });
  expect(await screen.findByText('The courier checks it', undefined, { timeout: 10_000 })).toBeInTheDocument();

  click('Delete South store');
  click('Cancel', await dialog());
  await gone();
  expect(api.to(`DELETE ${ALL}/w2`)).toHaveLength(0);
  const asked = api.to(GET).length;
  click('Delete South store');
  click('Delete', await dialog());
  await waitFor(() => expect(api.to(`DELETE ${ALL}/w2`)).toHaveLength(1));
  await gone();
  expect(api.to(GET)).toHaveLength(asked);
  api.set(`DELETE ${ALL}/w2`, {});
  api.set(GET, { items: [one()] });
  click('Delete South store');
  click('Delete', await dialog());
  await waitFor(() => expect(screen.queryByText('South store')).not.toBeInTheDocument());
});

test('a member looks, and a list that does not come is asked again', async () => {
  const api = mockApi({ [GET]: { status: 500, body: { error: 'Broken.' } } });
  open(<WarehousesPage title="Warehouses" />, '/o/acme/warehouses', 'member');
  expect(await screen.findByText('Broken.')).toBeInTheDocument();
  api.set(GET, { items: [one()] });
  click('Try again');
  expect(await screen.findByRole('listitem', { name: 'North store' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Add|Change|Register|Delete/ })).not.toBeInTheDocument();
});
