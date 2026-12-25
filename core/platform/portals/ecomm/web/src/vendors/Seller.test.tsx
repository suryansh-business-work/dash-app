import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { choose, click, dialog, open, parcel, SHOP, type } from '../test/fixtures.tsx';
import { AT, bare, link, order, place, removal, request, rules, seller } from '../test/vendors.tsx';
import { SellerPage } from './SellerPage.tsx';
import { TeamPage } from './TeamPage.tsx';

vi.mock('react-chartjs-2', () => import('../test/charts.tsx'));

const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const refused = (fields: Record<string, string>) => ({ status: 422, body: { error: 'Look again.', fields } });
const rows = <T,>(items: T[]) => ({ items, total: items.length, page: 1, pageSize: 25 });
const show = (tab = 'overview') => open(<SellerPage title="My seller pages" />, `/o/acme/seller?selectedtab=${tab}`, 'member');
const ME = `GET ${SHOP}/seller`;

describe('who may open the seller pages', () => {
  test('somebody who is no seller is told so', async () => {
    mockApi({ [ME]: { status: 403, body: { error: 'These pages are for the shop\'s sellers.' } } });
    show();
    expect(await screen.findByText(/These pages are for the shop's sellers/)).toBeInTheDocument();
  });

  test.each([
    ['pending', 'Waiting for the shop', /looking at your application/],
    ['rejected', 'Turned down', /did not accept/],
    ['suspended', 'Paused', /paused your selling/],
    ['removed', 'Removed', /no longer a seller/],
  ])('a seller that is %s sees what became of them', async (status, chip, text) => {
    mockApi({ [ME]: seller({ status, note: 'Ask us', submittedAt: status === 'removed' ? null : AT }) });
    show();
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(screen.getByText(chip)).toBeInTheDocument();
    expect(screen.getByText(/Ask us/)).toBeInTheDocument();
  });

  test('a seller without a note sees none', async () => {
    mockApi({ [ME]: seller({ status: 'pending', note: '' }) });
    show();
    expect(await screen.findByText('The shop is looking at your application. You will get an email when there is an answer.')).toBeInTheDocument();
  });
});

describe('the application', () => {
  const PUT = `PUT ${SHOP}/seller/application`;
  const SUBMIT = `POST ${SHOP}/seller/application/submit`;

  test('goes through four steps, can be kept for later and is sent with the terms', async () => {
    const api = mockApi({ [ME]: bare(), [PUT]: {}, [SUBMIT]: refused({ papers: 'Send at least 1 paper.' }) });
    show();
    expect(await screen.findByRole('group', { name: 'Your business' })).toBeInTheDocument();
    type(/^How you are called/, '');
    click('Next');
    expect(await screen.findByText('Name your business.')).toBeInTheDocument();
    expect(screen.getByText('Enter the name on your papers.')).toBeInTheDocument();
    expect(screen.getByText('Say in a few words what you sell (at least 20 characters).')).toBeInTheDocument();
    type(/^How you are called/, 'Tom Tools');
    type(/^Name on your papers/, 'Tom Tools LLP');
    type(/^What you sell/, 'Hammers, saws and other tools');
    type(/^Address of your logo/, 'http://tom.example/logo.png');
    click('Next');
    expect(await screen.findByText('Use an address that starts with https://.')).toBeInTheDocument();
    type(/^Address of your logo/, 'https://tom.example/logo.png');
    click('Save for later');
    await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
    expect(api.to(PUT)[0]!.body).toMatchObject({ name: 'Tom Tools', profile: { legalName: 'Tom Tools LLP', logo: 'https://tom.example/logo.png' }, step: 1 });
    click('Next');
    expect(await screen.findByRole('group', { name: 'Where you are' })).toBeInTheDocument();
    click('Next');
    expect(await screen.findByText('Name a person to ask.')).toBeInTheDocument();
    expect(screen.getByText('Use a phone number with at least 10 digits.')).toBeInTheDocument();
    expect(screen.getByText('Use 3 to 10 characters.')).toBeInTheDocument();
    type('Name on the parcel', 'Tom');
    type('Phone at the address', '9876543210');
    type('Address', '2 Mill Road');
    type('City', 'Pune');
    type('State or region', 'MH');
    type('Postal code', '411001');
    type('Country', 'India');
    click('Next');
    expect(await screen.findByRole('group', { name: 'Papers' })).toBeInTheDocument();
    click('Next');
    expect(await screen.findByText('Say what this paper is.')).toBeInTheDocument();
    expect(screen.getByText('Enter its number.')).toBeInTheDocument();
    type(/^Paper 1: what it is/, 'GST certificate');
    type(/^Paper 1: its number/, '27AAA');
    click('Next');
    expect(await screen.findByText('Sell honestly.')).toBeInTheDocument();
    click('Send the application');
    expect(await screen.findByText('Agree to the terms to send the application.')).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('I have read the terms and agree to them'));
    click('Send the application');
    expect(await screen.findByText('Send at least 1 paper.')).toBeInTheDocument();
    expect(await screen.findByRole('group', { name: 'Papers' })).toBeInTheDocument();
    expect(api.to(SUBMIT)[0]!.body).toEqual({ accept: true, version: 2 });
    api.set(SUBMIT, {});
    api.set(ME, seller({ status: 'pending' }));
    click('Next');
    await screen.findByText('Sell honestly.');
    click('Send the application');
    expect(await screen.findByText(/looking at your application/)).toBeInTheDocument();
    expect(api.to(PUT).at(-1)!.body).toMatchObject({ step: 4, papers: [{ kind: 'GST certificate', number: '27AAA', note: '' }] });
  });

  test('asks for changes, and for no papers when the shop wants none', async () => {
    mockApi({ [ME]: seller({ status: 'changes', note: 'Add a licence', papers: [], rules: { ...rules, papersNeeded: 0 } }) });
    show();
    expect(await screen.findByText('The shop asks for changes: Add a licence')).toBeInTheDocument();
    click('Next');
    await screen.findByRole('group', { name: 'Where you are' });
    click('Next');
    expect(await screen.findByText('The shop asks for no papers.')).toBeInTheDocument();
  });

  test('keeps the papers it has', async () => {
    mockApi({ [ME]: seller({ status: 'draft', rules: { ...rules, papersNeeded: 0 } }) });
    show();
    await screen.findByRole('group', { name: 'Your business' });
    click('Next');
    await screen.findByRole('group', { name: 'Where you are' });
    click('Next');
    expect(await screen.findByDisplayValue('GST certificate')).toBeInTheDocument();
  });
});

describe('the seller workspace', () => {
  const dash = {
    all: { orders: 4, units: 7, sales: 900, commission: 90, payout: 810, open: 1 }, month: { orders: 2, units: 3, sales: 300, commission: 30, payout: 270, open: 1 }, toShip: 2, products: 3, commission: 10,
    top: [{ product: 'p1', name: 'Mug', units: 5, sales: 500 }], low: [{ product: 'p1', name: 'Mug', stock: 1 }],
  };

  test('the overview shows the figures, or says nothing was sold', async () => {
    const api = mockApi({ [ME]: seller(), [`GET ${SHOP}/seller/dashboard`]: dash });
    show();
    expect(await screen.findByText('Mug: 5 sold, ₹500.00')).toBeInTheDocument();
    expect(screen.getByText('Low on stock: Mug (1)')).toBeInTheDocument();
    expect(screen.getByText('The shop keeps 10%')).toBeInTheDocument();
    api.set(`GET ${SHOP}/seller/dashboard`, { ...dash, top: [], low: [] });
    fireEvent.click(screen.getByRole('tab', { name: 'Orders' }));
    fireEvent.click(screen.getByRole('tab', { name: 'Overview' }));
    expect(await screen.findByText('Nothing sold yet.')).toBeInTheDocument();
    expect(screen.queryByText(/Low on stock/)).not.toBeInTheDocument();
  });

  test('a seller books the courier, puts the address right and cancels', async () => {
    const ONE = `${SHOP}/seller/orders/o1`;
    const can = { address: true, cancel: true };
    const prices = { currency: 'INR', at: 1, rates: [{ courier: '9', name: 'Swift', price: 60, days: 2, cod: true, recommended: true }] };
    const mine = parcel({ warehouse: 'Zed - Workshop', prices, can: { rates: true, book: true } });
    const api = mockApi({
      [ME]: seller(), [`GET ${SHOP}/seller/orders`]: rows([order()]), [`GET ${ONE}`]: order({ parcels: [mine], can }),
      [`POST ${ONE}/parcel/book`]: {}, [`POST ${ONE}/parcel/retry`]: {}, [`POST ${ONE}/address`]: {}, [`POST ${ONE}/cancel`]: {},
    });
    show('orders');
    fireEvent.click(await screen.findByText('ORD-1001'));
    fireEvent.click(await screen.findByRole('button', { name: 'Book Swift' }));
    expect(await screen.findByText(/The shop pays the courier, who fetches the parcel at Zed - Workshop/)).toBeInTheDocument();
    api.set(`GET ${ONE}`, order({ parcels: [parcel({ status: 'failed-delivery', courier: 'Swift', labelUrl: 'https://label.example/1.pdf', can: { label: true, track: true, answer: true } })], can }));
    click('Book the courier');
    expect(await screen.findByRole('link', { name: 'Open the label' })).toHaveAttribute('href', 'https://label.example/1.pdf');
    expect(api.to(`POST ${ONE}/parcel/book`)[0]!.body).toEqual({ courier: '9' });
    expect(screen.queryByRole('button', { name: 'Packed or shipped' })).not.toBeInTheDocument();
    click('Try again: ORD-1001');
    click('Try again', await screen.findByRole('dialog', { name: /Try to deliver again/ }));
    await waitFor(() => expect(api.to(`POST ${ONE}/parcel/retry`)).toHaveLength(1));

    fireEvent.click(await screen.findByRole('button', { name: 'Change the address' }));
    let box = await screen.findByRole('dialog', { name: 'Where order ORD-1001 goes' });
    type(/^City/, 'Nashik', box);
    click('Save', box);
    await waitFor(() => expect(api.to(`POST ${ONE}/address`)[0]!.body).toMatchObject({ address: { city: 'Nashik' } }));
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel the order' }));
    box = await screen.findByRole('dialog', { name: 'Cancel order ORD-1001' });
    type(/^Why/, 'Sold out', box);
    click('Cancel the order', box);
    await waitFor(() => expect(api.to(`POST ${ONE}/cancel`)[0]!.body).toEqual({ note: 'Sold out' }));
  });

  test('orders are packed and shipped by the seller', async () => {
    const SHIP = `POST ${SHOP}/seller/orders/o1/ship`;
    const shipped = order({ fulfil: { status: 'packed', courier: '', tracking: '', url: '', note: '', at: AT, by: 'sofia@acme.com' } });
    const api = mockApi({
      [ME]: seller(), [`GET ${SHOP}/seller/orders`]: rows([order({ id: 'o3', number: 'ORD-1003' }), order({ id: 'o4', number: 'ORD-1004', canShip: false }), order(), order({ id: 'o2', number: 'ORD-1002', canShip: false, fulfil: { status: 'shipped', courier: 'Swift', tracking: 'T1', url: '', note: 'Done', at: AT, by: 'x' } })]),
      [`GET ${SHOP}/seller/orders/o1`]: order(), [`GET ${SHOP}/seller/orders/o2`]: order({ id: 'o2', number: 'ORD-1002', canShip: false, cod: true, fulfil: { status: 'shipped', courier: 'Swift', tracking: 'T1', url: '', note: 'Done', at: AT, by: 'x' } }),
      [`GET ${SHOP}/seller/orders/o3`]: { status: 404, body: { error: 'No such order.' } }, [`GET ${SHOP}/seller/orders/o4`]: order({ id: 'o4', number: 'ORD-1004', canShip: false }),
      [SHIP]: refused({ tracking: 'Needed when it is handed over.' }),
    });
    show('orders');
    fireEvent.click(await screen.findByText('ORD-1001'));
    let box = await dialog();
    expect(await within(box).findByText('Not packed yet.')).toBeInTheDocument();
    expect(within(box).getByText('2 x Mug (L) (ZM): ₹200.00')).toBeInTheDocument();
    click('Packed or shipped', box);
    box = await dialog();
    await choose(/^What happened/, 'Handed to the courier', box);
    click('Save', box);
    expect(await within(box).findByText('Needed when it is handed over.')).toBeInTheDocument();
    api.set(SHIP, {});
    api.set(`GET ${SHOP}/seller/orders/o1`, shipped);
    type(/^Tracking number/, 'T9', box);
    click('Save', box);
    await waitFor(() => expect(api.to(SHIP)).toHaveLength(2));
    expect(api.to(SHIP)[1]!.body).toEqual({ status: 'shipped', courier: '', tracking: 'T9', note: '' });
    box = await dialog();
    expect(await within(box).findByText('Packed')).toBeInTheDocument();
    click('Close', box);
    await gone();
    fireEvent.click(screen.getByText('ORD-1004'));
    box = await dialog();
    expect(await within(box).findByText('It cannot be sent yet: the order is not paid, or it was cancelled.')).toBeInTheDocument();
    click('Close', box);
    await gone();
    fireEvent.click(screen.getByText('ORD-1002'));
    box = await dialog();
    expect(await within(box).findByText('The buyer pays at the door.')).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Packed or shipped' })).not.toBeInTheDocument();
    click('Close', box);
    await gone();
    fireEvent.click(screen.getByText('ORD-1003'));
    expect(await screen.findByText(/No such order/)).toBeInTheDocument();
  });

  test('a seller counts their stock and takes a product off for a while', async () => {
    const STOCK = `POST ${SHOP}/seller/products/p1/stock`;
    const SALE = `PUT ${SHOP}/seller/products/p1/on-sale`;
    const mug = { id: 'p1', name: 'Mug', status: 'active', sku: 'ZM', price: 100, stock: 4, stockStatus: 'in-stock', waiting: false, paused: false };
    const api = mockApi({
      [ME]: seller(), [`GET ${SHOP}/seller/listings`]: rows([]), [`GET ${SHOP}/seller/products`]: rows([mug]),
      [`GET ${SHOP}/seller/products/p1`]: { record: { values: {} }, warehouse: '', variants: [{ id: 'v1', options: ['S'], price: 100, stock: 4 }, { id: 'v2', options: ['M'], price: 100, stock: 0 }] },
      [STOCK]: refused({ 'lines.0': 'No such size.' }), [SALE]: {},
    });
    show('products');
    const open = async () => { fireEvent.click(await screen.findByText('Mug')); return dialog(); };
    let box = await open();
    expect(await within(box).findByText(/^S: .*4 in stock/)).toBeInTheDocument();
    click('Change the stock', box);
    box = await dialog();
    type(/^S/, 'x', box);
    click('Save the stock', box);
    expect(await within(box).findByText('Enter a whole number.')).toBeInTheDocument();
    type(/^S/, '9', box);
    click('Save the stock', box);
    expect(await within(box).findByText('No such size.')).toBeInTheDocument();
    api.set(STOCK, { lines: [] });
    click('Save the stock', box);
    await gone();
    expect(api.to(STOCK)[1]!.body).toEqual({ lines: [{ variant: 'v1', count: 9 }], note: '' });
    // Nothing changed: nothing is sent.
    api.set(`GET ${SHOP}/seller/products/p1`, { record: { values: {} }, warehouse: '', variants: [{ id: 'v1', options: [], price: 100, stock: 9 }] });
    box = await open();
    await within(box).findByText(/^Mug: .*9 in stock/);
    click('Change the stock', box);
    expect(within(await dialog()).getByLabelText(/^Pieces/)).toHaveValue('9');
    click('Save the stock', await dialog());
    await gone();
    expect(api.to(STOCK)).toHaveLength(2);

    box = await open();
    click('Take it off for a while', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(SALE)).toHaveLength(0);
    fireEvent.click(await within(box).findByRole('button', { name: 'Take it off for a while' }));
    api.set(`GET ${SHOP}/seller/products`, rows([{ ...mug, status: 'draft', paused: true }]));
    fireEvent.click(await screen.findByRole('button', { name: 'Take it off' }));
    await gone();
    expect(await screen.findByText('Off for a while')).toBeInTheDocument();
    api.set(SALE, refused({}));
    box = await open();
    click('Put it back on sale', box);
    await waitFor(() => expect(api.to(SALE)).toHaveLength(2));
    api.set(SALE, {});
    fireEvent.click(await within(box).findByRole('button', { name: 'Put it back on sale' }));
    await gone();
    expect(api.to(SALE).map((c) => (c.body as { on: boolean }).on)).toEqual([false, true, true]);
  });

  test('products are asked for, changed, sent again and taken back', async () => {
    const POST = `POST ${SHOP}/seller/listings`;
    const product = (change = {}) => ({ id: 'p1', name: 'Mug', status: 'active', sku: 'ZM', price: 100, stock: 4, stockStatus: 'low-stock', waiting: false, paused: false, ...change });
    const jug = { stock: 3, options: [], sku: '', barcode: '', price: '12.50', compareAtPrice: null, cost: null, weight: 350, length: null, width: null, height: null, image: null, active: true, batch: '', madeOn: null, expiresOn: null, least: null, most: null };
    const full = (variants: Array<Record<string, unknown>>, change = {}) => ({
      record: { values: { name: 'Mug', shortDescription: 'Blue', description: 'Big', category: { id: 'c1', title: 'Cups' }, brand: 'b1', returnable: false } }, options: [], variants, warehouse: 'w1', ...change,
    });
    const api = mockApi({
      [ME]: seller(), [`GET ${SHOP}/seller/products`]: rows([product(), product({ id: 'p2', name: 'Plate', waiting: true, price: null, status: 'draft' })]),
      [`GET ${SHOP}/seller/lookups`]: { categories: [{ id: 'c1', name: 'Cups' }], brands: [{ id: 'b1', name: 'Zed' }], places: [{ id: 'w1', name: 'Workshop' }] },
      [`GET ${SHOP}/seller/products/p1`]: full([{ id: 'v1', sku: 'ZM', price: 100, stock: 4, options: [], weight: 300, image: null, active: true }]),
      [`GET ${SHOP}/seller/products/p2`]: full([{ id: 'v2', sku: 'P', price: 5, stock: 2, options: ['S'] }, { id: 'v3', sku: 'Q', price: 6, stock: 0, options: ['M'] }], { record: { values: { name: 'Plate', images: [{ id: 'f1', name: 'plate.png', mime: 'image/png', size: 9 }] } }, options: [{ name: 'Size', values: ['S', 'M'] }], warehouse: '' }),
      [`GET ${SHOP}/seller/listings`]: rows([request(), request({ id: 'r2', title: 'Mug change', status: 'changes', note: 'More photos', kind: 'change', product: 'p1', input: { values: { name: 'Mug', category: 'c1', brand: 'b1', returnable: true }, variants: [{ id: 'v1', sku: 'ZM', price: 90 }] } }), request({ id: 'r3', title: 'Old plate', status: 'approved' }), request({ id: 'r4', title: 'New jug', status: 'changes', input: { values: { name: 'Jug' }, warehouse: 'w1', options: [], variants: [{ sku: 'J', price: 15, stock: 2 }] } })]),
      [POST]: refused({ 'values.name': 'Taken.' }), [`PUT ${SHOP}/seller/listings/r2`]: {}, [`POST ${SHOP}/seller/listings/r1/withdraw`]: {}, [`PUT ${SHOP}/seller/listings/r4`]: {},
    });
    show('products');
    fireEvent.click(await screen.findByRole('button', { name: 'Ask for a new product' }));
    let box = await dialog();
    click('Send to the shop', box);
    expect(await within(box).findByText('Name the product.')).toBeInTheDocument();
    expect(within(box).getByText('Enter a price such as 120 or 99.50.')).toBeInTheDocument();
    type(/^Name/, 'Jug', box);
    type(/^Price/, '12.50', box);
    type(/^In stock/, 'x', box);
    click('Send to the shop', box);
    expect(await within(box).findByText('Enter a whole number.')).toBeInTheDocument();
    type(/^In stock/, '3', box);
    type(/^Weight/, '350', box);
    click('Send to the shop', box);
    expect(await within(box).findByText('Taken.')).toBeInTheDocument();
    expect(api.to(POST)[0]!.body).toEqual({ input: { values: { name: 'Jug', shortDescription: '', description: '', returnable: true, images: [] }, options: [], variants: [jug] } });
    api.set(POST, {});
    click('Category and shipping', box);
    await choose('Category', 'Cups', box);
    await choose('Brand', 'Zed', box);
    await choose('Ships from', 'Workshop', box);
    click('Send to the shop', box);
    await gone();
    expect(api.to(POST)[1]!.body).toEqual({ input: { values: { name: 'Jug', shortDescription: '', description: '', category: 'c1', brand: 'b1', returnable: true, images: [] }, options: [], variants: [jug], warehouse: 'w1' } });

    fireEvent.click(await screen.findByText('Mug'));
    click('Ask for a change', await dialog());
    box = await dialog();
    expect(await within(box).findByDisplayValue('Blue')).toBeInTheDocument();
    expect(within(box).getByLabelText(/^In stock/)).toBeDisabled();
    type(/^Price/, '95', box);
    click('Send to the shop', box);
    await gone();
    expect(api.to(POST)[2]!.body).toEqual({
      product: 'p1',
      input: { values: { name: 'Mug', shortDescription: 'Blue', description: 'Big', category: 'c1', brand: 'b1', returnable: false, images: [] }, options: [], variants: [{ ...jug, id: 'v1', stock: undefined, sku: 'ZM', price: '95', weight: 300 }], warehouse: 'w1' },
    });
    fireEvent.click(screen.getByText('Plate'));
    box = await dialog();
    expect(within(box).getByText('A change waits for the shop.')).toBeInTheDocument();
    click('Ask for a change', box);
    box = await dialog();
    expect((await within(box).findAllByLabelText(/^Name/))[0]).toHaveValue('Plate');
    expect(within(box).queryByLabelText(/^Cost/)).not.toBeInTheDocument();
    // Another size makes another variant, which starts with the first one's price.
    const values = within(box).getByLabelText(/^Values/);
    fireEvent.change(values, { target: { value: 'L' } });
    fireEvent.keyDown(values, { key: 'Enter' });
    await choose('Photo', 'plate.png', await within(box).findByRole('group', { name: 'L' }));
    click('Send to the shop', box);
    await gone();
    expect(api.to(POST)[3]!.body).toMatchObject({ input: { values: { images: ['f1'] }, options: [{ name: 'Size', values: ['S', 'M', 'L'] }], variants: [{ id: 'v2' }, { id: 'v3' }, { stock: 0, options: ['L'], price: '5', image: 'f1' }] } });

    fireEvent.click(await screen.findByText('Hand made mug'));
    box = await dialog();
    expect(within(box).getByText('A new product, sent', { exact: false })).toBeInTheDocument();
    expect(within(box).queryByRole('button', { name: 'Change and send again' })).not.toBeInTheDocument();
    click('Take it back', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(`POST ${SHOP}/seller/listings/r1/withdraw`)).toHaveLength(0);
    fireEvent.click(await within(box).findByRole('button', { name: 'Take it back' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Take it back' }));
    await gone();
    expect(api.to(`POST ${SHOP}/seller/listings/r1/withdraw`)).toHaveLength(1);
    fireEvent.click(screen.getByText('Old plate'));
    box = await dialog();
    expect(within(box).queryByRole('button', { name: 'Take it back' })).not.toBeInTheDocument();
    click('Close', box);
    fireEvent.click(screen.getByText('Mug change'));
    box = await dialog();
    expect(within(box).getByText('The shop says: More photos')).toBeInTheDocument();
    click('Change and send again', box);
    box = await dialog();
    expect(await within(box).findByLabelText(/^Name/)).toHaveValue('Mug');
    click('Send to the shop', box);
    await gone();
    expect(api.to(`PUT ${SHOP}/seller/listings/r2`)[0]!.body).toMatchObject({ input: { variants: [{ id: 'v1', sku: 'ZM', price: '90' }] } });
    fireEvent.click(screen.getByText('New jug'));
    box = await dialog();
    click('Change and send again', box);
    box = await dialog();
    click('Send to the shop', box);
    await gone();
    expect(api.to(`PUT ${SHOP}/seller/listings/r4`)[0]!.body).toMatchObject({ input: { variants: [{ sku: 'J', price: '15', stock: 2 }] } });
  });

  test('places are added with their postal codes, changed and deleted', async () => {
    const POST = `POST ${SHOP}/seller/places`;
    const api = mockApi({
      [ME]: seller(), [`GET ${SHOP}/seller/places`]: { items: [place({ vendorName: undefined, note: 'Add the codes' }), place({ id: 'pl2', name: 'Shop', pincodes: [], status: 'approved' })] },
      [POST]: refused({ 'pincodes.1': 'Not a postal code.', 'address.line1': 'Too long.' }), [`PUT ${SHOP}/seller/places/pl1`]: {}, [`DELETE ${SHOP}/seller/places/pl2`]: {},
    });
    show('places');
    expect(await screen.findByText('Delivers to 411001, 411002')).toBeInTheDocument();
    expect(screen.getByText('Delivers everywhere.')).toBeInTheDocument();
    expect(screen.getByText('The shop says: Add the codes')).toBeInTheDocument();
    click('Add a place');
    let box = await dialog();
    click('Send to the shop', box);
    expect(await within(box).findByText('Name the place.')).toBeInTheDocument();
    expect(within(box).getByText('Say who hands the parcels over.')).toBeInTheDocument();
    type(/^Name of the place/, 'Depot', box);
    type('Name on the parcel', 'Sofia', box);
    type('Phone at the address', '9876543210', box);
    type('Address', '1 Mill Road', box);
    type('City', 'Pune', box);
    type('Postal code', '411001', box);
    type('Country', 'India', box);
    type(/^Postal codes you deliver to/, '411001, 411002\n411003', box);
    click('Send to the shop', box);
    expect(await within(box).findByText('Not a postal code.')).toBeInTheDocument();
    expect(within(box).getByText('Too long.')).toBeInTheDocument();
    expect((api.to(POST)[0]!.body as { pincodes: string[] }).pincodes).toEqual(['411001', '411002', '411003']);
    click('Cancel', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
    fireEvent.click(screen.getAllByRole('button', { name: 'Change' })[0]!);
    box = await dialog();
    click('Send to the shop', box);
    await gone();
    expect((api.to(`PUT ${SHOP}/seller/places/pl1`)[0]!.body as { pincodes: string[] }).pincodes).toEqual(['411001', '411002']);
    fireEvent.click(screen.getAllByRole('button', { name: 'Delete' })[1]!);
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await gone();
    expect(api.to(`DELETE ${SHOP}/seller/places/pl2`)).toHaveLength(0);
    fireEvent.click(screen.getAllByRole('button', { name: 'Delete' })[1]!);
    fireEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${SHOP}/seller/places/pl2`)).toHaveLength(1));
  });

  test('with no places it says so', async () => {
    mockApi({ [ME]: seller(), [`GET ${SHOP}/seller/places`]: { items: [] } });
    show('places');
    expect(await screen.findByText(/No places yet/)).toBeInTheDocument();
  });

  test('the own courier and gateway are sent to the shop', async () => {
    const PUT = (which: string) => `PUT ${SHOP}/seller/connect/${which}`;
    const api = mockApi({
      [ME]: seller({ connect: { courier: link({ mode: 'own', name: 'Swift', note: 'In Integrations', status: 'rejected', answer: 'Use ours' }), gateway: link() } }),
      [PUT('courier')]: refused({ trackingUrl: 'Use the address of a page.' }), [PUT('gateway')]: {},
    });
    show('connect');
    expect(await screen.findByText('The shop says: Use ours')).toBeInTheDocument();
    expect(screen.getByText('The shop\'s own is used.')).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Change' })[0]!);
    let box = await dialog();
    type(/^Tracking page/, 'track', box);
    click('Send to the shop', box);
    expect(await within(box).findByText('Start with https:// and use {awb} where the parcel number goes.')).toBeInTheDocument();
    type(/^Tracking page/, 'https://t.example.com/{awb}', box);
    click('Send to the shop', box);
    expect(await within(box).findByText('Use the address of a page.')).toBeInTheDocument();
    click('Cancel', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
    fireEvent.click(screen.getAllByRole('button', { name: 'Change' })[1]!);
    box = await dialog();
    expect(within(box).queryByLabelText(/^Tracking page/)).not.toBeInTheDocument();
    expect(within(box).queryByLabelText(/^Name of the gateway/)).not.toBeInTheDocument();
    await choose('Who does it', 'My own', box);
    type(/^Name of the gateway/, 'PayFast', box);
    type(/^What the shop should know/, 'Account ending 42', box);
    click('Send to the shop', box);
    await gone();
    expect(api.to(PUT('gateway'))[0]!.body).toEqual({ mode: 'own', name: 'PayFast', trackingUrl: '', note: 'Account ending 42' });
  });

  test('with nothing asked for it says so', async () => {
    mockApi({ [ME]: seller(), [`GET ${SHOP}/seller/removals`]: { items: [] }, [`GET ${SHOP}/seller/products`]: rows([]) });
    show('leave');
    expect(await screen.findByText('Nothing asked for.')).toBeInTheDocument();
  });

  test('a seller asks to take a product away or to leave, and takes it back', async () => {
    const POST = `POST ${SHOP}/seller/removals`;
    const api = mockApi({
      [ME]: seller(), [`GET ${SHOP}/seller/removals`]: { items: [removal({ dueAt: AT, note: 'Fine' }), removal({ id: 'x2', status: 'done', title: 'Plate', note: '' })] },
      [`GET ${SHOP}/seller/products`]: rows([{ id: 'p1', name: 'Mug', status: 'active', sku: 'ZM', price: 1, stock: 1, stockStatus: 'in-stock', waiting: false }]),
      [POST]: refused({ product: 'Not yours.' }), [`POST ${SHOP}/seller/removals/x1/cancel`]: {},
    });
    show('leave');
    expect(await screen.findByText('The shop says: Fine')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Take it back' })).toHaveLength(1);
    click('Take a product away');
    let box = await dialog();
    click('Send to the shop', box);
    expect(await within(box).findAllByText('Fill this in.')).toHaveLength(2);
    await choose(/^Product to take away/, 'Mug', box);
    type(/^Why/, 'Not made', box);
    click('Send to the shop', box);
    expect(await within(box).findByText('Not yours.')).toBeInTheDocument();
    expect(api.to(POST)[0]!.body).toEqual({ product: 'p1', reason: 'Not made' });
    click('Cancel', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
    click('Leave the shop');
    box = await dialog();
    type(/^Why/, 'We stop', box);
    api.set(POST, {});
    click('Send to the shop', box);
    await gone();
    expect(api.to(POST)[1]!.body).toEqual({ reason: 'We stop' });
    click('Take it back');
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await gone();
    expect(api.to(`POST ${SHOP}/seller/removals/x1/cancel`)).toHaveLength(0);
    click('Take it back');
    fireEvent.click(await screen.findByRole('button', { name: 'Keep it' }));
    await waitFor(() => expect(api.to(`POST ${SHOP}/seller/removals/x1/cancel`)).toHaveLength(1));
  });
});

describe('store managers', () => {
  const people = { items: [
    { email: 'mina@acme.com', name: 'Mina', role: 'member', storeManager: false, seller: null },
    { email: 'max@acme.com', name: '', role: 'member', storeManager: true, seller: null },
    { email: 'sofia@acme.com', name: 'Sofia', role: 'member', storeManager: false, seller: 'Zed Ceramics' },
    { email: 'olga@acme.com', name: 'Olga', role: 'owner', storeManager: false, seller: null },
  ] };

  test('an admin chooses them', async () => {
    const api = mockApi({ [`GET ${SHOP}/team`]: people, [`PUT ${SHOP}/team/mina%40acme.com`]: {} });
    open(<TeamPage title="Store managers" />, '/o/acme/team');
    fireEvent.click(await screen.findByRole('switch', { name: 'Mina is a store manager' }));
    await waitFor(() => expect(api.to(`PUT ${SHOP}/team/mina%40acme.com`)).toHaveLength(1));
    expect(api.to(`PUT ${SHOP}/team/mina%40acme.com`)[0]!.body).toEqual({ manager: true });
    expect(screen.getByRole('switch', { name: 'max@acme.com is a store manager' })).toBeChecked();
    expect(screen.getByText('Seller: Zed Ceramics')).toBeInTheDocument();
    expect(screen.getByText('Can already')).toBeInTheDocument();
  });

  test('says when it could not be saved', async () => {
    const PUT = `PUT ${SHOP}/team/mina%40acme.com`;
    const api = mockApi({ [`GET ${SHOP}/team`]: people, [PUT]: { status: 409, body: { error: 'Not now.' } } });
    open(<TeamPage title="Store managers" />, '/o/acme/team');
    fireEvent.click(await screen.findByRole('switch', { name: 'Mina is a store manager' }));
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(1);
  });

  test('a member is told that only admins choose', async () => {
    mockApi({});
    open(<TeamPage title="Store managers" />, '/o/acme/team', 'member');
    expect(await screen.findByText('Only owners and admins choose store managers.')).toBeInTheDocument();
  });
});
