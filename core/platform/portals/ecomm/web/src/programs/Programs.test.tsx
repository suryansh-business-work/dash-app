import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { AMOUNT } from '../checks.ts';
import type { GiftCardView, LeftCart, Postcode } from '../api.ts';
import { address, buyer, choose, click, definition, dialog, M, open, page, pick, SHOP, type } from '../test/fixtures.tsx';
import { useMethods } from './Answers.tsx';
import { CartsPage } from './CartsPage.tsx';
import { CreditPage } from './CreditPage.tsx';
import { GiftCardsPage } from './GiftCardsPage.tsx';
import { PostcodesPage } from './PostcodesPage.tsx';
import { ReferralsPage } from './ReferralsPage.tsx';

vi.mock('react-chartjs-2', () => import('../test/charts.tsx'));

const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const refused = (fields: Record<string, string>) => ({ status: 422, body: { error: 'Look again.', fields } });
const AT = '2026-12-01T10:00:00Z';

describe('store credit', () => {
  const entry = { id: 'e1', customer: 'c1', customerName: 'Asha Rao', kind: 'given', amount: 50, balance: 80, order: null, note: 'Sorry', until: '2027-01-31', by: 'asha@acme.com', at: AT };
  const log = {
    items: [entry, { ...entry, id: 'e2', kind: 'odd', amount: -20, until: null, order: 'ORD-1001' }], total: 2, outstanding: 80, holders: 1, moved: { given: 50, refund: 10, used: -20 },
  };
  const GET = `GET ${SHOP}/credit`;
  const POST = `POST ${SHOP}/credit`;

  test('shows what customers hold and what moved', async () => {
    const api = mockApi({ [GET]: { ...log, holders: 2 } });
    open(<CreditPage title="Store credit" />, '/o/acme/store-credit', 'member');
    expect((await screen.findAllByRole('link', { name: 'Asha Rao' }))[0]).toHaveAttribute('href', '/o/acme/customers/c1');
    expect(screen.getByText('2 customers')).toBeInTheDocument();
    expect(screen.getByText('₹60.00')).toBeInTheDocument();
    expect(screen.getByText('odd')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Give or take credit' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Used' }));
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('status')).toBe('used'));
  });

  test('an admin gives and takes credit', async () => {
    const api = mockApi({ [GET]: log, [POST]: refused({ note: 'Not so long.' }), [`GET ${M('customers')}`]: page([buyer]) });
    open(<CreditPage title="Store credit" />, '/o/acme/store-credit');
    expect(await screen.findByText('1 customer')).toBeInTheDocument();
    click('Give or take credit');
    const box = await dialog();
    type(/^Amount/, 'x', box);
    click('Save the credit', box);
    expect(await within(box).findByText('Enter an amount such as 120 or 99.50.')).toBeInTheDocument();
    await pick(/Customer/, 'asha', 'Asha Rao', box);
    type(/^Amount/, '25.50', box);
    type(/^Last day/, '2027-01-31', box);
    click('Save the credit', box);
    expect(await within(box).findByText('Say why the credit changes.')).toBeInTheDocument();
    type(/^Why/, 'Sorry', box);
    click('Save the credit', box);
    expect(await within(box).findByText('Not so long.')).toBeInTheDocument();
    expect(api.to(POST)[0]!.body).toEqual({ customer: 'c1', amount: '25.50', take: false, note: 'Sorry', until: '2027-01-31' });
    api.set(POST, { customer: 'c1', credit: 0 });
    await choose('What to do', 'Take credit away', box);
    expect(within(box).queryByLabelText(/^Last day/)).not.toBeInTheDocument();
    type(/^Why/, 'A mistake', box);
    const before = api.to(GET).length;
    click('Save the credit', box);
    await gone();
    expect(api.to(POST)[1]!.body).toEqual({ customer: 'c1', amount: '25.50', take: true, note: 'A mistake' });
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(before));
  });
});

describe('gift cards', () => {
  const card = (change: Partial<GiftCardView> = {}): GiftCardView => ({
    id: 'g1', number: 'GIFT-1001', purchase: 'GIFT-1001', amount: 500, status: 'active', last4: 'WXYZ', design: 'd1', toName: 'Bela', toEmail: 'bela@example.com', message: 'Enjoy', fromName: 'Asha', fromEmail: 'asha@example.com',
    sendOn: '2026-12-24', until: '2027-12-01', method: 'card', events: [{ at: AT, by: 'shopper', text: 'Bought on the shop page' }], customer: null, customerName: null, createdAt: AT, designName: 'Cake', others: [], ...change,
  });
  const GET = `GET ${SHOP}/gift-cards`;
  const POST = `POST ${SHOP}/gift-cards`;
  const ONE = `${SHOP}/gift-cards/g1`;
  const show = (path = '/o/acme/gift-cards/g1', role: 'admin' | 'member' = 'admin') => open(<GiftCardsPage title="Gift cards" />, path, role);

  test('are listed, and given or sold by an admin', async () => {
    const plain = card({ id: 'g2', number: 'GIFT-1002', status: 'waiting', toName: '', fromName: '', until: null, last4: null });
    const api = mockApi({
      [GET]: { items: [card(), plain], total: 2, figures: { waiting: { count: 1, amount: 500 }, active: { count: 2, amount: 1000 } }, on: false }, [POST]: refused({ sendOn: 'Not in the past.' }),
      [`GET ${ONE}`]: card(), [`GET ${M('gift-designs')}`]: page([record({ name: 'Cake' }, { id: 'd1' })]),
    });
    show('/o/acme/gift-cards');
    expect(await screen.findByText('1 card')).toBeInTheDocument();
    expect(screen.getByText('2 cards')).toBeInTheDocument();
    expect(screen.getByText(/cannot buy gift cards now/)).toBeInTheDocument();
    expect(await screen.findByText('bela@example.com')).toBeInTheDocument();
    click('Give or sell gift cards');
    const box = await dialog();
    type(/^How many/, 'x', box);
    click('Make the gift cards', box);
    expect(await within(box).findByText('Enter a whole number.')).toBeInTheDocument();
    expect(within(box).getByText('Enter an amount such as 120 or 99.50.')).toBeInTheDocument();
    type(/^How many/, '2', box);
    type(/^Amount/, ' 250 ', box);
    expect(within(box).queryByLabelText('Payment reference')).not.toBeInTheDocument();
    click('Make the gift cards', box);
    expect(await within(box).findByText('Enter the email the code goes to.')).toBeInTheDocument();
    type(/^Email the code to/, 'bela@example.com', box);
    click('Make the gift cards', box);
    expect(await within(box).findByText('Not in the past.')).toBeInTheDocument();
    expect(api.to(POST)[0]!.body).toMatchObject({ card: { amount: '250', quantity: 2, design: null, sendOn: null }, method: '', reference: '' });
    api.set(POST, { cards: [] });
    expect(within(box).getByRole('button', { name: /^Delivery and design\s*Has errors/ })).toHaveAttribute('aria-expanded', 'true');
    await pick(/^Design/, 'cake', 'Cake', box);
    type(/^Send it on/, '2026-12-24', box);
    click('Payment', box);
    await choose('Paid by', 'Cash', box);
    type('Payment reference', 'TX1', box);
    click('Make the gift cards', box);
    expect(await screen.findByText(/go out on their day/)).toBeInTheDocument();
    expect(api.to(POST)[1]!.body).toMatchObject({ card: { design: 'd1', sendOn: '2026-12-24', toEmail: 'bela@example.com' }, method: 'cash', reference: 'TX1' });
    await gone();
    fireEvent.click(screen.getByText('GIFT-1001'));
    expect(address()).toBe('/o/acme/gift-cards/g1');
  });

  test('one that is given goes out at once', async () => {
    mockApi({ [GET]: { items: [], total: 0, figures: {}, on: true }, [POST]: { cards: [] } });
    show('/o/acme/gift-cards');
    fireEvent.click(await screen.findByRole('button', { name: 'Give or sell gift cards' }));
    const box = await dialog();
    type(/^Amount/, '250', box);
    type(/^Email the code to/, 'bela@example.com', box);
    click('Make the gift cards', box);
    expect(await screen.findByText(/are on their way/)).toBeInTheDocument();
    await gone();
  });

  test('a paid one gets its code, which can be sent again', async () => {
    const waiting = card({ status: 'waiting', last4: null, until: null, method: null, sendOn: null, designName: null, others: [{ id: 'g2', number: 'GIFT-1001-2', status: 'waiting' }] });
    const api = mockApi({ [`GET ${ONE}`]: waiting, [`POST ${ONE}/payment`]: card(), [`POST ${ONE}/send`]: card({ last4: 'ABCD' }) });
    show();
    expect(await screen.findByText('Not made yet')).toBeInTheDocument();
    expect(screen.getByText('For ever')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'GIFT-1001-2' })).toHaveAttribute('href', '/o/acme/gift-cards/g2');
    click('Record the payment');
    const pay = await dialog();
    type('Reference', 'TX9', pay);
    click('Record and send the codes', pay);
    await gone();
    expect(api.to(`POST ${ONE}/payment`)[0]!.body).toEqual({ method: 'cash', reference: 'TX9' });
    expect(screen.getByText('WXYZ')).toBeInTheDocument();
    expect(screen.getByText('Bought on the shop page')).toBeInTheDocument();
    await screen.findByRole('button', { name: 'Send the code again' });
    click('Send the code again');
    const send = await dialog();
    expect(within(send).getByLabelText(/^Email/)).toHaveValue('bela@example.com');
    click('Send a new code', send);
    await gone();
    expect(api.to(`POST ${ONE}/send`)[0]!.body).toEqual({ email: 'bela@example.com' });
    expect(screen.getByText('ABCD')).toBeInTheDocument();
  });

  test('one is cancelled, with its money back', async () => {
    const used = card({ status: 'cancelled', customer: 'c1', customerName: 'Bela', method: 'odd' });
    const api = mockApi({ [`GET ${ONE}`]: card(), [`POST ${ONE}/cancel`]: used });
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    const box = await dialog();
    type(/^Why/, 'Wrong amount', box);
    expect(within(box).queryByLabelText('Reference')).not.toBeInTheDocument();
    await choose('Money given back by', 'Cash', box);
    type('Reference', 'R1', box);
    click('Cancel the gift card', box);
    await gone();
    expect(api.to(`POST ${ONE}/cancel`)[0]!.body).toEqual({ note: 'Wrong amount', method: 'cash', reference: 'R1' });
    expect(screen.getByRole('link', { name: 'Bela' })).toHaveAttribute('href', '/o/acme/customers/c1');
    expect(screen.getByText('odd')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
  });

  test('cards are printed with their codes, once', async () => {
    const batch = { cards: [{ id: 'g5', number: 'GIFT-1005', amount: 250, code: 'ABCD-EFGH-JKLM-NPQR' }, { id: 'g6', number: 'GIFT-1005-2', amount: 250, code: 'RQPN-MLKJ-HGFE-DCBA' }], shop: 'Acme Store', days: 365, page: 'https://shop.example/p/acme/account/credit' };
    const api = mockApi({ [GET]: { items: [], total: 0, figures: { printed: { count: 2, amount: 500 } }, on: true }, [`${POST}/print`]: refused({ amount: 'Too much.' }) });
    show('/o/acme/gift-cards');
    fireEvent.click(await screen.findByRole('button', { name: 'Cards to print' }));
    click('Cancel', await dialog());
    await gone();
    click('Cards to print');
    const box = await dialog();
    click('Make the cards', box);
    expect(await within(box).findByText(AMOUNT)).toBeInTheDocument();
    type(/^Amount/, '250', box);
    type('How many', '2', box);
    type('Note', 'Market', box);
    click('Make the cards', box);
    expect(await within(box).findByText('Too much.')).toBeInTheDocument();
    api.set(`${POST}/print`, batch);
    click('Make the cards', box);
    const first = await screen.findByRole('group', { name: 'GIFT-1005' });
    expect(within(first).getByText('ABCD-EFGH-JKLM-NPQR')).toBeInTheDocument();
    expect(within(first).getByText(/redeem it at https:.* 365 days after/)).toBeInTheDocument();
    expect(api.to(`${POST}/print`).at(-1)!.body).toEqual({ amount: '250', quantity: 2, note: 'Market' });
    fireEvent.click(await screen.findByRole('button', { name: 'Close' }));
    click('Cancel', await screen.findByRole('dialog', { name: 'Are the cards printed?' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Are the cards printed?' })).not.toBeInTheDocument());
    expect(screen.getByText('RQPN-MLKJ-HGFE-DCBA')).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: 'Close' }));
    click('They are printed', await screen.findByRole('dialog', { name: 'Are the cards printed?' }));
    await gone();
    // A shop without a page, and cards that last for ever.
    api.set(`${POST}/print`, { ...batch, days: 0, page: null });
    click('Cards to print');
    type(/^Amount/, '250', await dialog());
    click('Make the cards');
    expect((await screen.findAllByText('Redeem it in the shop.')).length).toBe(2);
  });

  test('a card on paper is sold, and a bad print is cancelled together', async () => {
    const paper = card({ status: 'printed', toEmail: '', until: null, method: null, others: [{ id: 'g2', number: 'GIFT-1001-2', status: 'printed' }] });
    const api = mockApi({ [`GET ${ONE}`]: paper, [`POST ${ONE}/cancel`]: paper, [`POST ${ONE}/payment`]: { ...paper, status: 'active', others: [] } });
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    const stop = await dialog();
    type(/^Why/, 'Misprint', stop);
    fireEvent.click(within(stop).getByRole('switch', { name: /Also the others/ }));
    click('Cancel the gift card', stop);
    await gone();
    expect(api.to(`POST ${ONE}/cancel`)[0]!.body).toEqual({ note: 'Misprint', all: true });
    click('Sell the card');
    const sell = await dialog();
    expect(within(sell).getByText('The code on this card works from now on.')).toBeInTheDocument();
    click('It is paid', sell);
    await gone();
    await screen.findByRole('button', { name: 'Send the code again' });
    click('Send the code again');
    expect(within(await dialog()).getByText(/the one on paper stops working/)).toBeInTheDocument();
  });

  test('one that was given has no money to give back', async () => {
    mockApi({ [`GET ${ONE}`]: card({ status: 'scheduled', method: null }) });
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(within(await dialog()).queryByRole('combobox')).not.toBeInTheDocument();
  });

  test('a member only looks and records payments; what is not there says so', async () => {
    const api = mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'No such gift card.' } }, [GET]: { items: [], total: 0, figures: {}, on: true } });
    const first = show('/o/acme/gift-cards', 'member');
    expect(await screen.findByText('No gift cards here.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Give or sell gift cards' })).not.toBeInTheDocument();
    first.unmount();
    const second = show(undefined, 'member');
    expect(await screen.findByText('No such gift card.')).toBeInTheDocument();
    api.set(`GET ${ONE}`, card());
    click('Try again');
    expect(await screen.findByRole('heading', { name: 'GIFT-1001' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send the code again' })).not.toBeInTheDocument();
    second.unmount();
    show('/o/acme/gift-cards/g1/else');
    click('Back to the list');
    expect(address()).toBe('/o/acme/gift-cards');
  });
});

describe('friends', () => {
  const GET = `GET ${SHOP}/referrals`;
  const one = { id: 'r1', referrer: 'c1', referrerName: 'Asha Rao', friend: 'c2', friendName: 'Bela', status: 'rewarded', order: 'ORD-1002', value: 200, amount: 50, coupon: '', why: '', createdAt: AT, doneAt: AT };
  const report = {
    items: [one, { ...one, id: 'r2', friend: 'c3', friendName: 'Cara', status: 'rewarded', value: 0, amount: 0, coupon: 'THANKS', doneAt: null }], total: 2, friends: 4, bought: 1, refused: 0, conversion: 25, value: 200, given: 50, waiting: 3, rewarded: 1, codes: 9, idle: 8,
    months: [{ month: '2026-11', joined: 1, bought: 0, given: 0 }, { month: '2026-12', joined: 3, bought: 1, given: 50 }],
    top: [{ customer: 'c1', name: 'Asha Rao', friends: 4, rewarded: 1, value: 200, amount: 50 }], on: true,
  };

  test('the report shows who sends whom', async () => {
    mockApi({ [GET]: report });
    open(<ReferralsPage title="Referrals" />, '/o/acme/referrals');
    expect(await screen.findByText('25% of them')).toBeInTheDocument();
    expect(screen.getByText('8 sent nobody yet')).toBeInTheDocument();
    expect(await screen.findByText(JSON.stringify([['November 2026', 'December 2026'], [1, 3], [0, 1]]))).toBeInTheDocument();
    expect(await screen.findByText('THANKS')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Who sends the most friends' })).getByRole('link', { name: 'Asha Rao' })).toBeInTheDocument();
    expect(screen.queryByText(/get nothing for friends/)).not.toBeInTheDocument();
  });

  test('says when it is off', async () => {
    mockApi({ [GET]: { ...report, items: [], total: 0, top: [], on: false } });
    open(<ReferralsPage title="Referrals" />, '/o/acme/referrals');
    expect(await screen.findByText(/get nothing for friends/)).toBeInTheDocument();
    expect(screen.getByText('Nobody sent a friend yet.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Shop settings' })).toHaveAttribute('href', '/o/acme/settings');
  });
});

describe('carts left behind', () => {
  const GET = `GET ${SHOP}/carts`;
  const cart = (change: Partial<LeftCart> = {}): LeftCart => ({
    id: 'k1', email: 'asha@example.com', customer: 'c1', name: 'Asha Rao', lines: [{ title: 'Mug', quantity: 2, total: 200 }], value: 200, status: 'open', reminders: 0, remindedAt: null, order: null, touchedAt: AT, ...change,
  });
  const answer = { total: 4, open: 2, openValue: 400, recovered: 1, recoveredValue: 100, on: true, hours: 4, most: 1 };

  test('are listed and reminded of by hand', async () => {
    const api = mockApi({
      [GET]: { ...answer, items: [cart(), cart({ id: 'k2', email: 'guest@example.com', customer: null, name: '', status: 'reminded', remindedAt: AT, reminders: 2 }), cart({ id: 'k3', email: 'b@example.com', name: '', status: 'ordered', order: 'ORD-1', reminders: 1, remindedAt: AT })] },
      [`POST ${SHOP}/carts/k1/remind`]: { status: 409, body: { error: 'This cart was reminded of in the last 24 hours.' } },
    });
    open(<CartsPage title="Carts left behind" />, '/o/acme/carts');
    expect(await screen.findByText('One email goes out after 4 hours')).toBeInTheDocument();
    expect(await screen.findByText(/\(2 times\)$/)).toBeInTheDocument();
    expect(await screen.findByRole('link', { name: 'b@example.com' })).toHaveAttribute('href', '/o/acme/customers/c1');
    expect(screen.getByText('guest@example.com')).toBeInTheDocument();
    expect(screen.getAllByText('2 x Mug')).toHaveLength(3);
    expect(screen.queryByRole('button', { name: 'Send a reminder to b@example.com' })).not.toBeInTheDocument();
    click('Send a reminder to asha@example.com');
    expect(await screen.findByText(/in the last 24 hours/)).toBeInTheDocument();
    expect(api.to(GET)).toHaveLength(1);
    api.set(`POST ${SHOP}/carts/k1/remind`, cart({ status: 'reminded' }));
    click('Send a reminder to asha@example.com');
    await waitFor(() => expect(api.to(GET)).toHaveLength(2));
  });

  test.each([[0, 1, 'Reminders go out only by hand'], [1, 1, 'One email goes out after 1 hour'], [1, 3, 'Up to 3 emails go out, the first after 1 hour']])('a shop that waits %i hours for %i reminders and keeps none now', async (hours, most, text) => {
    mockApi({ [GET]: { ...answer, items: [], total: 0, on: false, hours, most } });
    open(<CartsPage title="Carts left behind" />, '/o/acme/carts');
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(screen.getByText(/keeps no carts now/)).toBeInTheDocument();
  });
});

describe('postal codes', () => {
  const GET = `GET ${SHOP}/postcodes`;
  const POST = `POST ${SHOP}/postcodes`;
  const place = (change: Partial<Postcode> = {}): Postcode => ({ id: 'p1', code: '411001', area: 'Camp', city: 'Pune', region: 'MH', days: 2, cod: true, active: true, updatedAt: AT, updatedBy: 'asha@acme.com', ...change });
  const answer = { items: [place(), place({ id: 'p2', code: '411002', days: 0, active: false })], total: 2, only: true, cities: [{ city: 'Pune', count: 2 }, { city: '', count: 1 }] };
  const show = (role: 'admin' | 'member' = 'admin') => open(<PostcodesPage title="Postal codes" />, '/o/acme/postcodes', role);

  test('a member only reads the list', async () => {
    mockApi({ [GET]: { ...answer, only: false, cities: [] } });
    show('member');
    fireEvent.click(await screen.findByText('411001'));
    expect(screen.getByText(/also delivers to postal codes that are not listed/)).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add postal codes' })).not.toBeInTheDocument();
  });

  test('are added many at once, and one is changed', async () => {
    const api = mockApi({ [GET]: answer, [POST]: refused({ 'list.1.code': 'Enter a postal code.' }) });
    show();
    expect(await screen.findByText('Pune: 2 · No city: 1')).toBeInTheDocument();
    click('Add postal codes');
    const box = await dialog();
    type('Days until it arrives', 'x', box);
    click('Save', box);
    expect(await within(box).findByText('Enter a whole number.')).toBeInTheDocument();
    type('Days until it arrives', '3', box);
    click('Save', box);
    expect(await within(box).findByText('Enter at least one postal code.')).toBeInTheDocument();
    type(/^Postal codes/, '411003\n?', box);
    type('City', 'Pune', box);
    fireEvent.click(within(box).getByLabelText('People may pay when it arrives'));
    click('Save', box);
    expect(await within(box).findByText('Line 2: Enter a postal code.')).toBeInTheDocument();
    expect(api.to(POST)[0]!.body).toEqual({ list: ['411003', '?'].map((code) => ({ code, area: '', city: 'Pune', region: '', days: 3, cod: false, active: true })) });
    api.set(POST, refused({ code: 'Enter a postal code.', area: 'Too long.' }));
    click('Save', box);
    expect(await within(box).findByText('Too long.')).toBeInTheDocument();
    api.set(POST, { added: 1, changed: 1 });
    click('Save', box);
    expect(await screen.findByText('1 added, 1 changed.')).toBeInTheDocument();
    await gone();

    fireEvent.click(screen.getByText('411001'));
    const change = await dialog();
    expect(within(change).getByRole('heading', { level: 2 })).toHaveTextContent('Change 411001');
    expect(within(change).queryByLabelText(/^Postal codes/)).not.toBeInTheDocument();
    fireEvent.click(within(change).getByLabelText('The shop delivers there'));
    click('Save', change);
    await gone();
    expect(api.to(POST).at(-1)!.body).toEqual({ list: [{ code: '411001', area: 'Camp', city: 'Pune', region: 'MH', days: 2, cod: true, active: false }] });
  });

  test('come from a file; rows that are wrong are named', async () => {
    const IMPORT = `POST ${SHOP}/postcodes/import`;
    const api = mockApi({ [GET]: answer, [IMPORT]: refused({ csv: 'Name a column Postal code.' }) });
    show();
    await screen.findByText('411001');
    click('Import a file');
    const box = await dialog();
    const file = within(box).getByLabelText('CSV file');
    fireEvent.change(file, { target: { files: [] } });
    fireEvent.change(file, { target: { files: [new File(['Postal code\n1'], 'codes.csv')] } });
    await waitFor(() => expect(within(box).getByLabelText('Or paste the rows')).toHaveValue('Postal code\n1'));
    click('Import', box);
    expect(await within(box).findByText('Name a column Postal code.')).toBeInTheDocument();
    api.set(IMPORT, { added: 1, changed: 0, problems: [{ row: 3, code: '?', problem: 'Enter a postal code.' }, { row: 4, code: '', problem: 'Enter a postal code.' }] });
    type('Or paste the rows', 'Postal code\n411009\n?\n', box);
    click('Import', box);
    expect(await within(box).findByText('Row 3, ?: Enter a postal code.')).toBeInTheDocument();
    expect(within(box).getByText('Row 4, no code: Enter a postal code.')).toBeInTheDocument();
    // The button below the form, not the one in the drawer's corner.
    fireEvent.click(within(box).getAllByRole('button', { name: 'Close' }).at(-1)!);
    await gone();
    expect(api.to(IMPORT)).toHaveLength(2);
    api.set(IMPORT, { added: 1, changed: 0, problems: [] });
    click('Import a file');
    const empty = await dialog();
    click('Import', empty);
    expect(await within(empty).findByText('Choose a file or paste the rows.')).toBeInTheDocument();
    type('Or paste the rows', 'Postal code\n411010', empty);
    click('Import', empty);
    await gone();
  });

  test('are suggested by the AI, and a person picks', async () => {
    const SUGGEST = `POST ${SHOP}/postcodes/suggest`;
    const spot = (code: string, known: boolean) => ({ code, area: '', city: 'Pune', region: 'MH', days: 0, cod: true, active: true, known });
    const api = mockApi({ [GET]: answer, [SUGGEST]: { items: [spot('411001', true), spot('411006', false), spot('411007', false)] }, [POST]: { added: 1, changed: 0 } });
    show();
    await screen.findByText('411001');
    const ask = async () => {
      click('Suggest with AI');
      const box = await dialog();
      type(/^City or area/, 'Pune, India', box);
      click('Suggest', box);
      await within(box).findByText(/The AI can be wrong/);
      return box;
    };
    const box = await ask();
    expect(api.to(SUGGEST)[0]!.body).toEqual({ place: 'Pune, India' });
    expect(within(box).getByLabelText('411001, Pune (in the list)')).toBeDisabled();
    const six = within(box).getByLabelText('411006, Pune');
    fireEvent.click(within(box).getByLabelText('411007, Pune'));
    fireEvent.click(six);
    fireEvent.click(six);
    click('Add the ticked ones', box);
    await gone();
    expect(api.to(POST)[0]!.body).toEqual({ list: [{ code: '411006', area: '', city: 'Pune', region: 'MH', days: 0, cod: true, active: true }] });
    // None of them is right: nothing is sent.
    const again = await ask();
    for (const name of ['411006, Pune', '411007, Pune']) fireEvent.click(within(again).getByLabelText(name));
    click('Add the ticked ones', again);
    await gone();
    expect(api.to(POST)).toHaveLength(1);
  });

  test('are deleted once somebody is sure', async () => {
    const DELETE = `POST ${SHOP}/postcodes/delete`;
    const api = mockApi({ [GET]: answer, [DELETE]: { status: 500, body: { error: 'Broken.' } } });
    show();
    await screen.findByText('411001');
    const remove = async (button: string) => {
      if (!(screen.getByRole('checkbox', { name: 'Select 411001' }) as HTMLInputElement).checked) fireEvent.click(screen.getByRole('checkbox', { name: 'Select 411001' }));
      click('Delete');
      click(button, await dialog());
      await gone();
    };
    await remove('Cancel');
    expect(api.to(DELETE)).toHaveLength(0);
    await remove('Delete');
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    const before = api.to(GET).length;
    api.set(DELETE, { deleted: 1 });
    await remove('Delete');
    expect(api.to(DELETE).at(-1)!.body).toEqual({ codes: ['411001'] });
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(before));
  });
});

test('store credit is a way to pay even where the list does not name it', () => {
  function Ways() {
    return <>{[true, false].map((credit) => <p key={String(credit)}>{useMethods(credit).options.map((o) => o.label).join(', ')}</p>)}</>;
  }
  const optionLists = definition.optionLists!.map((l) => (l.id === 'payment-methods' ? { ...l, options: [{ value: 'cash', label: 'Cash' }] } : l));
  renderPage(<Ways />, { definition: { ...definition, optionLists } });
  expect(screen.getByText('Cash, Store credit')).toBeInTheDocument();
  expect(screen.getByText('Cash')).toBeInTheDocument();
});
