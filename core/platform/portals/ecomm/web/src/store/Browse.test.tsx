import { formatDate } from '@dashapp/platform-ui';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { choose, click, type } from '../test/fixtures.tsx';
import { percentOff } from './parts.tsx';
import { shopOf } from './StoreApp.tsx';
import { card, category, GET, group, here, item, keep, kept, listing, POST, variant, visit } from './testkit.tsx';

beforeEach(() => window.localStorage.clear());

const link = (name: string | RegExp, inside: HTMLElement = document.body) => within(inside).getByRole('link', { name });

test('only an address under /p/ is a shop', () => {
  expect(shopOf('/p/acme')).toBe('acme');
  expect(shopOf('/p/acme/item/mug')).toBe('acme');
  for (const other of ['/', '/o/acme', '/p', '/p/', '/p/A b']) expect(shopOf(other)).toBeNull();
});

test('a shop that is closed, and one that does not load', async () => {
  const { unmount } = visit('', { [GET('')]: { status: 404, body: { error: 'This shop is not open.' } } });
  expect(screen.getByLabelText('Loading')).toBeInTheDocument();
  expect(await screen.findByText('This shop is not open.')).toBeInTheDocument();
  unmount();
  const { api } = visit('', { [GET('')]: { status: 500, body: { error: 'Broken.' } } });
  expect(await screen.findByText('Broken.')).toBeInTheDocument();
  api.set(GET(''), { status: 404, body: {} });
  click('Try again');
  expect(await screen.findByText('This shop is not open.')).toBeInTheDocument();
});

describe('the first page', () => {
  const shop = {
    logo: '/logo.png', announcement: 'Free delivery today', open: false, email: 'hi@acme.com', phone: '+91 (98) 765', address: '1 Park Street', legalName: 'Acme Ltd', taxNumber: 'T1', whatsapp: '+91 98765',
    socialLinks: ['https://www.social.example/acme'], pages: [{ slug: 'about', title: 'About us', footer: true }, { slug: 'old', title: 'Not in the footer', footer: false }],
    categories: [category('men', { menu: true, image: 'c1' }), category('tees', { parent: 'men' }), category('lost', { parent: 'gone' })], brands: [group('indigo')], collections: [group('picks')],
  };
  const rows = [{ title: 'Picks', text: 'Chosen by us', more: { collection: 'picks' }, products: [
    card({ badge: 'New', brand: 'Indigo', rating: 4.5, reviewCount: 3, compareAtPrice: 20 }), card({ id: 'p2', slug: 'tee', name: 'Tee', variant: null, from: true }), card({ id: 'p3', slug: 'cup', name: 'Cup', soldOut: true, image: null }),
  ] }, { title: 'New', text: null, more: { sort: 'new' }, products: [card({ id: 'p9', slug: 'jar', name: 'Jar', variant: 'v9' })] }];

  test('links of the shop itself stand in the menu and at the foot', async () => {
    const links = { header: [{ label: 'Sale', link: '/deals' }, { label: 'Blog', link: 'https://blog.example' }], footer: [{ title: 'Read more', links: [{ label: 'Sizes', link: '/pages/sizes' }, { label: 'Press', link: 'https://press.example' }] }] };
    visit('', { [GET('/home')]: { rows: [], sections: [] } }, { links });
    const menu = await screen.findByRole('navigation', { name: 'Main categories', hidden: true });
    expect(within(menu).getByRole('link', { name: 'Sale', hidden: true })).toHaveAttribute('href', '/p/acme/deals');
    expect(within(menu).getByRole('link', { name: 'Blog', hidden: true })).toHaveAttribute('target', '_blank');
    const foot = screen.getByRole('contentinfo');
    expect(within(foot).getByRole('heading', { name: 'Read more' })).toBeInTheDocument();
    expect(link('Sizes', foot)).toHaveAttribute('href', '/p/acme/pages/sizes');
    expect(link('Press', foot)).toHaveAttribute('href', 'https://press.example');
    click('Browse');
    const all = await screen.findByRole('navigation', { name: 'Everything in the shop' });
    fireEvent.click(within(all).getByRole('link', { name: 'Sale' }));
    await waitFor(() => expect(screen.queryByRole('navigation', { name: 'Everything in the shop' })).not.toBeInTheDocument());
  });

  test('shows what the shop has and how to reach it', async () => {
    visit('', { [GET('/home')]: { rows, sections: [] } }, shop);
    expect(await screen.findByRole('heading', { name: 'Acme Store', level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Acme Store'));
    expect(screen.getByText('Free delivery today')).toBeInTheDocument();
    expect(screen.getByText(/takes no orders at the moment/)).toBeInTheDocument();
    const foot = screen.getByRole('contentinfo');
    expect(link('hi@acme.com', foot)).toHaveAttribute('href', 'mailto:hi@acme.com');
    expect(link('+91 (98) 765', foot)).toHaveAttribute('href', 'tel:+9198765');
    expect(link('WhatsApp', foot)).toHaveAttribute('href', 'https://wa.me/9198765');
    expect(link('social.example', foot)).toHaveAttribute('href', 'https://www.social.example/acme');
    expect(link('About us', foot)).toHaveAttribute('href', '/p/acme/pages/about');
    expect(within(foot).queryByText('Not in the footer')).not.toBeInTheDocument();
    for (const text of ['1 Park Street', 'Acme Ltd', 'Tax number T1']) expect(within(foot).getByText(text)).toBeInTheDocument();
    const picks = await screen.findByRole('list', { name: 'Picks' });
    expect(within(picks).getByText('50% off', { exact: false })).toBeInTheDocument();
    expect(within(picks).getByText('From €10.00')).toBeInTheDocument();
    expect(within(picks).getByText('Sold out')).toBeInTheDocument();
    expect(link('Choose options: Tee', picks)).toHaveAttribute('href', '/p/acme/item/tee');
    expect(link('See all of Picks')).toHaveAttribute('href', '/p/acme/shop?collection=picks');
    expect(within(screen.getByRole('list', { name: 'Categories' })).getAllByRole('link')).toHaveLength(1);
  });

  test('a product goes into the cart or is kept for later', async () => {
    visit('', { [GET('/home')]: { rows, sections: [] } }, shop);
    fireEvent.click(await screen.findByRole('button', { name: 'Add to cart: Mug' }));
    click('Add to cart: Jar');
    click('Add to cart: Mug');
    expect(link('Cart (3)')).toBeInTheDocument();
    expect(kept('cart')).toEqual([{ variant: 'v1', quantity: 2 }, { variant: 'v9', quantity: 1 }]);
    click('Save Mug');
    expect(screen.getByRole('button', { name: 'Save Mug' })).toHaveAttribute('aria-pressed', 'true');
    click('Save Jar');
    click('Save Jar');
    expect(kept('saved')).toEqual(['mug']);
    fireEvent.click(await screen.findByRole('button', { name: 'Open the cart' }));
    expect(await screen.findByRole('heading', { name: 'Your cart' })).toBeInTheDocument();
    expect(here()).toBe('');
  });

  test('everything can be browsed', async () => {
    visit('', { [GET('/home')]: { sections: [], rows: [] }, [GET('/products')]: listing() }, shop);
    expect(await screen.findByText('New products are on their way.')).toBeInTheDocument();
    click('Browse');
    const all = await screen.findByRole('navigation', { name: 'Everything in the shop' });
    expect(within(all).getAllByRole('link').map((a) => a.textContent)).toEqual(['All products', 'MEN', 'TEES', 'LOST', 'PICKS', 'INDIGO']);
    click('Close', all);
    await waitFor(() => expect(screen.queryByRole('navigation', { name: 'Everything in the shop' })).not.toBeInTheDocument());
    click('Browse');
    fireEvent.click(link('TEES', await screen.findByRole('navigation', { name: 'Everything in the shop' })));
    expect(here()).toBe('/shop?category=tees');
  });

  test('a small shop has no menu, and its page may fail', async () => {
    const { api } = visit('', { [GET('/home')]: { status: 500, body: { error: 'Broken.' } } });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    expect(screen.queryByRole('navigation')).not.toBeInTheDocument();
    click('Browse');
    const all = await screen.findByRole('navigation', { name: 'Everything in the shop' });
    expect(within(all).getAllByRole('link')).toHaveLength(1);
    fireEvent.keyDown(all, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('navigation')).not.toBeInTheDocument());
    api.set(GET('/home'), { sections: [], rows: [] });
    click('Try again');
    expect(await screen.findByText('New products are on their way.')).toBeInTheDocument();
  });
});

describe('searching', () => {
  const box = () => screen.getByRole('combobox', { name: 'Search the shop' });
  test('suggests while one types, and Enter looks for the words', async () => {
    const { api } = visit('', {
      [GET('/home')]: { sections: [], rows: [] }, [GET('/products')]: listing({ items: [], total: 0 }), [GET('/products/mug')]: item(),
      [GET('/suggest')]: { products: [card()], groups: [{ kind: 'brand', slug: 'mugs', name: 'Mugs Ltd' }] },
    });
    await screen.findByText('New products are on their way.');
    fireEvent.change(box(), { target: { value: 'mu' } });
    expect(await screen.findByRole('option', { name: /Mugs Ltd.*Brand/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('option', { name: /Mug.*€10.00/ }));
    expect(here()).toBe('/item/mug');
    expect(api.to(GET('/suggest'))[0]!.query.get('q')).toBe('mu');
    fireEvent.change(box(), { target: { value: ' red mug' } });
    fireEvent.keyDown(box(), { key: 'Enter' });
    expect(here()).toBe('/shop?q=red+mug');
    expect(await screen.findByRole('heading', { name: '"red mug"' })).toBeInTheDocument();
    expect(screen.getByText(/Try other words/)).toBeInTheDocument();
  });
});

describe('a list', () => {
  const shop = {
    categories: [category('men'), category('tees', { parent: 'men' }), category('women')], brands: [group('indigo'), group('plain')], productTypes: [{ value: 'kids', label: 'Kids' }],
  };
  const data = listing({
    total: 30, pages: 2, brands: [{ value: 'indigo', label: 'Indigo', count: 2 }, { value: 'plain', label: 'Plain', count: 1 }], types: [{ value: 'kids', label: 'Kids', count: 1 }],
    filters: [{ slug: 'cloth', name: 'Cloth', values: [{ value: 'Cotton', label: 'Cotton', count: 3 }, { value: 'Linen', label: 'Linen', count: 1 }] }],
  });
  const show = (path: string, change = {}) => visit(path, { [GET('/products')]: { ...data, ...change } }, shop);
  const side = () => screen.findByRole('complementary', { name: 'Filters' });
  const params = () => Object.fromEntries(new URLSearchParams(window.location.search));

  test('narrows by everything the shop offers', async () => {
    const { api } = show('/shop?page=2');
    expect(await screen.findByText('30 products')).toBeInTheDocument();
    const filters = await side();
    fireEvent.click(within(filters).getByLabelText('Indigo (2)'));
    fireEvent.click(within(filters).getByLabelText('Plain (1)'));
    expect(params()).toEqual({ brand: 'indigo,plain' });
    fireEvent.click(within(filters).getByLabelText('Indigo (2)'));
    expect(params()).toEqual({ brand: 'plain' });
    expect(screen.getByRole('heading', { name: 'PLAIN' })).toBeInTheDocument();
    fireEvent.click(within(filters).getByLabelText('In stock'));
    fireEvent.click(within(filters).getByLabelText('Reduced'));
    fireEvent.click(within(filters).getByLabelText('Reduced'));
    fireEvent.click(within(filters).getByLabelText('4 stars and more'));
    fireEvent.click(within(filters).getByLabelText('Kids (1)'));
    fireEvent.click(within(filters).getByLabelText('Cotton (3)'));
    fireEvent.click(within(filters).getByLabelText('Linen (1)'));
    expect(params()).toEqual({ brand: 'plain', stock: '1', rating: '4', type: 'kids', facets: '[["cloth","Cotton"],["cloth","Linen"]]' });
    const chosen = screen.getByRole('group', { name: 'Chosen filters' });
    click('Remove Cotton', chosen);
    click('Remove Linen', chosen);
    click('Remove Kids', chosen);
    click('Remove PLAIN', chosen);
    click('Remove In stock', chosen);
    expect(params()).toEqual({ rating: '4' });
    await choose('Sort by', 'Price, low to high');
    click('Clear all');
    expect(params()).toEqual({ sort: 'price' });
    await waitFor(() => expect(api.calls.at(-1)!.query.get('sort')).toBe('price'));
    click('Go to page 2');
    expect(params()).toEqual({ sort: 'price', page: '2' });
  });

  test('a price needs amounts', async () => {
    show('/shop?brand=gone&type=gone');
    const filters = await side();
    expect(screen.getAllByRole('button', { name: 'Remove gone' })).toHaveLength(2);
    type('From', 'x', filters);
    click('Apply the price', filters);
    expect(within(filters).getByText(/Enter amounts such as/)).toBeInTheDocument();
    type('From', '5', filters);
    type('To', '9.5', filters);
    click('Apply the price', filters);
    expect(params()).toMatchObject({ min: '5', max: '9.5' });
    click('Remove From €5.00');
    expect(params()).toMatchObject({ max: '9.5' });
  });

  test('a category names itself and leads further down', async () => {
    show('/shop?category=men&facets=broken', { about: { slug: 'men', name: 'Men', description: 'For him', seoTitle: 'Shirts for men', seoDescription: null }, items: [], total: 0, pages: 0, price: { min: null, max: null } });
    expect(await screen.findByRole('heading', { name: 'Men' })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Shirts for men | Acme Store'));
    expect(within(screen.getByRole('navigation', { name: 'Categories here' })).getAllByRole('link')).toHaveLength(1);
    expect(screen.getByText(/Try other words or another category/)).toBeInTheDocument();
  });

  test('filters open in a drawer on a phone, and one product is one', async () => {
    visit('/shop?stock=1', { [GET('/products')]: listing({ items: [], total: 1 }) }, { reviewsOn: false });
    expect(await screen.findByText('1 product')).toBeInTheDocument();
    expect(screen.getByText(/Remove a filter to see more/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('Filter'));
    expect(await screen.findByText('Show the products')).toBeInTheDocument();
    expect(screen.queryByLabelText('4 stars and more')).not.toBeInTheDocument();
    click('Show the products');
    await waitFor(() => expect(screen.queryByText('Show the products')).not.toBeInTheDocument());
    fireEvent.click(screen.getByText('Filter'));
    fireEvent.keyDown(await screen.findByText('Show the products'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByText('Show the products')).not.toBeInTheDocument());
  });

  test('a category that is gone says so', async () => {
    visit('/shop?category=none', { [GET('/products')]: { status: 404, body: { error: 'There is no such category.' } } });
    expect(await screen.findByText('There is no such category.')).toBeInTheDocument();
    expect(link('See all products')).toHaveAttribute('href', '/p/acme/shop');
  });
});

describe('a product', () => {
  const sizes = [
    variant({ id: 'sr', sku: 'S-R', options: ['S', 'Red'], label: 'S / Red', soldOut: true, image: 'f2' }),
    variant({ id: 'mr', sku: 'M-R', options: ['M', 'Red'], label: 'M / Red', price: 12, compareAtPrice: 24, left: 2 }),
    variant({ id: 'mb', sku: 'M-B', options: ['M', 'Blue'], label: 'M / Blue' }),
    variant({ id: 'sg', sku: 'S-G', options: ['S', 'Green'], label: 'S / Green' }),
  ];
  const tee = item({
    slug: 'tee', name: 'Tee', badge: 'New', shortDescription: 'Soft', description: '# Made well\nBy hand\n\n- One\n- Two\n\nPlain words\n\n## Only a heading', images: ['f1', 'f2'], rating: 4.5, reviewCount: 12,
    options: [{ name: 'Size', values: ['S', 'M', 'XL'] }, { name: 'Colour', values: ['Red', 'Blue', 'Green'] }], variants: sizes, brand: { slug: 'indigo', name: 'Indigo' },
    content: { highlights: ['Light'], specifications: [{ name: 'Weight', value: '100 g' }], questions: [{ name: 'Does it shrink?', value: 'No' }], howToUse: 'Wear it', care: 'Wash cold' },
    facts: [{ name: 'Cloth', value: 'Cotton' }], path: [{ slug: 'men', name: 'Men' }], related: [card()],
  });
  const reviews = {
    items: [{ id: 'r1', name: 'Asha R.', rating: 5, comment: 'Lovely', verified: true, reply: 'Thanks', at: '2026-12-01T10:00:00Z' }, { id: 'r2', name: 'Ravi', rating: 1, comment: null, verified: false, reply: null, at: '2026-12-01T10:00:00Z' }],
    stars: { 5: 11, 1: 1 }, total: 12, pages: 2,
  };

  test('shows everything and sells the chosen variant', async () => {
    const { api } = visit('/item/tee', { [GET('/products/tee')]: tee, [GET('/products/tee/reviews')]: reviews, [POST('/cart')]: { status: 500, body: {} } });
    expect(await screen.findByRole('heading', { name: 'Tee', level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Tee | Acme Store'));
    expect(screen.getByText('Only 2 left.')).toBeInTheDocument();
    expect(screen.getByText('Code M-R')).toBeInTheDocument();
    for (const text of ['Light', 'Made well', 'By hand', 'Two', 'Plain words', 'Only a heading', '100 g', 'Cotton', 'Does it shrink?', 'Wear it', 'Wash cold', 'Tax included.', /within 14 days/]) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'XL' })).not.toBeInTheDocument();
    click('Photo 2 of 2');
    expect(screen.getByRole('button', { name: 'Photo 2 of 2' })).toHaveAttribute('aria-pressed', 'true');
    click('Blue');
    expect(screen.getByText('Code M-B')).toBeInTheDocument();
    // Of two that are as near, the one that can be bought.
    click('S');
    expect(screen.getByText('Code S-G')).toBeInTheDocument();
    click('Blue');
    click('More: Quantity');
    click('Add to cart');
    expect(kept('cart')).toEqual([{ variant: 'mb', quantity: 2 }]);
    expect(await screen.findByText('Tee (M / Blue) is in the cart.')).toBeInTheDocument();
    expect(await screen.findByText('Lovely')).toBeInTheDocument();
    expect(screen.getByText('The shop: Thanks')).toBeInTheDocument();
    expect(screen.getByText(/Bought here/)).toBeInTheDocument();
    click('Go to page 2');
    await waitFor(() => expect(api.to(GET('/products/tee/reviews')).at(-1)!.query.get('page')).toBe('2'));
    click('Buy now');
    expect(here()).toBe('/cart');
    expect(kept('cart')).toEqual([{ variant: 'mb', quantity: 4 }]);
  });

  test('what was looked at before stands under a product, the last one first', async () => {
    keep('seen', ['cup', 'gone', 'mug', 'jug']);
    const reviews = { items: [], stars: {}, total: 0, pages: 0 };
    const { api } = visit('/item/mug', { [GET('/products/mug')]: item(), [GET('/products/mug/reviews')]: reviews, [GET('/products')]: listing({ items: [card({ id: 'p3', slug: 'jug', name: 'Jug' }), card({ id: 'p2', slug: 'cup', name: 'Cup' })] }) });
    const row = await screen.findByRole('list', { name: 'You looked at' });
    expect(within(row).getAllByRole('heading').map((h) => h.textContent)).toEqual(['Cup', 'Jug']);
    expect(api.to(GET('/products'))[0]!.query.get('slugs')).toBe('cup,gone,jug');
    expect(kept('seen')).toEqual(['mug', 'cup', 'gone', 'jug']);
  });

  test('plays the video of a product after its photos', async () => {
    const show = (change: object) => visit('/item/mug', { [GET('/products/mug')]: item(change), [GET('/products/mug/reviews')]: { items: [], stars: {}, total: 0, pages: 0 }, [POST('/cart')]: { status: 500, body: {} } });
    const src = 'https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ';
    const { unmount } = show({ images: ['a'], video: { kind: 'frame', src } });
    fireEvent.click(await screen.findByRole('button', { name: 'Video' }));
    expect(screen.getByTitle('Video of Mug')).toHaveAttribute('src', src);
    unmount();
    show({ images: [], variants: [variant({ image: null })], video: { kind: 'file', src: 'https://cdn.example/a.mp4' } });
    expect(await screen.findByLabelText('Video of Mug')).toHaveAttribute('src', 'https://cdn.example/a.mp4');
  });

  test('goods sold from some pieces on, with the day they keep until', async () => {
    const tin = item({ variants: [variant({ least: 6, most: 24, expiresOn: '2030-03-01' })] });
    visit('/item/mug', { [GET('/products/mug')]: tin, [GET('/products/mug/reviews')]: { items: [], stars: {}, total: 0, pages: 0 }, [POST('/cart')]: { status: 500, body: {} } });
    expect(await screen.findByText('Sold from 6 pieces.')).toBeInTheDocument();
    expect(screen.getByText(`Best before ${formatDate('2030-03-01')}.`)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Fewer: Quantity' })).toBeDisabled();
    click('Add to cart');
    expect(kept('cart')).toEqual([{ variant: 'v1', quantity: 6 }]);
  });

  test('something sold out can be waited for', async () => {
    keep('contact', { name: 'Asha', email: 'asha@example.com', phone: '1', delivery: { postalCode: '411001', country: 'India' } });
    const { api } = visit('/item/tee', { [GET('/products/tee')]: tee, [GET('/products/tee/reviews')]: { ...reviews, items: [], total: 0, stars: {}, pages: 0 }, [POST('/alerts')]: { status: 422, body: { error: 'Look again.', fields: { email: 'Enter a full email address.' } } } });
    fireEvent.click(await screen.findByRole('button', { name: 'S' }));
    expect(await screen.findByText(/Nobody has reviewed this yet/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add to cart' })).not.toBeInTheDocument();
    const form = screen.getByRole('form', { name: 'Tell me when it is back' });
    click('Tell me', form);
    expect(await within(form).findByText('Enter a full email address.')).toBeInTheDocument();
    api.set(POST('/alerts'), { ok: true });
    type('Email', 'ravi@example.com', form);
    click('Tell me', form);
    expect(await screen.findByText(/one email to ravi@example.com/)).toBeInTheDocument();
    expect(api.to(POST('/alerts')).at(-1)!.body).toEqual({ variant: 'sr', email: 'ravi@example.com' });
  });

  test('a shopper the shop does not know yet types an email', async () => {
    visit('/item/tee', { [GET('/products/tee')]: tee, [GET('/products/tee/reviews')]: { ...reviews, items: [], total: 0, stars: {}, pages: 0 } });
    fireEvent.click(await screen.findByRole('button', { name: 'S' }));
    expect(within(await screen.findByRole('form', { name: 'Tell me when it is back' })).getByLabelText('Email')).toHaveValue('');
  });

  test('delivery is checked before buying', async () => {
    const free = { id: 'r1', name: 'Post', amount: 0, deliveryTime: null };
    const { api } = visit('/item/mug', {
      [GET('/products/mug')]: item({ returnable: false }), [POST('/delivery')]: { delivers: true, rates: [free, { id: 'r2', name: 'Courier', amount: 4, deliveryTime: '2 days' }], cod: true },
    }, { reviewsOn: false, pricesIncludeTax: false });
    const form = await screen.findByRole('form', { name: 'Delivery to you' });
    type('Postal code', '411001', form);
    type('Country', 'India', form);
    click('Check', form);
    expect(await screen.findByText('Post: free')).toBeInTheDocument();
    expect(screen.getByText('Courier: €4.00, 2 days')).toBeInTheDocument();
    expect(screen.getByText('You can pay when it arrives.')).toBeInTheDocument();
    expect(api.to(POST('/delivery'))[0]!.body).toEqual({ postalCode: '411001', country: 'India', variant: 'v1' });
    api.set(POST('/delivery'), { delivers: false, rates: [], cod: false });
    click('Check', form);
    expect(await screen.findByText('The shop does not deliver there.')).toBeInTheDocument();
    api.set(POST('/delivery'), { delivers: true, rates: [], cod: false });
    click('Check', form);
    expect(await screen.findByText('The shop delivers there.')).toBeInTheDocument();
    expect(screen.getByText('This product cannot be sent back.')).toBeInTheDocument();
    expect(screen.getByText('Tax is added in the cart.')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Reviews' })).not.toBeInTheDocument();
  });

  test('a shop without returns and emails says less', async () => {
    const none = item({ variants: [variant({ soldOut: true })] });
    const { unmount } = visit('/item/mug', { [GET('/products/mug')]: none, [GET('/products/mug/reviews')]: { status: 500, body: { error: 'Broken.' } } }, { returnsOn: false, alertsOn: false });
    expect(await screen.findByText('Sold out')).toBeInTheDocument();
    expect(screen.queryByText(/send it back/)).not.toBeInTheDocument();
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    unmount();
    visit('/item/mug', { [GET('/products/mug')]: item({ returnDays: 0, seoTitle: 'The mug' }) });
    expect(await screen.findByText('You can send it back.')).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('The mug | Acme Store'));
  });
});

test('saved products, with those that are gone', async () => {
  const { unmount } = visit('/saved');
  expect(await screen.findByText(/Nothing is saved yet/)).toBeInTheDocument();
  unmount();
  keep('saved', ['mug', 'old']);
  const { api } = visit('/saved', { [GET('/products')]: listing() });
  expect(await screen.findByText('Some saved products are no longer in the shop.')).toBeInTheDocument();
  expect(api.to(GET('/products'))[0]!.query.get('slugs')).toBe('mug,old');
  click('Save Mug');
  expect(screen.queryByRole('link', { name: 'Mug' })).not.toBeInTheDocument();
});

test('the pages of the shop, and an address without one', async () => {
  document.head.insertAdjacentHTML('beforeend', '<meta name="description" content="">');
  const { unmount } = visit('/pages/about', { [GET('/pages/about')]: { title: 'About us', content: null, updatedAt: '2026-12-01T10:00:00Z' } });
  expect(await screen.findByRole('heading', { name: 'About us' })).toBeInTheDocument();
  await waitFor(() => expect(document.querySelector('meta[name="description"]')).toHaveAttribute('content', 'Made by hand'));
  unmount();
  visit('/nowhere');
  expect(await screen.findByText('There is nothing at this address.')).toBeInTheDocument();
});

test('how much cheaper something is', () => {
  expect([percentOff(10, null), percentOff(10, 10), percentOff(15, 20)]).toEqual([0, 0, 25]);
});
