import { act, screen, waitFor } from '@testing-library/react';
import { click, type } from '../test/fixtures.tsx';
import { browser, type PayState } from './api.ts';
import { account, GET, here, keep, kept, order, POST, quote, visit } from './testkit.tsx';

const PAY = POST('/orders/pay');
const STATE = POST('/orders/pay/state');
const STOP = POST('/orders/pay/stop');
const FIND = POST('/orders/find');
const AT = 'https://gateway.example/p1';
const pay = (change: Partial<PayState> = {}): PayState => ({ number: 'ORD-1', status: 'open', due: 20, url: AT, refused: false, until: '2026-12-19T10:30:00Z', waits: true, ...change });
/** The next time it asks. */
const later = () => act(() => vi.advanceTimersByTimeAsync(3000));

beforeEach(() => {
  window.localStorage.clear();
  vi.useFakeTimers({ shouldAdvanceTime: true });
  vi.spyOn(browser, 'leave').mockImplementation(() => undefined);
});
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

const own = (path: string, routes: Record<string, unknown>) => {
  keep('orders', [{ number: 'ORD-1', key: 'k1' }]);
  return visit(path, routes);
};

describe('paying an order', () => {
  test('goes to the gateway once its page is there, and shows the order once it is paid', async () => {
    const { api } = own('/pay?order=ORD-1', { [PAY]: pay({ status: 'waiting', url: null }), [STATE]: pay(), [FIND]: order({ status: 'paid', due: 0 }) });
    expect(await screen.findByText(/is being opened/)).toBeInTheDocument();
    expect(api.to(PAY)[0]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' } });
    expect(browser.leave).not.toHaveBeenCalled();
    await later();
    await waitFor(() => expect(browser.leave).toHaveBeenCalledExactlyOnceWith(AT));
    expect(screen.getByRole('link', { name: 'Go to the payment' })).toHaveAttribute('href', AT);
    expect(screen.getByText('To pay: €20.00')).toBeInTheDocument();
    expect(screen.getByText(/are kept for you until/)).toBeInTheDocument();
    expect(api.to(STATE)[0]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' } });
    api.set(STATE, pay({ status: 'paid', due: 0, url: null }));
    await later();
    expect(await screen.findByText(/The shop has your order/)).toBeInTheDocument();
    expect(here()).toBe('/track?order=ORD-1&new=1');
    expect(browser.leave).toHaveBeenCalledOnce();
  });

  test('the address somebody comes back to proves nothing: the shop asks the gateway', async () => {
    const { api } = own('/pay?order=ORD-1&back=1&status=paid', { [STATE]: pay({ refused: true }) });
    expect(await screen.findByText(/No payment has arrived yet/)).toBeInTheDocument();
    expect(screen.getByText(/The last try did not work/)).toBeInTheDocument();
    expect(api.to(STATE)[0]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' }, back: true });
    expect(api.to(PAY)).toHaveLength(0);
    expect(browser.leave).not.toHaveBeenCalled();
    api.set(STATE, pay({ status: 'checking', url: null }));
    await later();
    expect(await screen.findByText(/is being checked/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'I do not want to pay' })).not.toBeInTheDocument();
    api.set(STATE, pay({ status: 'failed', url: null, until: null, waits: false }));
    await later();
    expect(await screen.findByText(/nothing was taken/)).toBeInTheDocument();
    const asked = api.to(STATE).length;
    await later();
    expect(api.to(STATE)).toHaveLength(asked);
    api.set(PAY, pay({ url: `${AT}-again` }));
    click('Pay now');
    await waitFor(() => expect(browser.leave).toHaveBeenCalledWith(`${AT}-again`));
  });

  test('who does not want to pay has the products back in the cart', async () => {
    const { api } = own('/pay?order=ORD-1', { [PAY]: pay({ status: 'ended', url: null }), [STOP]: { status: 409, body: { error: 'This order does not wait for a payment any more.' } }, [FIND]: order({ status: 'cancelled' }), [POST('/cart')]: quote() });
    expect(await screen.findByText(/is closed, and nothing was paid/)).toBeInTheDocument();
    click('I do not want to pay');
    expect(await screen.findByText('This order does not wait for a payment any more.')).toBeInTheDocument();
    api.set(STOP, pay({ status: 'cancelled', url: null, until: null, waits: false, due: 0 }));
    click('I do not want to pay');
    expect(await screen.findByText(/was cancelled because it was not paid/)).toBeInTheDocument();
    click('Put the products back in the cart');
    await waitFor(() => expect(here()).toBe('/cart'));
    expect(kept('cart')).toEqual([{ variant: 'v1', quantity: 2 }]);
  });

  test('says when it cannot go on, and asks again', async () => {
    const { api } = own('/pay?order=ORD-1', { [PAY]: { status: 409, body: { error: 'This order cannot be paid online.' } } });
    expect(await screen.findByText('This order cannot be paid online.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'See the order' })).toHaveAttribute('href', '/p/acme/track?order=ORD-1');
    api.set(PAY, pay());
    click('Try again');
    expect(await screen.findByText(/No payment has arrived yet/)).toBeInTheDocument();
    api.set(STATE, { status: 500, body: { error: 'Broken.' } });
    await later();
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(STATE, pay({ status: 'none', url: null }));
    click('Try again');
    expect(await screen.findByText('This order is not paid yet.')).toBeInTheDocument();
  });

  test('needs an order, and who placed it', async () => {
    const first = visit('/pay');
    expect(await screen.findByText('Nothing to pay')).toBeInTheDocument();
    first.unmount();
    const second = visit('/pay?order=ORD-1');
    expect(await screen.findByRole('link', { name: 'Look it up' })).toHaveAttribute('href', '/p/acme/track?order=ORD-1');
    second.unmount();
    const { api } = visit('/pay?order=ORD-1', { [GET('/account')]: { account: account() }, [PAY]: pay() }, { accountsOn: true });
    expect(await screen.findByText(/No payment has arrived yet/)).toBeInTheDocument();
    expect(api.to(PAY)[0]!.body).toEqual({ proof: { order: 'ORD-1' } });
  });

  test('an order that was looked up by hand is paid with what it was found with', async () => {
    const { api } = visit('/track', { [FIND]: order({ payNow: true, payOnDelivery: false, waitsUntil: '2026-12-19T10:30:00Z', refunding: 5 }), [PAY]: pay() });
    const form = await screen.findByRole('form', { name: 'Find an order' });
    const proof = { order: 'ORD-1', email: 'asha@example.com', phone: '98765' };
    type('Order number', proof.order, form);
    type('Email', proof.email, form);
    type('Phone', proof.phone, form);
    click('Find the order', form);
    expect(await screen.findByText(/starts on this order once it is paid/)).toBeInTheDocument();
    expect(screen.getByText(/€5.00 is on its way back/)).toBeInTheDocument();
    click('Pay now');
    await waitFor(() => expect(api.to(PAY)[0]!.body).toEqual({ proof }));
    expect(here()).toBe('/pay?order=ORD-1');
    expect(kept('paying')).toEqual(proof);
  });
});

test('leaves for another page', () => {
  vi.restoreAllMocks();
  browser.leave('#there');
  expect(window.location.hash).toBe('#there');
});

describe('the checkout', () => {
  const ORDERS = POST('/orders');
  const PHONE = POST('/phone');
  const PHONE_STATE = POST('/phone/state');
  const start = (routes: Record<string, unknown>, shop = {}) => {
    keep('cart', [{ variant: 'v1', quantity: 2 }]);
    return visit('/checkout', { [POST('/cart')]: quote({ due: 20 }), ...routes }, { onlineOn: true, ...shop });
  };

  test('an order that is paid online goes on to the payment', async () => {
    const { api } = start({ [ORDERS]: { number: 'ORD-1', pay: true }, [PAY]: pay() });
    (await screen.findByLabelText('Pay online now')).click();
    const button = await screen.findByRole('button', { name: 'Order and pay' });
    await waitFor(() => expect(button).toBeEnabled());
    click('Order and pay');
    await waitFor(() => expect(browser.leave).toHaveBeenCalledWith(AT));
    expect(api.to(ORDERS)[0]!.body).toMatchObject({ pay: 'online' });
    expect(here()).toBe('/pay?order=ORD-1');
    expect(kept('cart')).toEqual([]);
  });

  test('says what paying online saves', async () => {
    start({ [POST('/cart')]: quote({ due: 18, total: 18, onlineOff: 2 }) }, { onlinePercent: 10 });
    expect(await screen.findByLabelText('Pay online now (10% off)')).toBeInTheDocument();
    expect(screen.getByText('Discount for paying online')).toBeInTheDocument();
  });

  test('nothing is paid online while the shop is tried out', async () => {
    start({}, { testOn: true });
    expect(await screen.findByLabelText('Pay for the test')).toBeInTheDocument();
    expect(screen.queryByLabelText('Pay online now')).not.toBeInTheDocument();
  });

  test('who pays at the door proves the phone number first', async () => {
    const { api } = start({ [PHONE]: { status: 422, body: { error: 'Look again.', fields: { phone: 'Enter a whole phone number.' } } }, [ORDERS]: { status: 422, body: { error: 'Look again.', fields: { phoneCode: 'Confirm your phone number first.' } } } }, { codCode: true });
    (await screen.findByLabelText('Pay when it arrives')).click();
    expect(await screen.findByRole('button', { name: 'Send me the code' })).toBeDisabled();
    type(/^Phone/, '12');
    click('Send me the code');
    expect(await screen.findAllByText('Enter a whole phone number.')).toHaveLength(2);
    type(/^Phone/, '+44 20 7946 0000');
    expect(screen.queryByText('Enter a whole phone number.')).not.toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Place the order' })).toBeEnabled());
    click('Place the order');
    expect(await screen.findByText('Confirm your phone number first.')).toBeInTheDocument();
    api.set(PHONE, { status: 409, body: { error: 'The shop needs no code.' } });
    click('Send me the code');
    expect(await screen.findByText('The shop needs no code.')).toBeInTheDocument();
    api.set(PHONE, () => { throw new TypeError('No network.'); });
    click('Send me the code');
    expect(await screen.findByText('No network.')).toBeInTheDocument();

    api.set(PHONE, { id: 'c1', status: 'asked', page: null });
    api.set(PHONE_STATE, { status: 500, body: {} });
    click('Send me the code');
    expect(await screen.findByText('The code is on its way to +44 20 7946 0000.')).toBeInTheDocument();
    const { key, phone } = api.to(PHONE).at(-1)!.body as Record<string, string>;
    expect(phone).toBe('+44 20 7946 0000');
    await later();
    api.set(PHONE_STATE, { id: 'c1', status: 'sent', page: 'https://codes.example/1' });
    await later();
    expect(await screen.findByRole('link', { name: 'Type in the code' })).toHaveAttribute('href', 'https://codes.example/1');
    expect(api.to(PHONE_STATE)[0]!.body).toEqual({ key, id: 'c1' });
    api.set(PHONE_STATE, { id: 'c1', status: 'failed', page: 'https://codes.example/1' });
    await later();
    expect(await screen.findByText(/typed in wrong too often/)).toBeInTheDocument();
    api.set(PHONE, { id: 'c2', status: 'expired', page: null });
    click('Send a new code');
    expect(await screen.findByText(/The code is too old now/)).toBeInTheDocument();
    api.set(PHONE, { id: 'c3', status: 'sent', page: 'https://codes.example/3' });
    api.set(PHONE_STATE, { id: 'c3', status: 'verified', page: null });
    click('Send a new code');
    await later();
    expect(await screen.findByText('Number confirmed')).toBeInTheDocument();
    expect(screen.queryByText('Confirm your phone number first.')).not.toBeInTheDocument();
    api.set(ORDERS, { number: 'ORD-1', pay: false });
    api.set(FIND, order());
    await waitFor(() => expect(screen.getByRole('button', { name: 'Place the order' })).toBeEnabled());
    click('Place the order');
    expect(await screen.findByText(/The shop has your order/)).toBeInTheDocument();
    expect((api.to(ORDERS).at(-1)!.body as { key: string }).key).toBe(key);
  });
});
