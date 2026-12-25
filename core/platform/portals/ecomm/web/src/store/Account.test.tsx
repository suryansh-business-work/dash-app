import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { choose, click, dialog, type } from '../test/fixtures.tsx';
import type { Account, Facts } from './api.ts';
import { account, GET, here, home, keep, kept, order, POST, quote, visit } from './testkit.tsx';

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

const refused = (fields: Record<string, string>, error = 'Look again.') => ({ status: 422, body: { error, fields } });
const list = <T,>(items: T[], pages = 1) => ({ items, total: items.length, pages });
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const AT = '2026-12-01T10:00:00Z';
const CART = POST('/cart');
const FIND = POST('/orders/find');

/** A visit of somebody who is signed in. */
const signedIn = (path: string, me: Partial<Account> = {}, routes: Record<string, unknown> = {}, shop: Partial<Facts> = {}) =>
  visit(path, { [GET('/account')]: { account: account(me) }, [GET('/account/orders')]: list([]), ...routes }, { accountsOn: true, ...shop });

describe('signing in', () => {
  const CODE = POST('/account/code');
  const VERIFY = POST('/account/verify');
  const guest = (path: string, routes: Record<string, unknown> = {}, shop: Partial<Facts> = {}) =>
    visit(path, { [GET('/account')]: { account: null }, [CODE]: { ticket: 't1' }, [VERIFY]: { account: account() }, [GET('/account/orders')]: list([]), ...routes }, { accountsOn: true, ...shop });

  test('takes an email, then the code that was sent to it', async () => {
    keep('friend', 'ASHA22');
    const { api } = guest('/account', { [CODE]: refused({ email: 'Enter a full email address.' }) }, { referralsOn: true });
    expect(await screen.findByText(/A friend sent you, with the code ASHA22/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/p/acme/account');
    click('Send me a code');
    expect(await screen.findByText('Enter a full email address.')).toBeInTheDocument();
    api.set(CODE, { ticket: 't1' });
    type(/^Email/, 'asha@example.com');
    click('Send me a code');
    expect(await screen.findByText(/We sent a code to asha@example.com/)).toBeInTheDocument();
    click('Use another email or a new code');
    expect(screen.getByLabelText(/^Email/)).toHaveValue('asha@example.com');
    click('Send me a code');
    await screen.findByLabelText(/^Code from the email/);
    api.set(VERIFY, refused({ code: 'This code is wrong.' }));
    type(/^Code from the email/, '111111');
    type(/^Your name/, 'Asha Rao');
    click('Sign in');
    expect(await screen.findByText('This code is wrong.')).toBeInTheDocument();
    api.set(VERIFY, { account: account() });
    click('Sign in');
    expect(await screen.findByRole('heading', { name: 'Hello Asha Rao' })).toBeInTheDocument();
    expect(api.to(VERIFY)[1]!.body).toEqual({ ticket: 't1', code: '111111', name: 'Asha Rao', referral: 'ASHA22' });
    expect(kept('friend')).toBe('');
    expect(here()).toBe('/account');
    expect(await screen.findByText('You ordered nothing yet.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Your account: Asha Rao' })).toBeInTheDocument();
  });

  test.each([['/account?next=/cart', '/cart'], ['/account?next=//evil.example', '/account']])('%s goes on to %s', async (from, to) => {
    guest(from);
    for (const [label, value, button] of [[/^Email/, 'a@b.co', 'Send me a code'], [/^Code/, '123456', 'Sign in']] as const) {
      await screen.findByLabelText(label);
      type(label, value);
      click(button);
    }
    await waitFor(() => expect(here()).toBe(to));
  });

  test('takes the password that was set', async () => {
    const PASSWORD = POST('/account/password');
    const { api } = guest('/account', { [PASSWORD]: refused({ password: 'The email or the password is not right.' }) });
    fireEvent.click(await screen.findByRole('button', { name: 'Use a password' }));
    type(/^Email/, 'asha@example.com');
    type(/^Password/, 'wrong words here');
    click('Sign in');
    expect(await screen.findByText('The email or the password is not right.')).toBeInTheDocument();
    click('Use a code instead');
    expect(screen.queryByText('Look again.')).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/^Password/)).not.toBeInTheDocument();
    click('Use a password');
    expect(screen.getByLabelText(/^Password/)).toHaveValue('');
    type(/^Password/, 'four plain words here');
    api.set(PASSWORD, { account: account({ password: true }) });
    click('Sign in');
    expect(await screen.findByRole('heading', { name: 'Hello Asha Rao' })).toBeInTheDocument();
    expect(api.to(PASSWORD)[1]!.body).toEqual({ email: 'asha@example.com', password: 'four plain words here' });
  });

  test('sets a new password with a code when the old one is forgotten', async () => {
    const { api } = guest('/account');
    fireEvent.click(await screen.findByRole('button', { name: 'Use a password' }));
    click('Set a new password');
    expect(screen.getByText(/With it you choose a new password/)).toBeInTheDocument();
    type(/^Email/, 'asha@example.com');
    click('Send me a code');
    await screen.findByLabelText(/^Code from the email/);
    type(/^Code/, '123456');
    type(/^New password/, 'four plain words here');
    click('Sign in');
    expect(await screen.findByRole('heading', { name: 'Hello Asha Rao' })).toBeInTheDocument();
    expect(api.to(VERIFY)[0]!.body).toMatchObject({ code: '123456', password: 'four plain words here' });
  });

  test('a shop without accounts has no such page', async () => {
    visit('/account');
    expect(await screen.findByText('You can order here without signing in.')).toBeInTheDocument();
  });

  test('is asked for again once the session ended', async () => {
    const { api } = signedIn('/account/orders', {}, { [GET('/account/orders')]: { status: 401, body: { error: 'Please sign in.' } } });
    expect(await screen.findByRole('form', { name: 'Sign in' })).toBeInTheDocument();
    expect(api.to(GET('/account/orders'))).toHaveLength(1);
  });
});

describe('the account', () => {
  test('lists the orders, page by page', async () => {
    const one = { number: 'ORD-1', status: 'delivered', paymentStatus: 'paid', items: '2 x Mug', total: 20, placedAt: AT };
    const { api } = signedIn('/account', { points: 40, pointsWorth: 4 }, { [GET('/account/orders')]: list([one, { ...one, number: 'ORD-2', status: 'odd' }], 2) });
    expect(await screen.findByText('You have 40 points, worth €4.00. Ask the shop to use them.')).toBeInTheDocument();
    expect(await screen.findByRole('link', { name: 'ORD-1' })).toHaveAttribute('href', '/p/acme/track?order=ORD-1');
    expect(screen.getByText('odd')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(GET('/account/orders')).at(-1)!.query.get('page')).toBe('2'));
  });

  test('lists what was sent back', async () => {
    const one = { number: 'RET-1', orderNumber: 'ORD-1', status: 'refunded', items: '1 x Mug', refundAmount: 10, openedAt: AT };
    signedIn('/account/returns', { points: 0 }, { [GET('/account/returns')]: list([one, { ...one, number: 'RET-2', status: 'odd', refundAmount: null }]) });
    expect(await screen.findByText('Money given back')).toBeInTheDocument();
    expect(screen.getByText('odd')).toBeInTheDocument();
    expect(screen.getAllByText('€10.00')).toHaveLength(1);
    expect(screen.queryByText(/points/)).not.toBeInTheDocument();
  });

  test('keeps addresses', async () => {
    const SAVE = POST('/account/addresses');
    const DELETE = POST('/account/addresses/delete');
    const plain = { ...home, id: 'a2', label: '', main: false };
    const { api } = signedIn('/account/addresses', { addresses: [home, plain] }, {
      [SAVE]: refused({ label: 'Too long.', 'address.city': 'Fill this in.', address: 'You have 10 addresses already.' }), [DELETE]: { account: account({ addresses: [] }) },
    });
    fireEvent.click(await screen.findByRole('button', { name: 'Change Home' }));
    let box = await dialog();
    expect(within(box).queryByLabelText('Start the checkout with this one')).not.toBeInTheDocument();
    type('What you call it', 'Flat', box);
    click('Save the address', box);
    expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
    for (const text of ['Too long.', 'You have 10 addresses already.']) expect(within(box).getByText(text)).toBeInTheDocument();
    expect(api.to(SAVE)[0]!.body).toMatchObject({ id: 'a1', label: 'Flat', main: true, address: { city: 'Pune' } });
    click('Cancel', box);
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await gone();
    api.set(SAVE, { account: account({ addresses: [home, plain] }) });
    click('Add an address');
    box = await dialog();
    fireEvent.click(within(box).getByLabelText('Start the checkout with this one'));
    click('Save the address', box);
    expect(await screen.findByText('The address was saved.')).toBeInTheDocument();
    await gone();
    expect(api.to(SAVE)[1]!.body).toMatchObject({ id: '', main: true, address: { line1: '' } });
    click('Delete 1 High Street');
    click('Cancel', await dialog());
    await gone();
    expect(api.to(DELETE)).toHaveLength(0);
    click('Delete 1 High Street');
    click('Delete', await dialog());
    expect(await screen.findByText('No address is saved yet.')).toBeInTheDocument();
    expect(api.to(DELETE)[0]!.body).toEqual({ id: 'a2' });
  });

  test('shows the store credit and takes gift cards', async () => {
    const REDEEM = POST('/account/redeem');
    const entry = { id: 'e1', kind: 'gift-card', amount: 25, balance: 25, order: null, until: '2027-01-31', at: AT };
    const { api } = signedIn('/account/credit', { credit: 25 }, {
      [GET('/account/credit')]: { ...list([entry, { ...entry, id: 'e2', kind: 'odd', amount: -5, order: 'ORD-1', until: null }]), credit: 25, ends: { until: '2027-01-31', amount: 20 } },
      [REDEEM]: refused({ code: 'This code does not work.' }),
    });
    expect(await screen.findByText(/€20.00 can be used until/)).toBeInTheDocument();
    expect(screen.getByText('odd, ORD-1')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Use it' })).toBeDisabled();
    type('Code of the gift card', 'AAAA-BBBB');
    click('Use it');
    expect(await screen.findByText('This code does not work.')).toBeInTheDocument();
    api.set(REDEEM, { status: 429, body: { error: 'Too many wrong codes.' } });
    click('Use it');
    expect(await screen.findByText('Too many wrong codes.')).toBeInTheDocument();
    api.set(REDEEM, { amount: 50, credit: 75 });
    api.set(GET('/account/credit'), { ...list([]), credit: 75, ends: null });
    click('Use it');
    expect(await screen.findByText('€50.00 was added to your store credit.')).toBeInTheDocument();
    expect(screen.getByText('€75.00')).toBeInTheDocument();
    expect(await screen.findByText('Nothing came in or went out yet.')).toBeInTheDocument();
    expect(api.to(REDEEM)[0]!.body).toEqual({ code: 'AAAA-BBBB' });
  });

  test('helps to send friends', async () => {
    const referral = { code: 'ASHA22', link: 'https://shop.example/?ref=ASHA22', message: 'Try this shop', reward: 5, minOrder: 10, joined: 3, bought: 1, earned: 5, welcome: 'HELLO' };
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const first = signedIn('/account/friends', { creditOn: false, referral });
    expect(await screen.findByText(/Use the code HELLO/)).toBeInTheDocument();
    expect(screen.getByText(/of at least €10.00, you get €5.00 store credit/)).toBeInTheDocument();
    expect(screen.getByText('3 signed up, 1 bought, you earned €5.00.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Send with WhatsApp' })).toHaveAttribute('href', 'https://wa.me/?text=Try%20this%20shop');
    click('Copy the message');
    expect(await screen.findByText('The message was copied.')).toBeInTheDocument();
    click('Copy the link');
    await waitFor(() => expect(writeText.mock.calls).toEqual([['Try this shop'], ['https://shop.example/?ref=ASHA22']]));
    first.unmount();
    signedIn('/account/friends', { referral: { ...referral, reward: null, minOrder: 0, earned: 0, welcome: null } });
    expect(await screen.findByText(/gets a first order, you get a coupon/)).toBeInTheDocument();
    expect(screen.getByText('3 signed up, 1 bought.')).toBeInTheDocument();
  });

  test.each([
    [5, 0, /gets a first order, you get €5.00 store credit/], [null, 10, /a first order of at least €10.00, you get a coupon/],
  ])('says what a friend brings: reward %s from an order of %s', async (reward, minOrder, said) => {
    signedIn('/account/friends', { referral: { code: 'A', link: '', message: '', reward, minOrder, joined: 0, bought: 0, earned: 0, welcome: null } });
    expect(await screen.findByText(said)).toBeInTheDocument();
  });

  test('says how much store credit is left where it cannot be used now', async () => {
    signedIn('/account/credit', { creditOn: false, credit: 25 }, { [GET('/account/credit')]: { ...list([]), credit: 25, ends: null } });
    expect((await screen.findByText('€25.00')).parentElement).toHaveTextContent('You have €25.00 store credit.');
    expect(screen.queryByText(/Use it at the checkout/)).not.toBeInTheDocument();
  });

  test('sets a password with a code', async () => {
    const VERIFY = POST('/account/verify');
    const CODE = POST('/account/code');
    const { api } = signedIn('/account/details', {}, { [CODE]: { ticket: 't9' }, [VERIFY]: refused({ password: 'Use at least 10 characters.' }) });
    const form = await screen.findByRole('form', { name: 'Password' });
    click('Set a password', form);
    type(/^Code/, '123456', await within(form).findByLabelText(/^Code/).then(() => form));
    type(/^New password/, 'short', form);
    click('Save the password', form);
    expect(await within(form).findByText('Use at least 10 characters.')).toBeInTheDocument();
    api.set(VERIFY, { account: account({ password: true }) });
    type(/^New password/, 'four plain words here', form);
    click('Save the password', form);
    expect(await within(form).findByRole('button', { name: 'Change the password' })).toBeInTheDocument();
    expect(api.to(CODE)[0]!.body).toEqual({ email: 'asha@example.com' });
    expect(api.to(VERIFY)[1]!.body).toEqual({ ticket: 't9', code: '123456', password: 'four plain words here' });
  });

  test('changes the details and signs out', async () => {
    const SAVE = POST('/account/profile');
    const OUT = POST('/account/sign-out');
    const { api } = signedIn('/account/details', { phone: null }, { [SAVE]: refused({ name: 'Fill this in.' }), [OUT]: { status: 500, body: { error: 'Broken.' } } });
    const form = await screen.findByRole('form', { name: 'Your details' });
    type(/^Name/, '', form);
    type(/^Phone/, '555', form);
    fireEvent.click(within(form).getByLabelText('Send me news and offers'));
    click('Save', form);
    expect(await within(form).findByText('Fill this in.')).toBeInTheDocument();
    expect(api.to(SAVE)[0]!.body).toEqual({ name: '', phone: '555', marketing: true });
    api.set(SAVE, { account: account({ name: 'Asha R.' }) });
    click('Save', form);
    expect(await screen.findByRole('heading', { name: 'Hello Asha R.' })).toBeInTheDocument();
    click('Sign out');
    await waitFor(() => expect(api.to(OUT)).toHaveLength(1));
    // It did not work, so the account stays.
    expect(await screen.findByRole('heading', { name: 'Hello Asha R.' })).toBeInTheDocument();
    api.set(OUT, { ok: true });
    click('Sign out on every device');
    expect(await screen.findByRole('form', { name: 'Sign in' })).toBeInTheDocument();
    expect(api.to(OUT).map((c) => c.body)).toEqual([{ everywhere: false }, { everywhere: true }]);
  });

  test('has nothing at an address it does not know, and no friends without a program', async () => {
    const { unmount } = signedIn('/account/else');
    expect(await screen.findByText('Page not found')).toBeInTheDocument();
    unmount();
    signedIn('/account/friends');
    expect(await screen.findByText('Page not found')).toBeInTheDocument();
  });
});

describe('ordering with an account', () => {
  const two = [{ variant: 'v1', quantity: 2 }];
  const ORDERS = POST('/orders');
  const button = () => screen.getByRole('button', { name: 'Place the order' });

  test('a shop may only take orders of people who signed in', async () => {
    keep('cart', two);
    visit('/checkout', { [GET('/account')]: { account: null } }, { accountsOn: true, guestCheckout: false });
    expect(await screen.findByText(/takes orders of people who signed in/)).toBeInTheDocument();
    expect(within(screen.getByRole('main')).getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/p/acme/account?next=/checkout');
  });

  test('a guest is offered to sign in, and the cart is kept for a reminder', async () => {
    keep('cart', two);
    const { api } = visit('/checkout', { [GET('/account')]: { account: null }, [CART]: quote({ deliveryDays: 1 }), [POST('/cart/keep')]: { status: 500, body: { error: 'Broken.' } } }, { accountsOn: true, cartsOn: true });
    expect(await screen.findByText(/the form fills itself in/)).toBeInTheDocument();
    expect(screen.getByText(/may remind you of your cart by email/)).toBeInTheDocument();
    expect(screen.getByText('It takes about 1 day to arrive.')).toBeInTheDocument();
    type(/^Email/, 'b@example.com');
    await waitFor(() => expect(api.to(POST('/cart/keep'))[0]?.body).toEqual({ email: 'b@example.com', lines: two }), { timeout: 4000 });
    expect(screen.queryByText('Broken.')).not.toBeInTheDocument();
  });

  test('starts with the saved address and pays with store credit', async () => {
    keep('cart', two);
    const office = { ...home, id: 'a2', label: '', main: false, address: { ...home.address, line1: '2 Low Street', city: 'Delhi' } };
    const { api } = signedIn('/checkout', { addresses: [home, office], credit: 30 }, {
      [CART]: quote({ credit: 30, deliveryDays: 3, delivers: true }), [ORDERS]: { number: 'ORD-1', total: 20 }, [FIND]: order({ creditUsed: 20, due: 0 }),
    }, { codOn: false });
    expect(await screen.findByText('It takes about 3 days to arrive.')).toBeInTheDocument();
    expect(screen.getByLabelText(/^Email/)).toBeDisabled();
    expect(button()).toBeDisabled();
    await choose('A saved address', '2 Low Street, Delhi');
    expect(screen.getByLabelText(/^City/)).toHaveValue('Delhi');
    await choose('A saved address', 'Another address');
    expect(screen.getByLabelText(/^City/)).toHaveValue('');
    await choose('A saved address', 'Home, 1 High Street, Pune');
    expect(screen.queryByLabelText('Keep this address in my account')).not.toBeInTheDocument();
    type(/^City/, 'Nagpur');
    fireEvent.click(screen.getByLabelText('Keep this address in my account'));
    api.set(CART, quote({ credit: 30, creditUsed: 20, due: 0, delivers: true }));
    fireEvent.click(screen.getByLabelText(/Use my store credit/));
    expect(await screen.findByText('It pays for everything.')).toBeInTheDocument();
    expect(screen.getByText('- €20.00')).toBeInTheDocument();
    expect(screen.getByText('Still to pay')).toBeInTheDocument();
    await waitFor(() => expect(button()).toBeEnabled());
    api.set(GET('/account'), { account: account({ name: 'Asha Again' }) });
    click('Place the order');
    expect(await screen.findByText(/The shop has your order/)).toBeInTheDocument();
    expect(api.to(ORDERS)[0]!.body).toMatchObject({ credit: true, saveAddress: true, due: 0, total: 20, delivery: { city: 'Nagpur' }, email: 'asha@example.com' });
    expect(await screen.findByRole('link', { name: 'Your account: Asha Again' })).toBeInTheDocument();
  });

  test('an account without a phone and addresses uses what the browser kept; the order counts even if the account is not read again', async () => {
    keep('cart', two);
    keep('contact', { name: 'Old', email: 'old@example.com', phone: '555', delivery: { ...home.address, city: 'Goa' } });
    const { api } = signedIn('/checkout', { phone: null, addresses: [] }, { [CART]: quote(), [ORDERS]: { number: 'ORD-1', total: 20 }, [FIND]: order() });
    expect(await screen.findByLabelText(/^Phone/)).toHaveValue('555');
    expect(screen.getByLabelText(/^City/)).toHaveValue('Goa');
    await waitFor(() => expect(button()).toBeEnabled());
    api.set(GET('/account'), { status: 500, body: { error: 'Broken.' } });
    click('Place the order');
    expect(await screen.findByText(/The shop has your order/)).toBeInTheDocument();
    await waitFor(() => expect(api.to(GET('/account'))).toHaveLength(2));
    expect(screen.getByRole('link', { name: 'Your account: Asha Rao' })).toBeInTheDocument();
  });

  test('an order of the account opens without its key', async () => {
    const { api } = signedIn('/track?order=ORD-1', {}, { [FIND]: order({ test: true }) });
    expect(await screen.findByText('Only a test')).toBeInTheDocument();
    expect(api.to(FIND)[0]!.body).toEqual({ order: 'ORD-1' });
  });

  test('a return may become store credit', async () => {
    const RETURN = POST('/orders/return');
    const line = { ...order().lines[0]!, returnable: 1 };
    const { api } = signedIn('/track?order=ORD-1', {}, { [FIND]: order({ status: 'delivered', canReturn: true, toCredit: true, lines: [line] }), [RETURN]: order({ status: 'delivered' }) });
    fireEvent.click(await screen.findByRole('button', { name: 'Send something back' }));
    const box = await dialog();
    fireEvent.click(within(box).getByLabelText('Give me store credit instead of the money'));
    click('Ask for the return', box);
    expect(await screen.findByText(/has your return/)).toBeInTheDocument();
    expect(api.to(RETURN)[0]!.body).toMatchObject({ toCredit: true });
  });
});
