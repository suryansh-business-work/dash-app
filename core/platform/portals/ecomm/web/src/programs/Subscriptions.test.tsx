import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { choose, click, dialog, home, open, settings, SHOP, type } from '../test/fixtures.tsx';
import { SubscriptionsPage, type Subscribed } from './SubscriptionsPage.tsx';

const AT = '2026-12-01T10:00:00Z';
const GET = `GET ${SHOP}/subscriptions`;
const ONE = `${SHOP}/subscriptions/s1`;
const one = (change: Partial<Subscribed> = {}): Subscribed => ({
  id: 's1', product: 'p1', variant: 'v1', title: 'Coffee (250 g)', quantity: 2, weeks: 4, percent: 10, how: 'delivery', status: 'active', name: 'Asha Rao', phone: '98765', delivery: home,
  nextAt: '2026-12-29T10:00:00Z', lastAt: AT, order: 'ORD-1001', runs: 3, events: [{ at: AT, kind: 'placed', text: 'ORD-1001 was placed', note: '', by: 'system' }], createdAt: AT, customer: 'c1', email: 'asha@acme.com', failures: 0, ...change,
});
const show = (path = '/o/acme/subscriptions/s1') => open(<SubscriptionsPage title="Subscriptions" />, path);

test('lists them with what is due, and opens one', async () => {
  const rows = [one(), one({ id: 's2', status: 'paused', nextAt: null, how: 'remind', weeks: 1 }), one({ id: 's3', failures: 2 })];
  const api = mockApi({ [GET]: { items: rows, total: 3, active: 2, paused: 1, failing: 1, soon: 1, on: false }, [`GET ${ONE}`]: one(), [`GET ${SHOP}/settings`]: settings() });
  show('/o/acme/subscriptions');
  expect(await screen.findByText(/Shoppers cannot subscribe now/)).toBeInTheDocument();
  expect(await screen.findByText('Every week')).toBeInTheDocument();
  expect(screen.getByText('Reminded by email')).toBeInTheDocument();
  expect(screen.getAllByText('Could not be ordered').length).toBeGreaterThan(2);
  fireEvent.click(screen.getByRole('tab', { name: 'Paused' }));
  await waitFor(() => expect(api.to(GET).at(-1)!.query.get('status')).toBe('paused'));
  fireEvent.click((await screen.findAllByText('2 x Coffee (250 g)'))[0]!);
  expect(await screen.findByRole('heading', { name: '2 x Coffee (250 g)' })).toBeInTheDocument();
});

test('one is skipped, paused, let go on, changed and cancelled', async () => {
  const api = mockApi({ [GET]: {}, [`GET ${ONE}`]: one(), [`POST ${ONE}`]: one({ nextAt: '2027-01-26T10:00:00Z' }), [`GET ${SHOP}/settings`]: settings({ maxPerLine: 5 }) });
  show();
  const sent = () => api.to(`POST ${ONE}`).at(-1)!.body;
  fireEvent.click(await screen.findByRole('button', { name: 'Skip the next one' }));
  expect(await screen.findByText('The next one was skipped.')).toBeInTheDocument();
  expect(sent()).toEqual({ what: 'skip' });
  expect(screen.getByText('ORD-1001 was placed')).toBeInTheDocument();
  api.set(`POST ${ONE}`, one({ status: 'paused', nextAt: null }));
  click('Pause');
  expect(await screen.findByRole('button', { name: 'Let it go on' })).toBeInTheDocument();
  expect(sent()).toEqual({ what: 'pause' });
  expect(screen.getByText('None')).toBeInTheDocument();
  api.set(`POST ${ONE}`, one());
  click('Let it go on');
  expect(await screen.findByRole('button', { name: 'Pause' })).toBeInTheDocument();

  fireEvent.click(await screen.findByRole('button', { name: 'Change' }));
  let box = await dialog();
  expect(within(box).queryByLabelText(/^Contact name/)).not.toBeInTheDocument();
  type(/^How many/, '9', box);
  type(/^Contact phone/, '', box);
  click('Save', box);
  expect(await within(box).findByText('Choose 1 to 5.')).toBeInTheDocument();
  expect(within(box).getByText('Fill this in.')).toBeInTheDocument();
  type(/^How many/, '3', box);
  type(/^Contact phone/, '123', box);
  await choose(/^How often/, 'Every 8 weeks', box);
  await choose(/^What happens then/, /An email says/, box);
  api.set(`POST ${ONE}`, { status: 422, body: { error: 'Look again.', fields: { phone: 'Enter a phone number.' } } });
  click('Save', box);
  expect(await within(box).findByText('Enter a phone number.')).toBeInTheDocument();
  api.set(`POST ${ONE}`, one({ weeks: 8 }));
  type(/^Contact phone/, '1234', box);
  await waitFor(() => expect(within(box).getByRole('button', { name: 'Save' })).toBeEnabled());
  click('Save', box);
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(sent()).toMatchObject({ quantity: 3, weeks: 8, how: 'remind', phone: '1234', delivery: { city: 'Pune' } });
  expect(sent()).not.toHaveProperty('name');
  expect(screen.getByText('Every 8 weeks')).toBeInTheDocument();

  const before = api.to(`POST ${ONE}`).length;
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  box = await dialog();
  click('Cancel', box);
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(api.to(`POST ${ONE}`)).toHaveLength(before);
  api.set(`POST ${ONE}`, one({ status: 'cancelled', nextAt: null }));
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
  click('Cancel the subscription', await dialog());
  expect(await screen.findByText('Cancelled')).toBeInTheDocument();
  expect(sent()).toEqual({ what: 'cancel' });
  expect(screen.queryByRole('button', { name: 'Change' })).not.toBeInTheDocument();
});

test('one without an order yet, one that is missing, and a wrong address', async () => {
  mockApi({ [GET]: { items: [], total: 0, active: 0, paused: 0, failing: 0, soon: 0, on: true }, [`GET ${ONE}`]: one({ order: null, lastAt: null, runs: 0, failures: 1 }), [`GET ${SHOP}/subscriptions/odd`]: { status: 404, body: { error: 'There is no such subscription.' } }, [`GET ${SHOP}/settings`]: { status: 500, body: { error: 'Broken.' } } });
  const { unmount } = show();
  expect(await screen.findByText('Failed in a row')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Change' })).not.toBeInTheDocument();
  unmount();
  const second = show('/o/acme/subscriptions/odd');
  expect(await screen.findByText('There is no such subscription.')).toBeInTheDocument();
  second.unmount();
  show('/o/acme/subscriptions/s1/more');
  fireEvent.click(await screen.findByRole('button', { name: /back/i }));
  expect(await screen.findByText('No subscriptions here.')).toBeInTheDocument();
});
