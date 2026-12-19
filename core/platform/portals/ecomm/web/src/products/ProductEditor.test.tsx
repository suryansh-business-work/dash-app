import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { address, choose, click, dialog, M, open, page, product, SHOP, type, variant } from '../test/fixtures.tsx';
import { NEW_VARIANT, withOptions, writtenTexts } from './productForm.ts';
import { ProductsPage } from './ProductsPage.tsx';

const ONE = `${SHOP}/products/p1`;
const show = (path: string) => open(<ProductsPage title="Products" />, path);
/** Types a value of an option and presses Enter. */
function add(value: string, inside: HTMLElement) {
  const input = within(inside).getByRole('combobox', { name: /Values/ });
  fireEvent.change(input, { target: { value } });
  fireEvent.keyDown(input, { key: 'Enter' });
}

test('adds a product with sizes', async () => {
  const api = mockApi({ [`POST ${SHOP}/products`]: { status: 422, body: { error: 'Look again.', fields: { 'variants.1.sku': 'Another product uses this SKU.', variants: 'Keep at least one variant on sale.', slug: 'Taken.' } } }, [`GET ${ONE}`]: product() });
  show('/o/acme/products/new');
  expect(screen.queryByRole('button', { name: 'Write with AI' })).not.toBeInTheDocument();
  const single = screen.getByRole('group', { name: 'This product' });
  type(/^Price/, 'cheap', single);
  type('Weight (g)', '1.5', single);
  type('In stock', 'x', single);
  type('Width (cm)', '2.5', single);
  type('Fewest in an order', '4', single);
  type('Most in an order', '2', single);
  type('Made on', '2026-12-10', single);
  type('Keeps until', '2026-12-01', single);
  click('Add the product');
  expect(await screen.findByText('Name is required')).toBeInTheDocument();
  expect(within(single).getByText('Not below the fewest.')).toBeInTheDocument();
  expect(within(single).getByText('Not before the day it was made.')).toBeInTheDocument();
  expect(within(single).getByText('Enter a price such as 120 or 99.50.')).toBeInTheDocument();
  expect(within(single).getByText('Enter whole grams.')).toBeInTheDocument();
  expect(within(single).getByText('Enter whole centimetres.')).toBeInTheDocument();
  expect(within(single).getByText('Enter a whole number.')).toBeInTheDocument();

  type(/^Name/, 'Cotton shirt');
  type(/^Price/, '100', single);
  type('Weight (g)', '200', single);
  type('In stock', '5', single);
  type('Width (cm)', '20', single);
  type('Most in an order', '8', single);
  type('Batch number', 'B7', single);
  type('Keeps until', '2027-03-01', single);
  click('Add an option');
  click('Add the product');
  expect(await screen.findByText('Name the option.')).toBeInTheDocument();
  expect(screen.getByText('Add at least one value.')).toBeInTheDocument();
  const option = screen.getByRole('group', { name: 'Option 1' });
  type('Name', 'Size', option);
  add('S', option);
  add('M', option);
  const small = await screen.findByRole('group', { name: 'S' });
  // The first variant keeps what the product had; the second starts with its price and weight.
  expect(within(small).getByLabelText('In stock')).toHaveValue('5');
  const medium = screen.getByRole('group', { name: 'M' });
  expect(within(medium).getByLabelText(/^Price/)).toHaveValue('100');
  type('Barcode', '890', medium);
  type('SKU', 'S-M', medium);
  type(/^Old price/, '120', medium);
  type(/^Cost/, '60', medium);
  fireEvent.click(within(medium).getByLabelText('On sale'));

  type('Highlights', ' Soft \n\nLight');
  type('How to use it', 'Wear it');
  type('Care', 'Wash cold');
  click('Add a fact');
  type('Name', 'Material', screen.getByRole('group', { name: 'Fact 1' }));
  type('Value', 'Cotton', screen.getByRole('group', { name: 'Fact 1' }));
  click('Add a question');
  type('Question', 'Does it shrink?', screen.getByRole('group', { name: 'Question 1' }));
  type('Answer', 'No', screen.getByRole('group', { name: 'Question 1' }));
  click('Add the product');
  expect(await screen.findByText('Another product uses this SKU.')).toBeInTheDocument();
  // It belongs to no field, so it stands under the form.
  expect(screen.getByText(/Keep at least one variant on sale\./)).toBeInTheDocument();
  expect(api.to(`POST ${SHOP}/products`)[0]!.body).toMatchObject({
    values: { name: 'Cotton shirt', status: 'draft', category: null, images: null }, options: [{ name: 'Size', values: ['S', 'M'] }],
    variants: [
      { options: ['S'], price: '100', compareAtPrice: null, weight: 200, length: null, width: 20, height: null, stock: 5, image: null, active: true, batch: 'B7', madeOn: '2026-12-10', expiresOn: '2027-03-01', least: 4, most: 8 },
      { options: ['M'], price: '100', compareAtPrice: '120', cost: '60', width: 20, sku: 'S-M', barcode: '890', stock: 0, active: false, batch: '', madeOn: null, least: null },
    ],
    content: { highlights: ['Soft', 'Light'], specifications: [{ name: 'Material', value: 'Cotton' }], questions: [{ name: 'Does it shrink?', value: 'No' }], howToUse: 'Wear it', care: 'Wash cold' },
  });

  api.set(`POST ${SHOP}/products`, () => { throw new TypeError('No network.'); });
  click('Add the product');
  expect(await screen.findByText('No network.')).toBeInTheDocument();
  api.set(`POST ${SHOP}/products`, product());
  click('Add the product');
  await waitFor(() => expect(address()).toBe('/o/acme/products/p1'));
});

test('edits a product: stock is read only, photos are chosen, the AI fills in the texts', async () => {
  const texts = { shortDescription: 'A light shirt', description: '', seoTitle: '', seoDescription: '', highlights: ['Cool'], specifications: [], questions: [], howToUse: '', care: '' };
  const api = mockApi({ [`GET ${ONE}`]: product(), [`PUT ${ONE}`]: product(), [`POST ${ONE}/describe`]: texts, [`GET ${SHOP}/warehouses`]: { items: [{ id: 'w2', name: 'South store' }] } });
  show('/o/acme/products/p1');
  fireEvent.click(await screen.findByRole('button', { name: 'Edit' }));
  const medium = await screen.findByRole('group', { name: 'M' });
  expect(within(medium).getByLabelText('In stock')).toBeDisabled();
  await choose('Photo', 'The first one', medium);
  await choose('Warehouse', 'South store');
  click('Write with AI');
  const box = await dialog();
  type('What should it know?', 'For summer', box);
  click('Write', box);
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(api.to(`POST ${ONE}/describe`)[0]!.body).toEqual({ notes: 'For summer' });
  // Writing does not save.
  expect(api.to(`PUT ${ONE}`)).toHaveLength(0);
  expect(screen.getByLabelText('Highlights')).toHaveValue('Cool');
  expect(screen.queryByLabelText('How often (weeks)')).not.toBeInTheDocument();
  fireEvent.click(screen.getByLabelText('Shoppers may get it again every few weeks'));
  type('How often (weeks)', 'often');
  click('Save the product');
  expect(await screen.findByText('Enter whole numbers, such as 2, 4, 8.')).toBeInTheDocument();
  type('How often (weeks)', '2, 6');
  type('Subscribers pay less (%)', '12');
  click('Save the product');
  await waitFor(() => expect(address()).toBe('/o/acme/products/p1'));
  const body = api.to(`PUT ${ONE}`)[0]!.body as { version: number; subscribe: unknown; warehouse: string; values: Record<string, unknown>; variants: unknown[]; content: unknown };
  expect(body.version).toBe(6);
  expect(body.warehouse).toBe('w2');
  expect(body.subscribe).toEqual({ on: true, weeks: [2, 6], percent: 12 });
  expect(body.values).toMatchObject({ shortDescription: 'A light shirt', category: 'cat1', trackStock: true });
  expect(body.variants).toEqual([{ id: 'v1', options: ['M'], sku: 'SKU-1', barcode: '890', price: '100', compareAtPrice: '120', cost: '60', weight: 200, length: null, width: null, height: null, image: null, active: true, batch: '', madeOn: null, expiresOn: null, least: null, most: null }]);
  // The filters could not be read here: the product keeps what it has of them.
  expect(body).not.toHaveProperty('facets');
  expect(body.content).toMatchObject({ highlights: ['Cool'], care: 'Wash cold', specifications: [{ name: 'Material', value: 'Cotton' }] });
});

test('a photo that left the product is no longer chosen', async () => {
  const api = mockApi({ [`GET ${ONE}`]: product({ variants: [variant({ image: 'gone', weight: null }), variant({ id: 'v2', sku: 'SKU-2', options: ['L'], label: 'L', image: null })] }), [`PUT ${ONE}`]: product() });
  show('/o/acme/products/p1/edit');
  const medium = await screen.findByRole('group', { name: 'M' });
  expect(within(medium).getByRole('combobox', { name: 'Photo' })).not.toHaveTextContent('front.png');
  await choose('Photo', 'front.png', medium);
  click('Save the product');
  await waitFor(() => expect(api.to(`PUT ${ONE}`)[0]!.body).toMatchObject({ variants: [{ image: 'f1', weight: null }, { image: null }] }));
});

test('has values of the shop’s filters; one that left its filter goes with the next save', async () => {
  const filters = page([record({ name: 'Material', choices: ['Cotton', 'Linen'] }, { id: 'f-m' }), record({ name: 'Fit', choices: null }, { id: 'f-f' })]);
  const api = mockApi({ [`GET ${ONE}`]: product({ facets: [{ filter: 'f-m', values: ['Wool'] }] }), [`GET ${M('filters')}`]: filters, [`PUT ${ONE}`]: { status: 422, body: { error: 'Look again.', fields: { facets: 'Choose from the shop’s filters.' } } } });
  show('/o/acme/products/p1/edit');
  const input = await screen.findByRole('combobox', { name: /Material/ });
  fireEvent.mouseDown(input);
  fireEvent.click(await screen.findByRole('option', { name: 'Linen' }));
  click('Save the product');
  expect(await screen.findByText(/Choose from the shop’s filters\./)).toBeInTheDocument();
  expect(api.to(`PUT ${ONE}`)[0]!.body).toMatchObject({ facets: [{ filter: 'f-m', values: ['Linen'] }] });
});

test('leaves the form without saving, or only the AI writer', async () => {
  mockApi({ [`GET ${ONE}`]: product() });
  show('/o/acme/products/p1/edit');
  fireEvent.click(await screen.findByRole('button', { name: 'Write with AI' }));
  click('Cancel', await dialog());
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  click('Cancel');
  expect(address()).toBe('/o/acme/products/p1');
});

describe('variants follow the options', () => {
  const size = { name: 'Size', values: ['S', 'M'] };
  const small = { ...NEW_VARIANT, id: 'v1', options: ['S'], price: '100' };

  test('those that exist keep what they have', () => {
    const next = withOptions([size, { name: 'Colour', values: [] }], [small]);
    expect(next.map((v) => [v.id, v.options])).toEqual([['v1', ['S']], [null, ['M']]]);
    expect(next[0]).toBe(small);
  });
  test('a second option makes every combination', () => {
    const next = withOptions([size, { name: 'Colour', values: ['Red'] }], [small, { ...small, id: 'v2', options: ['M'] }]);
    expect(next.map((v) => v.options)).toEqual([['S', 'Red'], ['M', 'Red']]);
    expect(next.every((v) => v.id === null)).toBe(true);
  });
  test('without any option or variant one is left', () => expect(withOptions([], [])).toEqual([NEW_VARIANT]));
});

test('the AI replaces only what it wrote', () => {
  const pairs = [{ name: 'Fit', value: 'Loose' }];
  const written = { shortDescription: '', description: 'New', seoTitle: 'T', seoDescription: 'D', highlights: [], specifications: pairs, questions: [], howToUse: 'Use', care: '' };
  expect(Object.fromEntries(writtenTexts(written))).toEqual({ description: 'New', seoTitle: 'T', seoDescription: 'D', specifications: pairs, howToUse: 'Use' });
  expect(writtenTexts({ ...written, highlights: ['Soft', 'Light'] })).toContainEqual(['highlights', 'Soft\nLight']);
});
