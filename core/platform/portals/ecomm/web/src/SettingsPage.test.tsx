import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { SettingsPage } from './SettingsPage.tsx';
import { choose, click, dialog, open, settings, SHOP, type } from './test/fixtures.tsx';

const GET = `GET ${SHOP}/settings`;
const PUT = `PUT ${SHOP}/settings`;
const show = (role: 'admin' | 'member' = 'admin') => open(<SettingsPage title="Shop settings" />, '/o/acme/settings', role);

test('an admin changes the settings; hidden ones stay as they are', async () => {
  const api = mockApi({ [GET]: settings(), [PUT]: settings({ version: 5, shopName: 'Acme Store' }) });
  show();
  fireEvent.change(await screen.findByLabelText('Shop name'), { target: { value: 'Acme Store' } });
  expect(screen.queryByLabelText(/One point is worth/)).not.toBeInTheDocument();
  fireEvent.click(screen.getByLabelText('Round totals to whole units'));
  fireEvent.click(screen.getByLabelText('A photo'));
  fireEvent.click(screen.getByLabelText('A description'));
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({ version: 4, shopName: 'Acme Store', roundTotal: true, lowStockAt: 5, minOrder: '0', publishNeeds: ['category', 'description'], loyaltyOn: false });
  expect(api.to(PUT)[0]!.body).not.toHaveProperty('pointValue');
  expect(await screen.findByText('The settings were saved.')).toBeInTheDocument();
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)[1]!.body).toMatchObject({ version: 5 }));
});

test('the picture that is shown with a link to the shop', async () => {
  const api = mockApi({ [GET]: settings({ pageOn: true, sharePicture: 'f1' }), [PUT]: settings({ version: 5, pageOn: true }) });
  const { unmount } = show();
  const field = await screen.findByRole('group', { name: 'Picture with a link to the shop' });
  expect(field.querySelector('img')).toHaveAttribute('src', `${SHOP}/pictures/f1`);
  type('Title in search engines and messengers', 'Acme, made by hand');
  click(/^Remove: Picture/, field);
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({ seoTitle: 'Acme, made by hand', sharePicture: '' });
  unmount();
  show('member');
  expect(await screen.findByLabelText('Title in search engines and messengers')).toBeDisabled();
  expect(screen.queryByRole('group', { name: 'Picture with a link to the shop' })).not.toBeInTheDocument();
});

test('wrong numbers are named before anything is sent, and the server has the last word', async () => {
  const api = mockApi({ [GET]: settings({ loyaltyOn: true }), [PUT]: { status: 422, body: { error: 'Look again.', fields: { email: 'Enter a full email address.' } } } });
  show();
  fireEvent.change(await screen.findByLabelText('One point is worth (₹)'), { target: { value: 'x' } });
  type('Days to return after delivery', '1.5');
  click('Save the settings');
  expect(await screen.findByText('Enter a number such as 120 or 99.50.')).toBeInTheDocument();
  expect(screen.getByText('Enter a whole number.')).toBeInTheDocument();
  expect(api.to(PUT)).toHaveLength(0);
  type('One point is worth (₹)', '0.5');
  type('Days to return after delivery', '7');
  click('Save the settings');
  expect(await screen.findByText('Enter a full email address.')).toBeInTheDocument();
  expect(api.to(PUT)[0]!.body).toMatchObject({ pointValue: '0.5', returnDays: 7 });
  api.set(PUT, () => { throw new TypeError('No network.'); });
  click('Save the settings');
  expect(await screen.findByText('No network.')).toBeInTheDocument();
});

test('opens the shop page and says how shoppers pay', async () => {
  const start = settings({ socialLinks: ['https://social.example/acme'], codBlocked: ['19', '744'] });
  const api = mockApi({ [GET]: start, [PUT]: settings({ version: 5, pageOn: true }) });
  show();
  expect(await screen.findByLabelText('No pay on delivery at postal codes starting with')).toHaveValue('19\n744');
  expect(screen.queryByLabelText('Social links')).not.toBeInTheDocument();
  expect(screen.queryByRole('link', { name: /\/p\/acme/ })).not.toBeInTheDocument();
  fireEvent.click(screen.getByLabelText('Let shoppers open the shop page'));
  expect(screen.getByRole('link', { name: /\/p\/acme/ })).toHaveAttribute('href', '/p/acme');
  expect(screen.getByLabelText('Social links')).toHaveValue('https://social.example/acme');
  type('Social links', ' https://social.example/shop \n\nhttps://video.example/acme');
  type('No pay on delivery at postal codes starting with', '');
  type('Charge for paying on delivery (₹)', '25');
  fireEvent.click(screen.getByLabelText('Shoppers may order first and pay afterwards'));
  type('How to pay', 'Account 1234');
  type('Days an unpaid order waits', '3');
  fireEvent.click(screen.getByLabelText('Email customers about their orders, returns and refunds'));
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({
    pageOn: true, socialLinks: ['https://social.example/shop', 'https://video.example/acme'], codBlocked: [], codFee: '25', codOn: true, payLaterOn: true, payNote: 'Account 1234', holdDays: 3, customerEmails: true, shoppersCancel: true,
  });
});

test('paying online and the code for paying at the door', async () => {
  const api = mockApi({ [GET]: settings(), [PUT]: settings({ version: 5 }) });
  show();
  fireEvent.click(await screen.findByLabelText('Shoppers may pay online'));
  type('Minutes an order waits for the payment', '45');
  await choose('Refunds of online payments', /when an order is cancelled/);
  await choose('Confirm the phone number first', 'With a code by SMS');
  type('Country code of phone numbers', '44');
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({ onlineOn: true, onlineMinutes: 45, onlineRefunds: 'auto', codCode: 'sms', phoneCountry: '44' });
});

test('carts: more reminders need the hours between them, and the note its times', async () => {
  const api = mockApi({ [GET]: settings(), [PUT]: settings({ version: 5 }) });
  show();
  fireEvent.click(await screen.findByLabelText('Keep the carts of shoppers who gave their email'));
  expect(screen.queryByLabelText('Hours until the next reminder')).not.toBeInTheDocument();
  type('Most reminders for one cart', '3');
  type('Hours until the next reminder', '48');
  fireEvent.click(screen.getByLabelText('Remind shoppers of their cart while they look around'));
  type('Minutes until the note shows', '5');
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({ cartsOn: true, cartMost: 3, cartAgainHours: 48, cartNudgeOn: true, cartNudgeMinutes: 5, cartNudgeSeconds: 8 });
});

test('subscriptions: how often is a list of whole numbers', async () => {
  const api = mockApi({ [GET]: settings(), [PUT]: settings({ version: 5 }) });
  show();
  fireEvent.click(await screen.findByLabelText('Shoppers may get a product again every few weeks'));
  expect(screen.getByLabelText('How often it can come (weeks)')).toHaveValue('2, 4, 8');
  type('How often it can come (weeks)', '2, often');
  click('Save the settings');
  expect(await screen.findByText('Enter whole numbers, such as 2, 4, 8.')).toBeInTheDocument();
  type('How often it can come (weeks)', '1 4,12');
  type('Subscribers pay less (%)', '15');
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({ subscriptionsOn: true, subscriptionWeeks: [1, 4, 12], subscriptionPercent: 15 });
});

test('booking couriers needs a usual box', async () => {
  const api = mockApi({ [GET]: settings(), [PUT]: settings({ version: 5, shippingOn: true }) });
  show();
  fireEvent.click(await screen.findByLabelText('Book couriers from the order page'));
  type('Weight of a product without its own (g)', '750');
  type('Pickup address', 'Main');
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({ shippingOn: true, parcelWeight: 750, parcelLength: 20, pickupName: 'Main', pickupPostcode: '' });
});

test('a member only reads them', async () => {
  mockApi({ [GET]: settings() });
  show('member');
  expect(await screen.findByText(/Only owners and admins/)).toBeInTheDocument();
  expect(screen.getByLabelText('Shop name')).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Save the settings' })).not.toBeInTheDocument();
});

test('what keeps customers shows what belongs together', async () => {
  const api = mockApi({ [GET]: settings(), [PUT]: { status: 422, body: { error: 'Look again.', fields: { accountsOn: 'Turn the shop page on first.' } } } });
  show();
  fireEvent.click(await screen.findByLabelText('Shoppers may buy gift cards'));
  expect(screen.getByLabelText('How to pay')).toBeInTheDocument();
  type('Amounts to choose from (₹)', '500\nmany');
  click('Save the settings');
  expect(await screen.findByText('Enter one amount per line, such as 500.')).toBeInTheDocument();
  expect(api.to(PUT)).toHaveLength(0);
  type('Amounts to choose from (₹)', ' 250 \n500.50');
  fireEvent.click(screen.getByLabelText('Customers get something when a friend they sent buys'));
  expect(screen.getByLabelText('Store credit for a friend (₹)')).toHaveValue('100');
  await choose('They get', 'A coupon');
  expect(screen.queryByLabelText('Store credit for a friend (₹)')).not.toBeInTheDocument();
  type('Coupon code for a friend', 'THANKS');
  click('Save the settings');
  expect(await screen.findByText('Turn the shop page on first.')).toBeInTheDocument();
  expect(api.to(PUT)[0]!.body).toMatchObject({ giftAmounts: ['250', '500.50'], giftMax: '10000', referralReward: 'coupon', referralCoupon: 'THANKS', creditDays: 0 });
  expect(api.to(PUT)[0]!.body).not.toHaveProperty('referralAmount');
});

test('test orders are deleted once somebody is sure', async () => {
  const CLEAR = `POST ${SHOP}/test-orders/delete`;
  const api = mockApi({ [GET]: settings(), [CLEAR]: { deleted: 2 } });
  show();
  for (const [answer, calls] of [['Cancel', 0], ['Delete', 1]] as const) {
    fireEvent.click(await screen.findByRole('button', { name: 'Delete the test orders' }));
    const box = await dialog();
    expect(within(box).getByText(/Real orders stay/)).toBeInTheDocument();
    click(answer, box);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(CLEAR)).toHaveLength(calls);
  }
  expect(await screen.findByText('The test orders were deleted.')).toBeInTheDocument();
});

test('the deals page has the steps of the shop, or none', async () => {
  const api = mockApi({ [GET]: settings({ pageOn: true }), [PUT]: settings({ version: 5, pageOn: true, dealSteps: [] }) });
  show();
  expect(await screen.findByLabelText('Tabs of the deals page (% off)')).toHaveValue('10, 20, 30');
  expect(screen.getByRole('link', { name: 'its sitemap' })).toHaveAttribute('href', expect.stringMatching(/^\/p\/[a-z]+\/sitemap\.xml$/));
  type('Tabs of the deals page (% off)', '');
  click('Save the settings');
  await waitFor(() => expect(api.to(PUT)).toHaveLength(1));
  expect(api.to(PUT)[0]!.body).toMatchObject({ dealSteps: [] });
});
