import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click, type } from '../test/fixtures.tsx';
import { browser, type GiftOffer, type GiftPay, type Occasion } from './api.ts';
import { onColour } from './Occasion.tsx';
import { account, BASE, GET, here, home, item, keep, kept, POST, quote, visit } from './testkit.tsx';

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

describe('gift cards', () => {
  const OFFER = GET('/gift-cards');
  const BUY = POST('/gift-cards');
  const offer = (change: Partial<GiftOffer> = {}): GiftOffer => ({
    on: true, amounts: [25, 50], min: 10, max: 100, days: 365, most: 5, payNote: 'Account 12-34',
    designs: [{ id: 'd1', name: 'Cake', occasion: 'birthday', colour: '#7c2d12', image: 'f1' }, { id: 'd2', name: 'Plain', occasion: null, colour: null, image: null }], ...change,
  });
  const order = () => click('Order the gift card');

  test('are chosen, sent to somebody and paid later', async () => {
    const { api } = visit('/gift-cards', { [OFFER]: offer(), [BUY]: { status: 422, body: { error: 'Look again.', fields: { toEmail: 'Enter a full email address.', amount: 'Choose an amount of the shop.' } } } }, { giftCardsOn: true });
    expect(await screen.findByRole('img', { name: 'Gift card of Acme Store: €25.00' })).toBeInTheDocument();
    expect(screen.getByText(/It can be used for 365 days/)).toBeInTheDocument();
    expect(within(screen.getByRole('contentinfo')).getByRole('link', { name: 'Gift cards' })).toHaveAttribute('href', '/p/acme/gift-cards');
    fireEvent.click(screen.getByLabelText('Plain'));
    fireEvent.click(screen.getByLabelText('€50.00'));
    click('More: Gift cards');
    expect(screen.getByText('Together €100.00')).toBeInTheDocument();
    order();
    expect(await screen.findByText('Enter a full email address.')).toBeInTheDocument();
    expect(screen.getByText('Choose an amount of the shop.')).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('Another amount'));
    expect(screen.getByRole('img', { name: 'Gift card of Acme Store: Choose an amount' })).toBeInTheDocument();
    order();
    await waitFor(() => expect(api.to(BUY)).toHaveLength(2));
    type('Your amount', ' 30 ');
    type('Their name', 'Bela');
    type(/^Their email/, 'bela@example.com');
    type('Your message', 'Enjoy');
    expect(screen.getAllByText('Enjoy')).toHaveLength(2);
    type(/^Send it on/, '2026-12-24');
    type(/^Your name/, 'Asha');
    type(/^Your email/, 'asha@example.com');
    fireEvent.change(within(screen.getByRole('main')).getByLabelText('Website', { selector: 'input' }), { target: { value: '' } });
    fireEvent.change(within(screen.getByRole('main')).getByLabelText('Website', { selector: 'input' }), { target: { value: 'x' } });
    api.set(BUY, { number: 'GIFT-1001', total: 60, payNote: 'Account 12-34' });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Order the gift card' })).toBeEnabled());
    order();
    expect(await screen.findByText(/Please pay €60.00 and name GIFT-1001/)).toBeInTheDocument();
    expect(screen.getByText('Account 12-34')).toBeInTheDocument();
    const sent = api.to(BUY).map((c) => c.body as { key: string; card: Record<string, unknown> });
    expect(sent[0]!.card).toMatchObject({ design: 'd2', amount: '50', quantity: 2, sendOn: null });
    expect(sent[1]!.card).toMatchObject({ amount: '0' });
    expect(sent[2]).toMatchObject({
      website: 'x', key: sent[0]!.key,
      card: { design: 'd2', amount: '30', quantity: 2, toName: 'Bela', toEmail: 'bela@example.com', message: 'Enjoy', fromName: 'Asha', fromEmail: 'asha@example.com', sendOn: '2026-12-24' },
    });
    expect(sent[2]!.card).not.toHaveProperty('own');
    click('Buy another one');
    expect(await screen.findByRole('form', { name: 'Buy a gift card' })).toBeInTheDocument();
  });

  test('a small offer asks for less, and knows who is signed in', async () => {
    const { api } = visit('/gift-cards', { [OFFER]: offer({ amounts: [], designs: [], days: 0, most: 1 }), [GET('/account')]: { account: account() }, [BUY]: { number: 'GIFT-1', total: 20, payNote: '' } }, { giftCardsOn: true, accountsOn: true });
    expect(await screen.findByText(/It can always be used/)).toBeInTheDocument();
    expect(screen.queryByText('How it looks')).not.toBeInTheDocument();
    expect(screen.queryByText('How many')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/^Your email/)).toHaveValue('asha@example.com');
    type('Your amount', '20');
    order();
    expect(await screen.findByText('Thank you')).toBeInTheDocument();
    expect(api.to(BUY)[0]!.body).toMatchObject({ card: { design: null, amount: '20', fromName: 'Asha Rao' } });
  });

  test('only fixed amounts, for somebody this browser knows', async () => {
    keep('contact', { name: 'Old', email: 'old@example.com', phone: '', delivery: home.address });
    visit('/gift-cards', { [OFFER]: offer({ max: 0 }) }, { giftCardsOn: true });
    expect(await screen.findByLabelText(/^Your name/)).toHaveValue('Old');
    expect(screen.queryByLabelText('Another amount')).not.toBeInTheDocument();
  });

  test('a shop that sells none says so', async () => {
    visit('/gift-cards', { [OFFER]: offer({ on: false }) });
    expect(await screen.findByText('The shop sells no gift cards at the moment.')).toBeInTheDocument();
  });

  test('are found in the menu', async () => {
    visit('/track', { [OFFER]: offer() }, { giftCardsOn: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Browse' }));
    fireEvent.click(within(await screen.findByRole('navigation', { name: 'Everything in the shop' })).getByRole('link', { name: 'Gift cards' }));
    await waitFor(() => expect(here()).toBe('/gift-cards'));
  });
});

describe('gift cards paid online', () => {
  const PAY = POST('/gift-cards/pay');
  const STATE = POST('/gift-cards/pay/state');
  const AT = 'https://pay.example/g1';
  const pay = (change: Partial<GiftPay> = {}): GiftPay => ({ number: 'GIFT-1001', total: 60, status: 'waiting', url: null, online: true, payNote: '', ...change });
  const later = () => act(() => vi.advanceTimersByTimeAsync(3000));
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.spyOn(browser, 'leave').mockImplementation(() => undefined);
  });
  afterEach(() => vi.useRealTimers());

  test('ordering one goes on to the page to pay on', async () => {
    const offer: GiftOffer = { on: true, amounts: [25], min: 0, max: 0, days: 0, most: 1, payNote: '', designs: [] };
    const { api } = visit('/gift-cards', {
      [GET('/gift-cards')]: offer, [POST('/gift-cards')]: { number: 'GIFT-1001', total: 25, payNote: '', online: true }, [PAY]: pay(), [STATE]: pay({ status: 'open', url: AT }),
    }, { giftCardsOn: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Order the gift card' }));
    expect(await screen.findByText('The page to pay on is being opened…')).toBeInTheDocument();
    expect(api.to(PAY)[0]!.body).toEqual({ key: (api.to(POST('/gift-cards'))[0]!.body as { key: string }).key });
    await later();
    await waitFor(() => expect(browser.leave).toHaveBeenCalledExactlyOnceWith(AT));
    expect(screen.getByRole('link', { name: 'Go to the payment' })).toHaveAttribute('href', AT);
    expect(screen.getByText('To pay: €60.00')).toBeInTheDocument();
  });

  test('back from there the page waits for the money, then thanks', async () => {
    const { api } = visit('/gift-cards?pay=k1&back=1', { [STATE]: pay({ status: 'open', url: AT }), [GET('/gift-cards')]: { on: false, amounts: [], designs: [] } }, { giftCardsOn: true });
    expect(await screen.findByText(/No payment has arrived yet/)).toBeInTheDocument();
    expect(browser.leave).not.toHaveBeenCalled();
    api.set(STATE, pay({ status: 'checking' }));
    await later();
    expect(await screen.findByText(/Your payment is being checked/)).toBeInTheDocument();
    expect(screen.queryByText(/To pay/)).not.toBeInTheDocument();
    api.set(STATE, pay({ status: 'paid' }));
    await later();
    expect(await screen.findByText(/GIFT-1001 is paid/)).toBeInTheDocument();
    click('Buy another one');
    expect(await screen.findByText('The shop sells no gift cards at the moment.')).toBeInTheDocument();
  });

  test('what did not work can be tried again, or paid another way', async () => {
    const { api } = visit('/gift-cards?pay=k1&back=1', { [STATE]: pay({ status: 'failed', payNote: 'Account 12-34' }), [PAY]: { status: 409, body: { error: 'The shop takes no online payments now.' } } }, { giftCardsOn: true });
    expect(await screen.findByText(/The payment did not work/)).toBeInTheDocument();
    expect(screen.getByText('Account 12-34')).toBeInTheDocument();
    click('Pay now');
    expect(await screen.findByText('The shop takes no online payments now.')).toBeInTheDocument();
    api.set(PAY, pay({ status: 'open', url: AT }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Pay now' })).toBeEnabled());
    click('Pay now');
    await waitFor(() => expect(browser.leave).toHaveBeenCalledWith(AT));
  });

  test.each([['ended', /is closed, and nothing was paid/], ['none', /are not paid yet/], ['cancelled', /The shop cancelled these/]] as const)('%s', async (status, text) => {
    visit('/gift-cards?pay=k1&back=1', { [STATE]: pay({ status, online: false }) }, { giftCardsOn: true });
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pay now' })).not.toBeInTheDocument();
    expect(!!screen.queryByRole('button', { name: 'Buy another one' })).toBe(status === 'cancelled');
  });

  test('a link nobody knows says so and can be tried again', async () => {
    const { api } = visit('/gift-cards?pay=k1', { [PAY]: { status: 404, body: { error: 'No such gift card.' } }, [STATE]: pay({ status: 'none' }) }, { giftCardsOn: true });
    expect(await screen.findByText('No such gift card.')).toBeInTheDocument();
    click('Try again');
    expect(await screen.findByText(/are not paid yet/)).toBeInTheDocument();
    expect(api.to(STATE)).toHaveLength(1);
  });
});

describe('a cart that was left', () => {
  const RESTORE = POST('/cart/restore');
  const STOP = POST('/cart/stop');

  test.each([['TEN', 'TEN'], ['', 'OLD']])('comes back with the link of the reminder (coupon "%s")', async (coupon, used) => {
    keep('cart', [{ variant: 'v1', quantity: 1 }, { variant: 'v2', quantity: 1 }]);
    keep('coupon', 'OLD');
    const { api } = visit('/cart?restore=t1', { [RESTORE]: { lines: [{ variant: 'v1', quantity: 2 }], coupon }, [POST('/cart')]: quote() });
    await waitFor(() => expect(here()).toBe('/cart'));
    expect(api.to(RESTORE)[0]!.body).toEqual({ token: 't1' });
    expect(kept('cart')).toEqual([{ variant: 'v1', quantity: 2 }, { variant: 'v2', quantity: 1 }]);
    expect(kept('coupon')).toBe(used);
  });

  test('may be gone', async () => {
    visit('/cart?restore=t1', { [RESTORE]: { status: 404, body: { error: 'Gone.' } } });
    expect(await screen.findByText('This cart is no longer there')).toBeInTheDocument();
  });

  test.each([[{ lines: [], coupon: 'TEN' }], [{ status: 404, body: { error: 'Gone.' } }]])('does nothing once the page is left', async (answer) => {
    const { unmount } = visit('/cart?restore=t1', { [RESTORE]: answer });
    const real = fetch;
    let reply: (() => void) | undefined;
    // The answer comes only after the page was left.
    vi.stubGlobal('fetch', (path: string, init: RequestInit) => (path.endsWith('/cart/restore')
      ? new Promise((done) => { reply = () => done(real(path, init)); })
      : real(path, init)));
    await waitFor(() => expect(reply).toBeDefined());
    unmount();
    reply!();
    await new Promise((done) => { setTimeout(done, 20); });
    expect(here()).toBe('/cart?restore=t1');
    expect(window.localStorage.getItem('shop.acme.coupon')).toBeNull();
  });

  test('can be forgotten for good', async () => {
    const { api } = visit('/cart?stop=t1', { [STOP]: { status: 500, body: { error: 'Broken.' } } });
    fireEvent.click(await screen.findByRole('button', { name: 'Stop the reminders' }));
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(STOP, { ok: true });
    click('Stop the reminders');
    expect(await screen.findByText('No more reminders')).toBeInTheDocument();
    expect(api.to(STOP)[0]!.body).toEqual({ token: 't1' });
  });

  test('of somebody who signed in is kept on every page', async () => {
    keep('cart', [{ variant: 'v1', quantity: 2 }]);
    const { api } = visit('/track', { [GET('/account')]: { account: account() }, [POST('/cart/keep')]: { ok: true } }, { accountsOn: true, cartsOn: true });
    await waitFor(() => expect(api.to(POST('/cart/keep'))[0]?.body).toEqual({ email: 'asha@example.com', lines: [{ variant: 'v1', quantity: 2 }] }), { timeout: 4000 });
  });
});

describe('a friend', () => {
  test('is remembered from the link until the first sign-in', async () => {
    visit('/?ref=asha22', { [GET('/home')]: { sections: [], rows: [] } }, { accountsOn: true, referralsOn: true });
    expect(await screen.findByText(/A friend sent you here/)).toBeInTheDocument();
    expect(kept('friend')).toBe('ASHA22');
  });

  test('a code that cannot be one is not kept', async () => {
    visit('/?ref=%3Cb%3E', { [GET('/home')]: { sections: [], rows: [] } }, { referralsOn: true });
    expect(await screen.findByText('New products are on their way.')).toBeInTheDocument();
    expect(screen.queryByText(/A friend sent you here/)).not.toBeInTheDocument();
    expect(window.localStorage.getItem('shop.acme.friend')).toBeNull();
  });
});

describe('an occasion', () => {
  const diwali: Occasion = { name: 'Festival of lights', greeting: 'Happy Diwali', announcement: 'Open till late', colour: '#C2410C', effect: 'lights', background: 'bg1', logo: 'logo1' };
  const at = (occasion: Partial<Occasion> | null) => visit('/', { [GET('/home')]: { sections: [], rows: [] } }, { announcement: 'Always open', logo: '/plain.png', occasion: occasion && { ...diwali, ...occasion } });

  test('dresses the shop up', async () => {
    const { container } = at({});
    const greeting = await screen.findByRole('region', { name: 'Festival of lights' });
    expect(greeting).toHaveTextContent('Happy Diwali');
    expect(getComputedStyle(greeting).backgroundImage).toContain(`${BASE}/images/bg1`);
    expect(screen.getByText('Open till late')).toBeInTheDocument();
    expect(screen.queryByText('Always open')).not.toBeInTheDocument();
    expect(container.querySelector(`img[src="${BASE}/images/logo1"]`)).toBeInTheDocument();
    expect(screen.getByTestId('effect')).toHaveAttribute('aria-hidden', 'true');
  });

  test('may be only a picture, or only an effect', async () => {
    const first = at({ greeting: null, announcement: null, colour: null, logo: null, effect: 'snow' });
    expect(await screen.findByRole('region', { name: 'Festival of lights' })).toHaveTextContent('Festival of lights');
    expect(screen.getByText('Always open')).toBeInTheDocument();
    expect(first.container.querySelector('img[src="/plain.png"]')).toBeInTheDocument();
    expect(screen.getByTestId('effect')).toHaveTextContent('❄');
    first.unmount();
    const second = at({ background: null, colour: '#fde68a', effect: 'unknown' });
    expect(await screen.findByRole('region', { name: 'Festival of lights' })).toBeInTheDocument();
    expect(screen.queryByTestId('effect')).not.toBeInTheDocument();
    second.unmount();
    at({ greeting: null, background: null });
    expect(await screen.findByText('Open till late')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Festival of lights' })).not.toBeInTheDocument();
  });

  test('its text can always be read', () => {
    expect(onColour('#C2410C')).toEqual({ bgcolor: '#C2410C', color: '#ffffff' });
    expect(onColour('#fde68a').color).toBe('#111111');
    expect(onColour(null)).toEqual({});
  });
});

test('a shop that is only tried out says so and takes a pretended payment', async () => {
  keep('cart', [{ variant: 'v1', quantity: 2 }]);
  const { api } = visit('/checkout', { [POST('/cart')]: quote(), [POST('/orders')]: { status: 409, body: { error: 'Stop here.' } } }, { testOn: true });
  expect(await screen.findByText(/only being tried out/)).toBeInTheDocument();
  fireEvent.click(await screen.findByLabelText('Pay for the test'));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Place the order' })).toBeEnabled());
  click('Place the order');
  expect(await screen.findByText('Stop here.')).toBeInTheDocument();
  expect(api.to(POST('/orders'))[0]!.body).toMatchObject({ pay: 'test' });
});

test.each([[1, 'It takes about 1 day.'], [4, 'It takes about 4 days.']])('a product says where and how fast it arrives (%i)', async (days, text) => {
  visit('/item/mug', { [GET('/products/mug')]: item(), [POST('/delivery')]: { delivers: true, rates: [], cod: false, place: 'Camp, Pune', days } }, { reviewsOn: false });
  expect(await screen.findByRole('heading', { name: 'Mug' })).toBeInTheDocument();
  const form = screen.getByRole('button', { name: 'Check' }).closest('form')!;
  type(/^Country/, 'India', form);
  type(/^Postal code/, '411001', form);
  click('Check', form);
  expect(await screen.findByText(text)).toBeInTheDocument();
  expect(screen.getByText('Camp, Pune')).toBeInTheDocument();
});
