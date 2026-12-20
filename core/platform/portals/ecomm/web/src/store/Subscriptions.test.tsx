import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { choose, click, dialog, type } from '../test/fixtures.tsx';
import { account, GET, here, home, item, keep, kept, order, POST, quote, variant, visit } from './testkit.tsx';
import type { Mine } from './Subscriptions.tsx';

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

const AT = '2026-12-01T10:00:00Z';
const LIST = GET('/account/subscriptions');
const SUBSCRIBE = POST('/account/subscriptions');
const CHANGE = POST('/account/subscriptions/change');
const CART = POST('/cart');
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

const mine = (change: Partial<Mine> = {}): Mine => ({
  id: 's1', product: 'p1', variant: 'v1', title: 'Coffee', quantity: 2, weeks: 4, percent: 10, how: 'delivery', status: 'active', name: 'Asha Rao', phone: '98765', delivery: home.address, nextAt: '2026-12-29T10:00:00Z', lastAt: AT,
  order: 'ORD-1', runs: 1, events: [{ at: AT, kind: 'placed', text: 'ORD-1 was placed', note: '', by: '' }], createdAt: AT, offered: [2, 4], least: 1, most: 5, gone: false, price: 9, image: null, slug: 'coffee', ...change,
});
const answer = (items: Mine[], delivery = true) => ({ items, on: true, delivery, online: false });

describe('subscribing on a product page', () => {
  const offer = item({ subscribe: { weeks: [2, 4], percent: 10 }, variants: [variant({ most: 5 })] });
  const shop = { accountsOn: true, subscriptionsOn: true };
  const REVIEWS = { [GET('/products/mug/reviews')]: { items: [], total: 0, pages: 1, counts: {} } };

  test('a guest signs in first', async () => {
    visit('/item/mug', { [GET('/products/mug')]: offer, [GET('/account')]: { account: null }, ...REVIEWS }, shop);
    expect(await screen.findByText('Subscribe and save 10%')).toBeInTheDocument();
    expect(screen.getByText(/for €9.00 each/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Sign in to subscribe' })).toHaveAttribute('href', '/p/acme/account?next=%2Fitem%2Fmug');
  });

  test('a customer says how often and where', async () => {
    const { api } = visit('/item/mug', { [GET('/products/mug')]: offer, [GET('/account')]: { account: account() }, ...REVIEWS, [SUBSCRIBE]: { status: 422, body: { error: 'Look again.', fields: { 'delivery.postalCode': 'We do not deliver there.' } } } }, shop);
    fireEvent.click(await screen.findByRole('button', { name: 'Subscribe' }));
    const box = await dialog();
    expect(within(box).getByText(/the first order is placed now/)).toBeInTheDocument();
    expect(within(box).getByLabelText(/^Contact name/)).toHaveValue('Asha Rao');
    await choose(/^How often/, 'Every 4 weeks', box);
    click('Subscribe', box);
    expect(await within(box).findByText('We do not deliver there.')).toBeInTheDocument();
    api.set(SUBSCRIBE, mine());
    click('Subscribe', box);
    expect(await screen.findByRole('link', { name: 'See your subscriptions' })).toHaveAttribute('href', '/p/acme/account/subscriptions');
    await gone();
    expect(api.to(SUBSCRIBE)[1]!.body).toMatchObject({ variant: 'v1', quantity: 1, weeks: 4, how: 'delivery', name: 'Asha Rao', phone: '98765', delivery: { city: 'Pune' } });
    expect(screen.queryByRole('button', { name: 'Subscribe' })).not.toBeInTheDocument();
  });

  test('who pays at the door proves the phone number first', async () => {
    const PHONE = POST('/phone');
    const routes = { [GET('/products/mug')]: offer, [GET('/account')]: { account: account() }, ...REVIEWS, [SUBSCRIBE]: mine(), [PHONE]: { status: 422, body: { error: 'Look again.', fields: { phone: 'Enter a whole phone number.' } } } };
    const { api } = visit('/item/mug', routes, { ...shop, codCode: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Subscribe' }));
    const box = await dialog();
    click('Send me the code', box);
    expect(await within(box).findAllByText('Enter a whole phone number.')).toHaveLength(2);
    api.set(PHONE, { id: 'c1', status: 'verified', page: null });
    click('Send me the code', box);
    expect(await within(box).findByText('Number confirmed')).toBeInTheDocument();
    expect(within(box).queryByText('Enter a whole phone number.')).not.toBeInTheDocument();
    click('Subscribe', box);
    await gone();
    expect((api.to(SUBSCRIBE)[0]!.body as { key: string }).key).toBe((api.to(PHONE)[0]!.body as { key: string }).key);
  });

  test('who pays each order online pays the first one now', async () => {
    const routes = { [GET('/products/mug')]: offer, [GET('/account')]: { account: account() }, ...REVIEWS, [SUBSCRIBE]: mine({ how: 'online' }), [POST('/orders/pay')]: { status: 409, body: { error: 'Not now.' } } };
    const { api } = visit('/item/mug', routes, { ...shop, codOn: false, onlineOn: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Subscribe' }));
    const box = await dialog();
    expect(within(box).getByText(/the first order is placed now/)).toBeInTheDocument();
    expect(within(box).getByRole('combobox', { name: /What happens then/ })).toHaveTextContent('each order is paid online');
    click('Subscribe', box);
    expect(await screen.findByRole('heading', { name: 'Pay order ORD-1' })).toBeInTheDocument();
    expect(api.to(SUBSCRIBE)[0]!.body).toMatchObject({ how: 'online' });
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
  });

  test('for the usual price, by email only, without an address yet', async () => {
    const plain = item({ subscribe: { weeks: [1], percent: 0 } });
    visit('/item/mug', { [GET('/products/mug')]: plain, [GET('/account')]: { account: account({ phone: null as unknown as string, addresses: [] }) }, ...REVIEWS }, { ...shop, codOn: false });
    fireEvent.click(await screen.findByRole('button', { name: 'Subscribe' }));
    const box = await dialog();
    click('Subscribe', box);
    expect((await within(box).findAllByText('Fill this in.')).length).toBe(4);
    expect(within(box).queryByText(/first order is placed now/)).not.toBeInTheDocument();
    expect(within(box).getByRole('combobox', { name: /What happens then/ })).toHaveTextContent('An email says when it is time to order');
    click('Cancel', box);
    await gone();
    expect(screen.queryByText(/% less/)).not.toBeInTheDocument();
  });
});

describe('the subscriptions of an account', () => {
  const open = (items: Mine[], more: Record<string, unknown> = {}, delivery = true) =>
    visit('/account/subscriptions', { [GET('/account')]: { account: account() }, [LIST]: answer(items, delivery), ...more }, { accountsOn: true, subscriptionsOn: true });

  test('none yet', async () => {
    open([]);
    expect(await screen.findByText(/You have no subscriptions/)).toBeInTheDocument();
  });

  test('are skipped, paused, changed and cancelled', async () => {
    const { api } = open([mine()], { [CHANGE]: {} });
    const name = '2 x Coffee';
    const sent = () => api.to(CHANGE).at(-1)!.body;
    expect(await screen.findByRole('link', { name })).toHaveAttribute('href', '/p/acme/item/coffee');
    expect(screen.getByText(/€9.00 each \(10% less\)/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'ORD-1' })).toHaveAttribute('href', '/p/acme/track?order=ORD-1');
    click(`History: ${name}`);
    expect(screen.getByText('ORD-1 was placed')).toBeInTheDocument();
    click(`Hide the history: ${name}`);
    expect(screen.queryByText('ORD-1 was placed')).not.toBeInTheDocument();
    click(`Skip the next one: ${name}`);
    expect(await screen.findByText('The next one was skipped.')).toBeInTheDocument();
    expect(sent()).toEqual({ id: 's1', change: { what: 'skip' } });

    click(`Change: ${name}`);
    const box = await dialog();
    type(/^How many/, '3', box);
    click('Save', box);
    expect(await screen.findByText('The subscription was changed.')).toBeInTheDocument();
    await gone();
    expect(sent()).toMatchObject({ id: 's1', change: { quantity: 3, weeks: 4, how: 'delivery' } });
    click(`Change: ${name}`);
    click('Cancel', await dialog());
    await gone();

    api.set(LIST, answer([mine({ status: 'paused', nextAt: null })]));
    click(`Pause: ${name}`);
    fireEvent.click(await screen.findByRole('button', { name: `Let it go on: ${name}` }));
    expect(await screen.findByText('The subscription goes on.')).toBeInTheDocument();
    expect(sent()).toEqual({ id: 's1', change: { what: 'resume' } });

    const before = api.to(CHANGE).length;
    click(`Cancel: ${name}`);
    click('Cancel', await dialog());
    await gone();
    expect(api.to(CHANGE)).toHaveLength(before);
    api.set(LIST, answer([mine({ status: 'cancelled', nextAt: null })]));
    click(`Cancel: ${name}`);
    click('Cancel the subscription', await dialog());
    expect(await screen.findByText('Cancelled')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: `Change: ${name}` })).not.toBeInTheDocument();
  });

  test('what left the shop cannot be ordered', async () => {
    open([mine({ gone: true, price: null, percent: 0, slug: null, order: null })]);
    expect(await screen.findByText('The shop does not sell this now.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Order now/ })).not.toBeInTheDocument();
  });

  test('is ordered right away at its price', async () => {
    keep('cart', [{ variant: 'other', quantity: 1 }]);
    const ORDER = POST('/orders');
    const line = { ...quote().lines[0]!, price: 9, total: 18, subscribed: 10 };
    const { api } = open([mine({ how: 'remind' })], { [CART]: quote({ lines: [line] }), [ORDER]: { ...order(), key: 'k' } });
    fireEvent.click(await screen.findByRole('button', { name: 'Order now: 2 x Coffee' }));
    await waitFor(() => expect(here()).toBe('/checkout'));
    expect(kept('subscription')).toBe('s1');
    expect(kept('cart')).toEqual([{ variant: 'v1', quantity: 2 }, { variant: 'other', quantity: 1 }]);
    await waitFor(() => expect(api.to(CART).at(-1)!.body).toMatchObject({ subscription: 's1' }));
    fireEvent.click(await screen.findByRole('button', { name: /^Place the order/ }));
    await waitFor(() => expect(api.to(ORDER)).toHaveLength(1));
    expect(api.to(ORDER)[0]!.body).toMatchObject({ subscription: 's1' });
    await waitFor(() => expect(kept('subscription')).toBe(''));
  });

  test('the cart says what it costs less', async () => {
    keep('cart', [{ variant: 'v1', quantity: 2 }]);
    visit('/cart', { [CART]: quote({ lines: [{ ...quote().lines[0]!, subscribed: 10 }] }) });
    expect(await screen.findByText(/10% less with your subscription/)).toBeInTheDocument();
  });
});
