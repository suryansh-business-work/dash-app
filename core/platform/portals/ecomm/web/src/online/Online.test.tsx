import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { address, click, dialog, open, SHOP, tried } from '../test/fixtures.tsx';
import { OnlinePage } from './OnlinePage.tsx';

const GET = `GET ${SHOP}/online`;
const ONE = `${SHOP}/online/t1`;
const show = (path = '/o/acme/online/t1', role: 'admin' | 'member' = 'admin') => open(<OnlinePage title="Online payments" />, path, role);
const failed = tried({ kind: 'refund', status: 'failed', refund: 'rf_1', error: 'The balance is too low.', canRetry: true, return: 'r1', endsAt: null, method: '' });

test('lists every try and refund, and opens one', async () => {
  const rows = [tried(), tried({ id: 't2', status: 'open', payment: null, canAsk: true }), { ...failed, id: 't3' }];
  const api = mockApi({ [GET]: { items: rows, total: 3, open: 1, review: 0, refundFailed: 1, on: false }, [`GET ${ONE}`]: tried() });
  show('/o/acme/online');
  expect(await screen.findByText(/Shoppers cannot pay online now/)).toBeInTheDocument();
  expect(await screen.findByText('rf_1')).toBeInTheDocument();
  expect(screen.getByText('Being paid')).toBeInTheDocument();
  expect(screen.getAllByRole('link', { name: 'ORD-1001' })[0]).toHaveAttribute('href', '/o/acme/orders/o1');
  fireEvent.click(screen.getByRole('tab', { name: 'Failed refunds' }));
  await waitFor(() => expect(api.to(GET).at(-1)!.query.get('status')).toBe('refund-failed'));
  fireEvent.click((await screen.findAllByText('pay_1'))[0]!);
  expect(await screen.findByRole('heading', { name: 'Payment for ORD-1001' })).toBeInTheDocument();
  expect(address()).toBe('/o/acme/online/t1');
});

test('shows what happened, and asks the gateway again', async () => {
  const waiting = tried({ status: 'open', payment: null, canAsk: true, back: 0 });
  const api = mockApi({ [`GET ${ONE}`]: waiting, [`POST ${ONE}/check`]: { status: 409, body: { error: 'The gateway has said its last word about this.' } } });
  show();
  expect(await screen.findByText('The shopper got the page')).toBeInTheDocument();
  expect(screen.queryByText('Given back of it')).not.toBeInTheDocument();
  click('Ask the gateway now');
  expect(await screen.findByText('The gateway has said its last word about this.')).toBeInTheDocument();
  api.set(`POST ${ONE}/check`, waiting);
  click('Ask the gateway now');
  expect(await screen.findByText(/The gateway was asked/)).toBeInTheDocument();
  api.set(`GET ${ONE}`, tried({ back: 50 }));
  click('Reload');
  expect(await screen.findByText('Given back of it')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Ask the gateway now' })).not.toBeInTheDocument();
});

test('money that does not fit waits for somebody', async () => {
  mockApi({ [`GET ${ONE}`]: tried({ status: 'review' }) });
  show();
  expect(await screen.findByText(/does not fit this order/)).toBeInTheDocument();
});

test('an admin sends a failed refund again once they are sure', async () => {
  const RETRY = `POST ${ONE}/retry`;
  const api = mockApi({ [`GET ${ONE}`]: failed, [RETRY]: { ...failed, status: 'waiting', error: '', canRetry: false } });
  show();
  expect(await screen.findByText('The balance is too low.')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Open the return' })).toHaveAttribute('href', '/o/acme/returns/r1');
  for (const [answer, calls] of [['Cancel', 0], ['Send it again', 1]] as const) {
    click('Send it again');
    const box = await dialog();
    expect(within(box).getByText(/₹190.00 goes back to Asha Rao/)).toBeInTheDocument();
    click(answer, box);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(RETRY)).toHaveLength(calls));
  }
  expect(await screen.findByText('Waits for the gateway')).toBeInTheDocument();
});

test('a member cannot send it again', async () => {
  mockApi({ [`GET ${ONE}`]: failed });
  show(undefined, 'member');
  expect(await screen.findByText(/The money did not go back/)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Send it again' })).not.toBeInTheDocument();
});

test('one that does not load can be tried again, and a wrong address leads back', async () => {
  const api = mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'This payment is not here.' } }, [GET]: { items: [], total: 0, open: 0, review: 0, refundFailed: 0, on: true } });
  const { unmount } = show();
  expect(await screen.findByText('This payment is not here.')).toBeInTheDocument();
  api.set(`GET ${ONE}`, tried());
  click('Try again');
  expect(await screen.findByRole('heading', { name: 'Payment for ORD-1001' })).toBeInTheDocument();
  unmount();
  show('/o/acme/online/t1/more');
  click('Back to the list');
  expect(await screen.findByText('No online payments here.')).toBeInTheDocument();
  expect(screen.queryByText(/Shoppers cannot pay online now/)).not.toBeInTheDocument();
});
