import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { address, choose, click, dialog, M, open, page, pick, product, SHOP, type, variant } from '../test/fixtures.tsx';
import { ProductsPage } from './ProductsPage.tsx';

vi.mock('react-chartjs-2', () => import('../test/charts.tsx'));

const ONE = `${SHOP}/products/p1`;
const STATUS = `POST ${SHOP}/products/status`;
const show = (path = '/o/acme/products/p1', role: 'admin' | 'member' = 'admin') => open(<ProductsPage title="Products" />, path, role);
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('the list', () => {
  const jar = record({ name: 'Glass jar', status: 'draft' }, { id: 'p2' });
  const rows = page([product().record, jar]);

  test('filters by category and opens a product', async () => {
    const api = mockApi({ [`GET ${M('products')}`]: rows, [`GET ${M('categories')}`]: page([record({ name: 'Shirts' }, { id: 'cat1' })]), [`GET ${ONE}`]: product() });
    show('/o/acme/products');
    await screen.findByText('Glass jar');
    expect(screen.getByText('Low stock')).toBeInTheDocument();
    await pick(/Category/, 'shi', 'Shirts');
    await waitFor(() => expect(api.to(`GET ${M('products')}`).at(-1)!.query.get('f.category')).toBe('cat1'));
    fireEvent.click(await screen.findByText('Cotton shirt'));
    expect(address()).toBe('/o/acme/products/p1');
    fireEvent.click(await screen.findByRole('button', { name: 'Products' }));
    click('New product');
    expect(address()).toBe('/o/acme/products/new');
    click('Cancel');
    expect(address()).toBe('/o/acme/products');
  });

  test('puts many on sale and says which could not', async () => {
    const refused = { id: 'p2', ok: false, error: 'It needs a photo.' };
    const api = mockApi({ [`GET ${M('products')}`]: rows, [STATUS]: { results: [{ id: 'p1', ok: true }, refused] } });
    show('/o/acme/products');
    await screen.findByText('Glass jar');
    const tick = (name: string) => fireEvent.click(screen.getByRole('checkbox', { name: `Select ${name}` }));
    tick('Cotton shirt');
    tick('Glass jar');
    click('Put on sale');
    expect(await screen.findByText('Put on sale: 2 products?')).toBeInTheDocument();
    click('Put on sale', await dialog());
    expect(await screen.findByText('1 not changed. It needs a photo.')).toBeInTheDocument();
    expect(api.to(STATUS)[0]!.body).toEqual({ ids: ['p1', 'p2'], status: 'active' });

    await gone();
    tick('Cotton shirt');
    api.set(STATUS, { results: [refused] });
    click('Archive');
    expect(await screen.findByText('Archive: 1 product?')).toBeInTheDocument();
    click('Archive', await dialog());
    await waitFor(() => expect(api.to(STATUS)).toHaveLength(2));
    await gone();
    api.set(STATUS, { results: [{ id: 'p2', ok: true }] });
    click('Archive');
    click('Archive', await dialog());
    await waitFor(() => expect(screen.queryByText(/not changed/)).not.toBeInTheDocument());
  });
});

describe('many products at once', () => {
  const BULK = `POST ${SHOP}/products/bulk`;
  const PARCELS = `POST ${SHOP}/parcels`;
  const rows = page([product().record, record({ name: 'Glass jar', status: 'draft' }, { id: 'p2' })]);

  test('files ticked products and gives them a parcel', async () => {
    const api = mockApi({ [`GET ${M('products')}`]: rows, [`GET ${M('categories')}`]: page([record({ name: 'Shirts' }, { id: 'cat1' })]), [`GET ${SHOP}/warehouses`]: { items: [{ id: 'w2', name: 'South store' }] }, [BULK]: { results: [{ id: 'p1', ok: true }, { id: 'p2', ok: false, error: 'It was deleted.' }] } });
    show('/o/acme/products');
    await screen.findByText('Glass jar');
    for (const name of ['Cotton shirt', 'Glass jar']) fireEvent.click(screen.getByRole('checkbox', { name: `Select ${name}` }));
    click('Category, brand, parcel');
    const box = await dialog();
    expect(within(box).getByText('Change 2 products')).toBeInTheDocument();
    type('Weight (g)', '1.5', box);
    click('Change them', box);
    expect(await within(box).findByText('Enter a whole number.')).toBeInTheDocument();
    expect(api.to(BULK)).toHaveLength(0);
    type('Weight (g)', '300', box);
    await pick(/Category/, 'shi', 'Shirts', box);
    await choose('Warehouse', 'South store', box);
    click('Change them', box);
    expect(await within(box).findByText('1 not changed. It was deleted.')).toBeInTheDocument();
    expect(api.to(BULK)[0]!.body).toEqual({ ids: ['p1', 'p2'], category: 'cat1', warehouse: 'w2', parcel: { weight: 300 } });
    api.set(BULK, { results: [{ id: 'p1', ok: true }] });
    click('Change them', box);
    await gone();
    expect(screen.getByText('Changed: 1')).toBeInTheDocument();
  });

  test('one product alone, and Cancel', async () => {
    mockApi({ [`GET ${M('products')}`]: rows });
    show('/o/acme/products');
    await screen.findByText('Glass jar');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select Glass jar' }));
    click('Category, brand, parcel');
    const box = await dialog();
    expect(within(box).getByText('Change 1 product')).toBeInTheDocument();
    click('Cancel', box);
    await gone();
  });

  test('parcel sizes come from a CSV file', async () => {
    const api = mockApi({ [`GET ${M('products')}`]: rows, [PARCELS]: { status: 422, body: { error: 'Look again.', fields: { csv: 'The file needs a column SKU.' } } } });
    show('/o/acme/products');
    await screen.findByText('Glass jar');
    click('Parcel sizes');
    const box = await dialog();
    expect(within(box).getByRole('link', { name: 'Download the file' })).toHaveAttribute('href', `${SHOP}/parcels`);
    click('Read the file', box);
    expect(await within(box).findByText('Choose a file first.')).toBeInTheDocument();
    const choose = (files: File[]) => fireEvent.change(within(box).getByLabelText('CSV file'), { target: { files } });
    choose([new File(['Code\nA'], 'wrong.csv')]);
    click('Read the file', box);
    expect(await within(box).findByText('The file needs a column SKU.')).toBeInTheDocument();
    choose([new File(['SKU,Weight (g)\nSKU-1,5'], 'parcels.csv')]);
    expect(within(box).getByText('parcels.csv')).toBeInTheDocument();
    api.set(PARCELS, { changed: 1, same: 2, problems: [{ row: 4, sku: 'NO', problem: 'No product has this SKU.' }] });
    click('Read the file', box);
    expect(await within(box).findByText('Changed: 1. Already so: 2. Left out: 1.')).toBeInTheDocument();
    expect(within(box).getByText('No product has this SKU.')).toBeInTheDocument();
    expect(api.to(PARCELS).at(-1)!.body).toEqual({ csv: 'SKU,Weight (g)\nSKU-1,5' });
    api.set(PARCELS, { changed: 3, same: 0, problems: [] });
    click('Read the file', box);
    expect(await within(box).findByText('Changed: 3. Already so: 0. Left out: 0.')).toBeInTheDocument();
    expect(within(box).queryByText('No product has this SKU.')).not.toBeInTheDocument();
    choose([]);
    expect(within(box).queryByText('parcels.csv')).not.toBeInTheDocument();
    click('Cancel', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
  });
});

describe('a product', () => {
  test('shows its variants, photos, texts and movements', async () => {
    const other = variant({ id: 'v2', label: '', sku: 'SKU-2', barcode: '', compareAtPrice: null, cost: null, image: null, active: false, stock: 0, weight: null, length: 30, width: 20 });
    const api = mockApi({ [`GET ${ONE}`]: product({ variants: [variant(), other], facets: [{ filter: 'f-m', values: ['Linen', 'Cotton blend'] }] }), [`GET ${M('stock-movements')}`]: page([]) });
    show();
    expect(await screen.findByRole('heading', { name: 'Cotton shirt' })).toBeInTheDocument();
    expect(screen.getByText('4 pieces in 3 orders')).toBeInTheDocument();
    expect(screen.getByText('4.5 of 5')).toBeInTheDocument();
    expect(screen.getByText('200 g')).toBeInTheDocument();
    expect(screen.getByText('30 × 20 × ? cm')).toBeInTheDocument();
    expect(screen.getByText('Linen, Cotton blend')).toBeInTheDocument();
    expect(screen.getByText(/Cotton shirt \(not on sale\)/)).toBeInTheDocument();
    expect(screen.getByText('A description (a good idea)')).toBeInTheDocument();
    expect(screen.getByText('Shirts')).toBeInTheDocument();
    const tab = (name: RegExp) => fireEvent.click(screen.getByRole('tab', { name }));
    tab(/Photos/);
    expect(screen.getByRole('img', { name: 'front.png' })).toHaveAttribute('src', '/api/o/acme/files/f1');
    tab(/Texts/);
    for (const text of ['Soft and light', 'Wear it', 'Wash cold', 'Soft', 'Cotton', 'Does it shrink?']) expect(screen.getByText(text)).toBeInTheDocument();
    tab(/Stock movements/);
    expect(await screen.findByText('Nothing moved yet.')).toBeInTheDocument();
    expect(api.to(`GET ${M('stock-movements')}`)[0]!.query.get('f.product')).toBe('p1');
  });

  test('what happened with it, and labels for its variants', async () => {
    const days = [{ day: '2026-12-17', views: 4, units: 1, sales: 100, in: 0, out: 1 }, { day: '2026-12-18', views: 6, units: 2, sales: 200, in: 5, out: 2 }];
    const ACTIVITY = `GET ${ONE}/activity`;
    const shelf = variant({ batch: 'B7', madeOn: '2026-01-01', expiresOn: '2026-12-01', expired: true, least: 2, most: 12 });
    const api = mockApi({
      [`GET ${ONE}`]: product({ variants: [shelf, variant({ id: 'v2', expiresOn: '2027-03-01' })] }),
      [ACTIVITY]: { days, changes: [{ at: '2026-12-18T10:00:00Z', by: 'asha@acme.com', what: ['Price', 'Texts'] }], views: 10, units: 3, sales: 300, in: 5, out: 3, rate: 30 },
    });
    show();
    expect(await screen.findByText(`Batch B7 · made ${formatDate('2026-01-01')} · past its date since ${formatDate('2026-12-01')} · at least 2 in an order · at most 12 in an order`)).toBeInTheDocument();
    expect(screen.getByText(`keeps until ${formatDate('2027-03-01')}`)).toBeInTheDocument();
    click('Print labels');
    const box = await dialog();
    expect(within(box).getAllByRole('img', { name: 'Barcode of 890' })).toHaveLength(2);
    click('Close', box);
    await gone();
    fireEvent.click(screen.getByRole('tab', { name: 'Activity' }));
    expect(await screen.findByText('30 for every 100 times it was opened')).toBeInTheDocument();
    expect(screen.getByText('Price, Texts')).toBeInTheDocument();
    expect(await screen.findByText(JSON.stringify([[formatDate('2026-12-17'), formatDate('2026-12-18')], [4, 6]]))).toBeInTheDocument();
    expect(api.to(ACTIVITY)).toHaveLength(1);
  });

  test('nothing was changed lately', async () => {
    mockApi({ [`GET ${ONE}`]: product(), [`GET ${ONE}/activity`]: { days: [], changes: [], views: 0, units: 0, sales: 0, in: 0, out: 0, rate: 0 } });
    show('/o/acme/products/p1?selectedtab=activity');
    expect(await screen.findByText('Nothing was changed lately.')).toBeInTheDocument();
  });

  test('one with nothing yet', async () => {
    const empty = { highlights: [], specifications: [], questions: [], howToUse: '', care: '' };
    mockApi({
      [`GET ${ONE}`]: product({
        values: { status: 'archived', images: null, tags: null, shortDescription: null, trackStock: false, stockStatus: 'not-tracked', reviewCount: 0, returnable: false, allowBackorder: true }, content: empty, recent: undefined,
      }),
    });
    show();
    expect(await screen.findByText('None yet')).toBeInTheDocument();
    expect(screen.getAllByText('Not tracked').length).toBe(2);
    expect(screen.queryByRole('button', { name: 'Archive' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: /Photos/ }));
    expect(screen.getByText('No photos yet.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: /Texts/ }));
    expect(screen.getByText(/No texts yet/)).toBeInTheDocument();
  });

  test('texts without questions or facts leave those cards out', async () => {
    mockApi({ [`GET ${ONE}`]: product({ content: { highlights: [], specifications: [], questions: [], howToUse: '', care: 'Wash cold' } }) });
    show('/o/acme/products/p1?selectedtab=texts');
    expect(await screen.findByText('Wash cold')).toBeInTheDocument();
    expect(screen.queryByText('Facts')).not.toBeInTheDocument();
  });

  test('goes on and off sale, and into the archive', async () => {
    const api = mockApi({ [`GET ${ONE}`]: product({ values: { status: 'draft' } }), [STATUS]: { results: [{ id: 'p1', ok: false, error: 'It needs a photo.' }] } });
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Put on sale' }));
    expect(await screen.findByText('It needs a photo.')).toBeInTheDocument();
    api.set(STATUS, { results: [{ id: 'p1', ok: true }] });
    api.set(`GET ${ONE}`, product());
    click('Put on sale');
    fireEvent.click(await screen.findByRole('button', { name: 'Take off sale' }));
    await waitFor(() => expect(api.to(STATUS)[2]!.body).toEqual({ ids: ['p1'], status: 'draft' }));
    click('Archive');
    await waitFor(() => expect(api.to(STATUS)[3]!.body).toEqual({ ids: ['p1'], status: 'archived' }));
  });

  test('changes the stock of its variants', async () => {
    const api = mockApi({ [`GET ${ONE}`]: product(), [`POST ${SHOP}/stock`]: { lines: [] } });
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Change stock' }));
    const box = await dialog();
    type('Pieces of Cotton shirt (M)', '3', box);
    click('Save the stock', box);
    await gone();
    expect(api.to(`GET ${ONE}`)).toHaveLength(2);
    click('Change stock');
    click('Cancel', await dialog());
    await gone();
  });

  test('a copy opens in its form', async () => {
    const copy = product();
    mockApi({ [`GET ${ONE}`]: product(), [`POST ${ONE}/duplicate`]: { ...copy, record: { ...copy.record, id: 'p9' } } });
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Make a copy' }));
    await waitFor(() => expect(address()).toBe('/o/acme/products/p9/edit'));
  });

  test('an admin deletes it after saying yes; a member cannot', async () => {
    const api = mockApi({ [`GET ${ONE}`]: product(), [`GET ${M('products')}`]: page([]), [`DELETE ${ONE}`]: { status: 409, body: { error: 'Orders wait for it.' } } });
    const { unmount } = show(undefined, 'member');
    await screen.findByRole('button', { name: 'Edit' });
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    unmount();
    show();
    const remove = async (answer: string) => {
      fireEvent.click(await screen.findByRole('button', { name: 'Delete' }));
      click(answer, await dialog());
      await gone();
    };
    await remove('Cancel');
    expect(api.to(`DELETE ${ONE}`)).toHaveLength(0);
    await remove('Delete');
    expect(await screen.findByText('Orders wait for it.')).toBeInTheDocument();
    api.set(`DELETE ${ONE}`, new Response(null, { status: 204 }));
    await remove('Delete');
    await waitFor(() => expect(address()).toBe('/o/acme/products'));
  });

  test('one that does not load can be tried again, and a wrong address leads back', async () => {
    const api = mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'No such product.' } }, [`GET ${M('products')}`]: page([]) });
    const { unmount } = show();
    expect(await screen.findByText('No such product.')).toBeInTheDocument();
    api.set(`GET ${ONE}`, product());
    click('Try again');
    expect(await screen.findByRole('heading', { name: 'Cotton shirt' })).toBeInTheDocument();
    unmount();
    show('/o/acme/products/p1/else');
    click('Back to the list');
    expect(await screen.findByText('No products here.')).toBeInTheDocument();
  });
});

test('the pieces of a page stand in their own groups', async () => {
  mockApi({ [`GET ${ONE}`]: product() });
  show();
  expect(within(await screen.findByRole('complementary', { name: 'Details' })).getByText('Ready to sell')).toBeInTheDocument();
});
