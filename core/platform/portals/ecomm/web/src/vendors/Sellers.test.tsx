import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click, dialog, open, page, SHOP, type } from '../test/fixtures.tsx';
import { AT, bare, link, order, place, removal, request, rules, seller } from '../test/vendors.tsx';
import { SellersPage } from './SellersPage.tsx';

vi.mock('react-chartjs-2', () => import('../test/charts.tsx'));

/** Waits until the dialog is unmounted, not just hidden: a closing dialog keeps the page aria-hidden until its exit transition ends. */
const gone = () => waitFor(() => expect(screen.queryByRole('dialog', { hidden: true })).not.toBeInTheDocument());
const refused = (fields: Record<string, string>) => ({ status: 422, body: { error: 'Look again.', fields } });
const list = <T,>(items: T[]) => ({ ...page(items), counts: {} });
const show = (tab = 'sellers', role: 'admin' | 'member' = 'admin') => open(<SellersPage title="Sellers" />, `/o/acme/sellers?selectedtab=${tab}`, role);

describe('sellers', () => {
  const GET = `GET ${SHOP}/vendors`;
  const ONE = `GET ${SHOP}/vendors/s1`;
  const REVIEW = `POST ${SHOP}/vendors/s1/review`;
  const own = seller({ status: 'pending', connect: { courier: link({ mode: 'own', name: 'Swift', note: 'Swift in Integrations', trackingUrl: 'https://t.example.com/{awb}', status: 'review' }), gateway: link({ mode: 'own', name: 'Pay', status: 'approved' }) } });

  test('an admin decides on an application', async () => {
    const api = mockApi({ [GET]: list([own, bare()]), [ONE]: own, [REVIEW]: {} });
    show();
    fireEvent.click(await screen.findByText('Zed Ceramics'));
    let box = await dialog();
    expect(within(box).getByText('Hand made mugs and plates for the home')).toBeInTheDocument();
    expect(within(box).getByText(/Agreed to version 2 of the terms/)).toBeInTheDocument();
    expect(within(box).getByText('Last answer to the seller: Welcome')).toBeInTheDocument();
    expect(within(box).getByText('Your note: Good')).toBeInTheDocument();
    expect(within(box).getByText('Swift Swift in Integrations')).toBeInTheDocument();
    click('Ask for changes', box);
    box = await dialog();
    click('Ask for changes', box);
    expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
    type(/^What the seller reads/, 'Add a paper', box);
    click('Ask for changes', box);
    await waitFor(() => expect(api.to(REVIEW)).toHaveLength(1));
    expect(api.to(REVIEW)[0]!.body).toEqual({ decision: 'changes', note: 'Add a paper' });
    box = await dialog();
    expect(within(box).getByRole('button', { name: 'Turn down' })).toBeInTheDocument();
    click('Approve', box);
    box = await dialog();
    type(/^Commission in percent/, '12.5', box);
    click('Approve', box);
    await waitFor(() => expect(api.to(REVIEW)).toHaveLength(2));
    expect(api.to(REVIEW)[1]!.body).toEqual({ decision: 'approve', note: '', commission: 12.5 });
    click('Close', await dialog());
    await gone();
  });

  test('an approved seller is paused and let back; a seller with nothing yet shows nothing', async () => {
    const api = mockApi({ [GET]: list([seller(), bare({ status: 'odd' })]), [ONE]: seller({ status: 'suspended' }), [REVIEW]: {}, [`GET ${SHOP}/vendors/s2`]: bare() });
    show();
    fireEvent.click(await screen.findByText('Zed Ceramics').then((x) => x));
    let box = await dialog();
    click('Let them sell again', box);
    box = await dialog();
    click('Let them sell again', box);
    await waitFor(() => expect(api.to(REVIEW)).toHaveLength(1));
    expect(api.to(REVIEW)[0]!.body).toEqual({ decision: 'reinstate', note: '' });
    api.set(ONE, seller());
    click('Close', await dialog());
    await gone();
    fireEvent.click(screen.getByText('Zed Ceramics'));
    box = await dialog();
    expect(within(box).queryByRole('button', { name: 'Turn down' })).not.toBeInTheDocument();
    click('Pause', box);
    box = await dialog();
    click('Pause', box);
    expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
    click('Cancel', box);
    box = await dialog();
    click('Close', box);
    await gone();
    expect(screen.getByText('odd')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Paused' }));
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('status')).toBe('suspended'));
    fireEvent.click(await screen.findByText('Tom Tools'));
    box = await dialog();
    expect(within(box).getByText('Nothing written yet.')).toBeInTheDocument();
    expect(within(box).getByText('No papers sent.')).toBeInTheDocument();
    expect(within(box).getByText('Has not agreed to the terms yet.')).toBeInTheDocument();
    expect(within(box).getByText(/Logins: none/)).toBeInTheDocument();
    expect(within(box).getByText(/Hidden from the shop page/)).toBeInTheDocument();
  });

  test('is changed, gets logins, and the own courier and gateway are answered', async () => {
    const api = mockApi({
      [GET]: list([own]), [ONE]: seller({ staffNote: '', note: '', profile: { legalName: '', taxId: '', website: '', about: '' }, connect: own.connect }),
      [`PUT ${SHOP}/vendors/s1`]: refused({ commission: 'Use a percent from 0 to 100.' }), [`POST ${SHOP}/vendors/s1/logins`]: {}, [`PUT ${SHOP}/vendors/s1/connect/courier`]: {}, [`PUT ${SHOP}/vendors/s1/connect/gateway`]: {},
    });
    show();
    fireEvent.click(await screen.findByText('Zed Ceramics'));
    let box = await dialog();
    click('Change', box);
    box = await dialog();
    type(/^Commission in percent/, '120', box);
    click('Save', box);
    expect(await within(box).findByText('Use a percent from 0 to 100.')).toBeInTheDocument();
    api.set(`PUT ${SHOP}/vendors/s1`, {});
    type(/^Name/, 'Zed Pottery', box);
    type(/^Commission in percent/, '8', box);
    click('Save', box);
    await waitFor(() => expect(api.to(`PUT ${SHOP}/vendors/s1`)).toHaveLength(2));
    expect(api.to(`PUT ${SHOP}/vendors/s1`)[1]!.body).toEqual({ name: 'Zed Pottery', commission: 8, visible: true, logo: '', about: '', staffNote: '' });
    click('Logins', await dialog());
    box = await dialog();
    type(/^Email of a member/, 'tara@acme.com', box);
    click('Save', box);
    await waitFor(() => expect(api.to(`POST ${SHOP}/vendors/s1/logins`)).toHaveLength(1));
    expect(api.to(`POST ${SHOP}/vendors/s1/logins`)[0]!.body).toEqual({ email: 'tara@acme.com', add: true });
    box = await dialog();
    fireEvent.click(within(box).getAllByRole('button', { name: 'Answer' })[0]!);
    box = await dialog();
    expect(within(box).getByRole('heading')).toHaveTextContent('Courier of Zed Ceramics');
    click('Save', box);
    expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
    fireEvent.mouseDown(within(box).getByRole('combobox', { name: /Your answer/ }));
    fireEvent.click(await screen.findByRole('option', { name: 'Approve' }));
    click('Save', box);
    await waitFor(() => expect(api.to(`PUT ${SHOP}/vendors/s1/connect/courier`)).toHaveLength(1));
    expect(api.to(`PUT ${SHOP}/vendors/s1/connect/courier`)[0]!.body).toEqual({ decision: 'approve', note: '' });
    box = await dialog();
    fireEvent.click(within(box).getAllByRole('button', { name: 'Answer' })[1]!);
    expect(await dialog()).toHaveTextContent('Gateway of Zed Ceramics');
  });

  test('shows the orders of a seller, with the buyer\'s email, and a member only reads', async () => {
    mockApi({ [GET]: list([seller()]), [ONE]: seller(), [`GET ${SHOP}/vendors/s1/orders`]: { items: [order({ email: 'asha@acme.com', cod: true, fulfil: { status: 'shipped', courier: 'Swift', tracking: 'T1', url: '', note: 'On time', at: AT, by: 'sofia@acme.com' }, canShip: false }), order({ id: 'o2', number: 'ORD-1002' })], total: 2 }, [`GET ${SHOP}/vendors/s1/orders/o1`]: order({ email: 'asha@acme.com', cod: true, fulfil: { status: 'shipped', courier: 'Swift', tracking: 'T1', url: '', note: 'On time', at: AT, by: 'sofia@acme.com' }, canShip: false }), [`GET ${SHOP}/vendors/s1/orders/o2`]: order({ id: 'o2', number: 'ORD-1002', canShip: false }) });
    show('sellers', 'member');
    fireEvent.click(await screen.findByText('Zed Ceramics'));
    let box = await dialog();
    expect(within(box).queryByRole('button', { name: 'Logins' })).not.toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Change' })).not.toBeInTheDocument();
    click('Orders', box);
    box = await dialog();
    expect(await within(box).findByText('ORD-1001')).toBeInTheDocument();
    expect(within(box).getByText('asha@acme.com')).toBeInTheDocument();
    expect(within(box).getByText('ORD-1002')).toBeInTheDocument();
    click('Close', box);
    expect(await dialog()).toHaveTextContent('Zed Ceramics');
  });

  test('says when a seller cannot be read', async () => {
    mockApi({ [GET]: list([seller()]), [ONE]: { status: 404, body: { error: 'No such seller.' } } });
    show();
    fireEvent.click(await screen.findByText('Zed Ceramics'));
    expect(await screen.findByText(/No such seller/)).toBeInTheDocument();
  });

  test('adds a seller', async () => {
    const POST = `POST ${SHOP}/vendors`;
    const api = mockApi({ [GET]: list([]), [POST]: refused({ email: 'This person is not a member.' }) });
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Add a seller' }));
    const box = await dialog();
    type(/^Name of the seller/, 'Tom Tools', box);
    type(/^Email of a member/, 'nobody@acme.com', box);
    click('Add', box);
    expect(await within(box).findByText('This person is not a member.')).toBeInTheDocument();
    api.set(POST, {});
    type(/^Commission in percent/, '9', box);
    click('Add', box);
    await gone();
    expect(api.to(POST)[1]!.body).toEqual({ name: 'Tom Tools', email: 'nobody@acme.com', commission: 9 });
    click('Add a seller');
    const again = await dialog();
    type(/^Name of the seller/, 'Zoe', again);
    type(/^Email of a member/, 'zoe@acme.com', again);
    click('Add', again);
    await gone();
    expect(api.to(POST)[2]!.body).toEqual({ name: 'Zoe', email: 'zoe@acme.com' });
  });
});

describe('requests, places and removals', () => {
  const REQUESTS = `GET ${SHOP}/listings`;

  test('a product request is approved, sent back or turned down', async () => {
    const api = mockApi({
      [REQUESTS]: list([request(), request({ id: 'r3', title: 'Lost one', status: 'pending' }), request({ id: 'r2', kind: 'change', product: 'p1', title: 'Mug', status: 'approved' })]),
      [`GET ${SHOP}/listings/r1`]: request({ note: 'Earlier note', names: { category: 'Cups' }, input: { values: { name: 'Hand made mug', description: 'Blue', brand: '', category: 'c1', returnable: false, video: 'a link', images: [{ id: 'f1', name: 'mug.png', mime: 'image/png', size: 9 }] }, variants: [{ sku: 'ZM', price: 100, stock: 10 }, {}, { id: 'v3', sku: 'ZL', options: ['L'], price: 120, weight: 300, length: 12, width: 10, height: 9 }] } }),
      [`GET ${SHOP}/listings/r3`]: { status: 404, body: { error: 'No such request.' } },
      [`GET ${SHOP}/listings/r2`]: request({ id: 'r2', kind: 'change', product: 'p1', title: 'Mug', status: 'approved', current: { record: { values: { name: 'Old mug' } } }, input: { values: { name: 'Mug', returnable: true }, variants: [] } }),
      [`POST ${SHOP}/listings/r1/review`]: {},
    });
    show('requests');
    fireEvent.click(await screen.findByText('Hand made mug'));
    let box = await dialog();
    expect(await within(box).findByText('Last answer: Earlier note')).toBeInTheDocument();
    for (const line of ['Description: Blue', 'Category: Cups', 'Can be returned: No', 'video: a link', 'mug.png', 'L / ZL: ₹120.00, 300 g, 12 × 10 × 9 cm']) expect(within(box).getByText(line)).toBeInTheDocument();
    expect(within(box).getByText('ZM: ₹100.00, 10 in stock')).toBeInTheDocument();
    expect(within(box).getByText('No SKU: ₹0.00, 0 in stock')).toBeInTheDocument();
    click('Turn down', box);
    box = await dialog();
    click('Turn down', box);
    expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
    type(/^What the seller reads/, 'Not for us', box);
    click('Turn down', box);
    await gone();
    expect(api.to(`POST ${SHOP}/listings/r1/review`)[0]!.body).toEqual({ decision: 'reject', note: 'Not for us' });
    fireEvent.click(screen.getByText('Hand made mug'));
    box = await dialog();
    fireEvent.click(await within(box).findByRole('button', { name: 'Ask for changes' }));
    box = await dialog();
    type(/^What the seller reads/, 'Photos', box);
    click('Ask for changes', box);
    await gone();
    fireEvent.click(screen.getByText('Hand made mug'));
    box = await dialog();
    fireEvent.click(await within(box).findByRole('button', { name: 'Approve' }));
    box = await dialog();
    type(/^Commission on this product/, '4', box);
    fireEvent.click(within(box).getByLabelText('Put a new product on sale at once'));
    click('Approve', box);
    await gone();
    expect(api.to(`POST ${SHOP}/listings/r1/review`)[2]!.body).toEqual({ decision: 'approve', note: '', publish: false, commission: 4 });
    fireEvent.click(screen.getByText('Hand made mug'));
    box = await dialog();
    fireEvent.click(await within(box).findByRole('button', { name: 'Approve' }));
    click('Approve', await dialog());
    await gone();
    expect(api.to(`POST ${SHOP}/listings/r1/review`)[3]!.body).toEqual({ decision: 'approve', note: '', publish: true });
    fireEvent.click(screen.getByText('Mug'));
    box = await dialog();
    expect(await within(box).findByText('Now in the shop: Old mug')).toBeInTheDocument();
    expect(within(box).getByText('Can be returned: Yes')).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
    click('Close', box);
    fireEvent.click(screen.getByText('Lost one'));
    expect(await screen.findByText(/No such request/)).toBeInTheDocument();
  });

  test('a place is approved with its postal codes', async () => {
    const api = mockApi({ [`GET ${SHOP}/seller-places`]: list([place(), place({ id: 'pl2', name: 'Shop', pincodes: [], codes: 0, status: 'approved', note: 'Fine' })]), [`POST ${SHOP}/seller-places/pl1/review`]: {} });
    show('places');
    fireEvent.click(await screen.findByText('Workshop'));
    let box = await dialog();
    expect(within(box).getByText('411001, 411002')).toBeInTheDocument();
    click('Approve', box);
    box = await dialog();
    click('Approve', box);
    await gone();
    expect(api.to(`POST ${SHOP}/seller-places/pl1/review`)[0]!.body).toEqual({ decision: 'approve', note: '' });
    fireEvent.click(screen.getByText('Shop'));
    box = await dialog();
    expect(within(box).getByText('It delivers everywhere.')).toBeInTheDocument();
    expect(within(box).getByText('Last answer: Fine')).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
  });

  test('a removal gets its notice time, is turned down or kept', async () => {
    const api = mockApi({
      [`GET ${SHOP}/removals`]: list([removal(), removal({ id: 'x2', kind: 'seller', title: 'Everything', status: 'notice', dueAt: '2026-12-10T00:00:00Z', blocked: 3, note: 'Soon', openOrders: 0 })]),
      [`POST ${SHOP}/removals/x1/review`]: {}, [`POST ${SHOP}/removals/x2/cancel`]: {},
    });
    show('removals');
    fireEvent.click(await screen.findByText('Mug'));
    let box = await dialog();
    expect(within(box).getByText('2 open orders hold products of it.')).toBeInTheDocument();
    click('Approve', box);
    box = await dialog();
    type(/^Days of notice/, '3', box);
    click('Approve', box);
    await gone();
    expect(api.to(`POST ${SHOP}/removals/x1/review`)[0]!.body).toEqual({ decision: 'approve', note: '', days: 3 });
    fireEvent.click(screen.getByText('Mug'));
    box = await dialog();
    click('Approve', box);
    click('Approve', await dialog());
    await gone();
    expect(api.to(`POST ${SHOP}/removals/x1/review`)[1]!.body).toEqual({ decision: 'approve', note: '' });
    fireEvent.click(screen.getByText('Mug'));
    box = await dialog();
    click('Turn down', box);
    box = await dialog();
    type(/^What the seller reads/, 'Not now', box);
    click('Turn down', box);
    await gone();
    fireEvent.click(screen.getByText('Everything'));
    box = await dialog();
    expect(within(box).getByText('The whole seller leaves.', { exact: false })).toBeInTheDocument();
    expect(within(box).getByText('It waits for 3 open orders to be sent.')).toBeInTheDocument();
    expect(within(box).getByText('Answer: Soon')).toBeInTheDocument();
    click('Keep it', box);
    click('Keep it', await dialog());
    await gone();
    expect(api.to(`POST ${SHOP}/removals/x2/cancel`)).toHaveLength(1);
  });
});

describe('offers and terms', () => {
  const OFFERS = `GET ${SHOP}/offers`;
  const offer = { id: 'f1', name: 'Launch', commission: 5, from: '2026-12-01', until: null, all: true, vendors: [], active: true };

  test('offers are made, changed and deleted', async () => {
    const api = mockApi({
      [OFFERS]: { items: [offer, { ...offer, id: 'f2', name: 'Pottery', from: null, until: '2027-01-01', all: false, vendors: ['s1'], active: false }] }, [`GET ${SHOP}/vendors`]: list([seller()]),
      [`POST ${SHOP}/offers`]: refused({ commission: 'Offers only lower it.' }), [`PUT ${SHOP}/offers/f2`]: {}, [`DELETE ${SHOP}/offers/f1`]: {},
    });
    show('offers');
    expect(await screen.findByText('Launch')).toBeInTheDocument();
    expect(screen.getByText(/1 sellers/)).toBeInTheDocument();
    click('Add an offer');
    let box = await dialog();
    click('Save', box);
    expect(await within(box).findByText('Name the offer.')).toBeInTheDocument();
    type(/^Name/, 'Spring', box);
    type(/^Commission while it holds/, '101', box);
    type(/^First day/, 'soon', box);
    click('Save', box);
    expect(await within(box).findByText('Enter a percent from 0 to 100 with at most two decimals.')).toBeInTheDocument();
    expect(within(box).getByText('Use a day such as 2026-03-01.')).toBeInTheDocument();
    type(/^Commission while it holds/, '3.5', box);
    type(/^First day/, '2027-03-01', box);
    click('Save', box);
    expect(await within(box).findByText('Offers only lower it.')).toBeInTheDocument();
    expect(api.to(`POST ${SHOP}/offers`)[0]!.body).toEqual({ name: 'Spring', commission: 3.5, from: '2027-03-01', until: '', all: true, vendors: [], active: true });
    click('Cancel', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
    fireEvent.click(screen.getAllByRole('button', { name: 'Change' })[1]!);
    box = await dialog();
    fireEvent.click(await within(box).findByLabelText('Zed Ceramics'));
    fireEvent.click(within(box).getByLabelText('For every seller'));
    click('Save', box);
    await gone();
    expect(api.to(`PUT ${SHOP}/offers/f2`)[0]!.body).toEqual({ name: 'Pottery', commission: 5, from: '', until: '2027-01-01', all: true, vendors: [], active: false });
    fireEvent.click(screen.getAllByRole('button', { name: 'Delete' })[0]!);
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await gone();
    expect(api.to(`DELETE ${SHOP}/offers/f1`)).toHaveLength(0);
    fireEvent.click(screen.getAllByRole('button', { name: 'Change' })[1]!);
    box = await dialog();
    expect(await within(box).findByLabelText('Zed Ceramics')).toBeChecked();
    click('Save', box);
    await gone();
    expect(api.to(`PUT ${SHOP}/offers/f2`)[1]!.body).toMatchObject({ all: false, vendors: ['s1'] });
    fireEvent.click(screen.getAllByRole('button', { name: 'Delete' })[0]!);
    fireEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${SHOP}/offers/f1`)).toHaveLength(1));
  });

  test('a member reads the offers; with none, it says so', async () => {
    mockApi({ [OFFERS]: { items: [] } });
    show('offers', 'member');
    expect(await screen.findByText(/No offers yet/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add an offer' })).not.toBeInTheDocument();
  });

  test('terms are written down; a member only reads them', async () => {
    const PUT = `PUT ${SHOP}/vendors/rules`;
    const api = mockApi({ [`GET ${SHOP}/vendors/rules`]: rules, [PUT]: refused({ agreement: 'Too long.' }) });
    show('terms');
    expect(await screen.findByText(/Version 2/)).toBeInTheDocument();
    type(/^What a seller agrees to/, '', document.body);
    click('Save the terms');
    expect(await screen.findByText('Write what a seller agrees to.')).toBeInTheDocument();
    type(/^What a seller agrees to/, 'Be kind.');
    type(/^Papers a seller has to name/, 'x');
    click('Save the terms');
    expect(await screen.findByText('Enter a whole number.')).toBeInTheDocument();
    type(/^Papers a seller has to name/, '2');
    click('Save the terms');
    expect(await screen.findByText('Too long.')).toBeInTheDocument();
    api.set(PUT, {});
    fireEvent.click(screen.getByLabelText(/^Sellers may book the shop's couriers/));
    click('Save the terms');
    await waitFor(() => expect(api.to(PUT)).toHaveLength(2));
    expect(api.to(PUT)[1]!.body).toEqual({ agreement: 'Be kind.', papersNeeded: 2, noticeDays: 7, couriers: true });
  });

  test('terms are read-only for a member', async () => {
    mockApi({ [`GET ${SHOP}/vendors/rules`]: rules });
    show('terms', 'member');
    expect(await screen.findByText(/Version 2/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save the terms' })).not.toBeInTheDocument();
  });
});
