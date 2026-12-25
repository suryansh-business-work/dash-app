import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click } from '../test/fixtures.tsx';
import { account, card, GET, here, item, keep, kept, listing, POST, quote, visit } from './testkit.tsx';

beforeEach(() => {
  window.localStorage.clear();
  document.head.querySelectorAll('meta, link, script').forEach((el) => el.remove());
});

const meta = (name: string) => document.head.querySelector(`meta[name="${name}"], meta[property="${name}"]`)?.getAttribute('content');
const canonical = () => document.head.querySelector('link[rel="canonical"]')?.getAttribute('href');
const facts = () => Array.from(document.head.querySelectorAll('script[type="application/ld+json"]'), (el) => JSON.parse(el.textContent) as unknown);
const none = { items: [], total: 0, pages: 0, stars: {} };

describe('what a page says of itself', () => {
  test('a product has its photo, its one address and its facts, as long as it is open', async () => {
    // The server put the facts in already; they must not stand there twice.
    document.head.insertAdjacentHTML('beforeend', '<meta name="robots" content="noindex"><script type="application/ld+json">{"@type":"Product","name":"Served"}</script>');
    const mug = item({ images: ['f1'], shortDescription: 'Holds tea', structured: [{ '@type': 'Product', name: 'Mug </script>' }] });
    visit('/item/mug?ref=ASHA', { [GET('/products/mug')]: mug, [GET('/products/mug/reviews')]: none, [GET('/products')]: listing() });
    await screen.findByRole('heading', { name: 'Mug', level: 1 });
    const at = `${window.location.origin}/p/acme/item/mug`;
    await waitFor(() => expect([meta('description'), meta('og:title'), meta('og:url'), canonical()]).toEqual(['Holds tea', 'Mug | Acme Store', at, at]));
    await waitFor(() => expect(meta('og:image')).toBe(`${window.location.origin}/api/public/shop/acme/images/f1`));
    await waitFor(() => expect(meta('robots')).toBeUndefined());
    await waitFor(() => expect(facts()).toEqual([{ '@type': 'Product', name: 'Mug </script>' }]));
    fireEvent.click(screen.getByRole('link', { name: 'All products' }));
    await screen.findByText('1 product');
    await waitFor(() => expect([facts(), meta('og:image'), canonical()]).toEqual([[], undefined, `${window.location.origin}/p/acme/shop`]));
  });

  test('the shop says of itself what its owner chose', async () => {
    visit('', { [GET('/home')]: { sections: [], rows: [] } }, { logo: '/logo.png', seoTitle: 'Mugs by hand', seoDescription: 'From Pune', sharePicture: 'f7' });
    await screen.findByText('New products are on their way.');
    await waitFor(() => expect([document.title, meta('description'), meta('og:image')]).toEqual(['Mugs by hand', 'From Pune', `${window.location.origin}/api/public/shop/acme/images/f7`]));
  });

  test('a list keeps its one address, and a search or a cart is nothing to find', async () => {
    const { unmount } = visit('/shop?sort=price&category=men', { [GET('/products')]: listing() }, { logo: '/logo.png' });
    await screen.findByText('1 product');
    await waitFor(() => expect(canonical()).toBe(`${window.location.origin}/p/acme/shop?category=men`));
    await waitFor(() => expect(meta('og:image')).toBe(`${window.location.origin}/logo.png`));
    unmount();
    const second = visit('/shop?q=mug', { [GET('/products')]: listing() });
    await screen.findByText('1 product');
    await waitFor(() => expect([meta('robots'), canonical()]).toEqual(['noindex', undefined]));
    second.unmount();
    visit('', { [GET('/home')]: { sections: [], rows: [] } }, { testOn: true });
    await screen.findByText('New products are on their way.');
    await waitFor(() => expect([meta('robots'), canonical()]).toEqual(['noindex', undefined]));
  });
});

describe('deals', () => {
  const DEALS = GET('/deals');
  test('have a tab for each step, and are found from everywhere', async () => {
    const row = { title: 'Reduced', text: null, more: { sale: '1' }, products: [card()] };
    const { api } = visit('', { [GET('/home')]: { sections: [], rows: [row] }, [DEALS]: { sections: [], tabs: [{ off: 0, count: 30 }, { off: 20, count: 1 }] }, [GET('/products')]: listing({ total: 30, pages: 2 }) }, { dealsOn: true });
    expect(within(await screen.findByRole('contentinfo')).getByRole('link', { name: 'Deals' })).toHaveAttribute('href', '/p/acme/deals');
    click('Browse');
    expect(within(await screen.findByRole('navigation', { name: 'Everything in the shop' })).getByRole('link', { name: 'Deals' })).toBeInTheDocument();
    click('Close');
    await waitFor(() => expect(screen.queryByRole('navigation')).not.toBeInTheDocument());
    fireEvent.click(await screen.findByRole('link', { name: 'See all of Reduced' }));
    expect(await screen.findByRole('tab', { name: 'All deals (30)' })).toHaveAttribute('aria-selected', 'true');
    const asked = () => Object.fromEntries(api.to(GET('/products')).at(-1)!.query);
    expect(await screen.findByText('30 products')).toBeInTheDocument();
    expect(asked()).toEqual({ sale: '1', page: '1' });
    click('Go to page 2');
    await waitFor(() => expect(asked()).toEqual({ sale: '1', page: '2' }));
    expect(here()).toBe('/deals?page=2');
    api.set(GET('/products'), listing());
    fireEvent.click(screen.getByRole('tab', { name: '20% off or more (1)' }));
    expect(await screen.findByText('1 product')).toBeInTheDocument();
    expect(asked()).toEqual({ sale: '20', page: '1' });
    expect(here()).toBe('/deals?off=20');
  });

  test('say so when there are none', async () => {
    visit('/deals?off=50&page=x', { [DEALS]: { sections: [], tabs: [] } });
    expect(await screen.findByText('Nothing is reduced at the moment.')).toBeInTheDocument();
  });
});

describe('the cart at the side', () => {
  const CART = POST('/cart');
  const open = async () => {
    fireEvent.click(await screen.findByRole('link', { name: /^Cart \(/ }));
    return screen.findByRole('heading', { name: 'Your cart' });
  };
  const closed = () => waitFor(() => expect(screen.queryByRole('heading', { name: 'Your cart' })).not.toBeInTheDocument());

  test('shows what is in it and what is missing for free delivery', async () => {
    keep('cart', [{ variant: 'v1', quantity: 2 }]);
    const free = { from: 50, left: 30, everywhere: true };
    const { api } = visit('', { [GET('/home')]: { sections: [], rows: [] }, [CART]: { status: 500, body: { error: 'Broken.' } } });
    await open();
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(CART, quote({ freeDelivery: free }));
    click('Try again');
    expect(await screen.findByText('€30.00 more and delivery is free.')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: /more and delivery/ })).toHaveAttribute('aria-valuenow', '40');
    api.set(CART, quote({ subtotal: 50, freeDelivery: { ...free, left: 0, everywhere: false } }));
    click('More: Quantity of Mug');
    expect(await screen.findByText('Delivery to some places is free.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Go to the checkout' })).toHaveAttribute('href', '/p/acme/checkout');
    api.set(CART, quote({ problem: 'The shop takes orders from €60.00.' }));
    click('More: Quantity of Mug');
    expect(await screen.findByText('The shop takes orders from €60.00.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Go to the checkout' })).toBeDisabled();
    fireEvent.click(screen.getByRole('link', { name: 'Open the cart' }));
    await closed();
    expect(here()).toBe('/cart');
    // Here it is shown already.
    fireEvent.click(screen.getByRole('link', { name: 'Cart (4)' }));
    expect(screen.queryByRole('heading', { name: 'Your cart' })).not.toBeInTheDocument();
  });

  test('is empty, and closes', async () => {
    visit('', { [GET('/home')]: { sections: [], rows: [] } });
    await open();
    expect(screen.getByText('Your cart is empty.')).toBeInTheDocument();
    click('Keep looking');
    await closed();
    const other = fireEvent.click(screen.getByRole('link', { name: 'Cart (0)' }), { ctrlKey: true });
    expect(other).toBe(true);
    expect(screen.queryByRole('heading', { name: 'Your cart' })).not.toBeInTheDocument();
  });
});

describe('the cart and saved products of an account', () => {
  const BAG = POST('/account/bag');
  const MINE = GET('/account/bag');
  const line = (variant: string, quantity = 1) => ({ variant, quantity });
  const signed = (routes: Record<string, unknown> = {}, email = 'asha@example.com') => visit('/saved', {
    [GET('/account')]: { account: account({ email }) }, [GET('/products')]: listing(), [GET('/home')]: { sections: [], rows: [] }, ...routes,
  }, { accountsOn: true });
  const syncedOf = (saved: string[], cart: unknown[], of = 'asha@example.com') => keep('synced', { of, bag: JSON.stringify({ saved, cart }) });

  test('what a guest gathered joins it, and changes follow', async () => {
    keep('saved', ['mug']);
    keep('cart', [line('v1')]);
    const both = { saved: ['mug', 'cup'], cart: [line('v1', 2), line('v2')] };
    const { api, unmount } = signed({ [BAG]: both });
    await waitFor(() => expect(kept('cart')).toEqual(both.cart));
    expect(api.to(BAG).map((c) => c.body)).toEqual([{ saved: ['mug'], cart: [line('v1')], join: true }]);
    expect(kept('saved')).toEqual(both.saved);
    expect(screen.getByText('Kept in your account, on every device.')).toBeInTheDocument();
    // It fails, and the next change brings both.
    api.set(BAG, { status: 500, body: {} });
    fireEvent.click(await screen.findByRole('button', { name: 'Save Mug' }));
    await waitFor(() => expect(api.to(BAG)).toHaveLength(2), { timeout: 4000 });
    api.set(BAG, { saved: [], cart: [] });
    act(() => { keep('cart', []); window.dispatchEvent(new Event('storage')); });
    await waitFor(() => expect(api.to(BAG)).toHaveLength(3), { timeout: 4000 });
    expect(api.to(BAG)[2]!.body).toEqual({ saved: ['cup'], cart: [], join: false });
    await waitFor(() => expect(kept('synced')).toEqual({ of: 'asha@example.com', bag: '{"saved":["cup"],"cart":[]}' }));
    expect(api.to(MINE)).toHaveLength(0);
    unmount();
    // A later visit finds what another device did.
    const later = signed({ [MINE]: { saved: [], cart: [line('v9')] } });
    expect(await screen.findByRole('link', { name: 'Cart (1)' })).toBeInTheDocument();
    expect(await screen.findByText(/to keep it here\./)).toBeInTheDocument();
    expect(later.api.to(BAG)).toHaveLength(0);
  });

  test('what somebody else left in this browser stays out of it', async () => {
    keep('cart', [line('v1')]);
    syncedOf([], [line('v1')], 'ravi@example.com');
    const { api, unmount } = signed({ [MINE]: { saved: [], cart: [line('v2', 3)] } });
    expect(await screen.findByRole('link', { name: 'Cart (3)' })).toBeInTheDocument();
    expect(api.to(BAG)).toHaveLength(0);
    unmount();
    keep('cart', []);
    visit('/cart', { [GET('/account')]: { account: account() }, [BAG]: {} }, { accountsOn: true });
    expect(await screen.findByText('What you put in it is there on your other devices too.')).toBeInTheDocument();
  });

  test('a change while the account answers wins', async () => {
    syncedOf([], []);
    let answer: (bag: unknown) => void = () => undefined;
    const { api } = signed({ [MINE]: () => new Promise((resolve) => { answer = resolve; }), [BAG]: { saved: [], cart: [] } });
    await waitFor(() => expect(api.to(MINE)).toHaveLength(1));
    act(() => { keep('cart', [line('v5')]); window.dispatchEvent(new Event('storage')); });
    await act(async () => answer({ saved: ['old'], cart: [] }));
    await waitFor(() => expect(api.to(BAG)).toHaveLength(1), { timeout: 4000 });
    expect(api.to(BAG)[0]!.body).toEqual({ saved: [], cart: [line('v5')], join: false });
    expect(kept('cart')).toEqual([line('v5')]);
  });

  test('signing out leaves nothing of it here', async () => {
    keep('cart', [line('v1')]);
    syncedOf([], [line('v1')]);
    const { api } = visit('/account/details', { [GET('/account')]: { account: account() }, [MINE]: { saved: ['mug'], cart: [line('v1')] }, [POST('/account/sign-out')]: { ok: true } }, { accountsOn: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Sign out' }));
    expect(await screen.findByRole('form', { name: 'Sign in' })).toBeInTheDocument();
    await waitFor(() => expect(kept('cart')).toEqual([]));
    expect([kept('saved'), kept('synced')]).toEqual([[], null]);
    // The account's own stay as they are.
    expect(api.to(BAG)).toHaveLength(0);
    fireEvent.click(screen.getByRole('link', { name: /^Saved products/ }));
    expect(await screen.findByText(/on this device/)).toBeInTheDocument();
  });

  test('a guest is told how to have them everywhere', async () => {
    keep('saved', ['mug']);
    visit('/saved', { [GET('/account')]: { account: null }, [GET('/products')]: listing() }, { accountsOn: true });
    await screen.findByText(/to have them on your other devices/);
    expect(within(screen.getByRole('main')).getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/p/acme/account?next=/saved');
  });
});

test.each([
  [30, false, '€30.00 more and delivery to some places is free.'], [0, true, 'Delivery is free.'],
])('with %s missing for free delivery the cart says so', async (left, everywhere, said) => {
  keep('cart', [{ variant: 'v1', quantity: 2 }]);
  visit('/cart', { [POST('/cart')]: quote({ freeDelivery: { from: 50, left, everywhere } }) });
  expect(await screen.findByText(said)).toBeInTheDocument();
});
