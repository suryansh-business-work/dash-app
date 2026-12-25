import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import { against, Dashboard } from './Dashboard.tsx';
import { click, dashboard, open, SHOP } from './test/fixtures.tsx';

vi.mock('react-chartjs-2', () => import('./test/charts.tsx'));

const ROUTE = `GET ${SHOP}/dashboard`;

test('shows how the shop does, what waits and what sells', async () => {
  const api = mockApi({ [ROUTE]: dashboard() });
  open(<Dashboard title="Overview" />, '/o/acme');
  expect(await screen.findByText('₹1,200.00', { selector: 'p' })).toBeInTheDocument();
  expect(screen.getByText('20% more than the 30 days before')).toBeInTheDocument();
  expect(screen.getByText('50% less than the 30 days before')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Orders to pack' })).toHaveAttribute('href', '/o/acme/orders?selectedtab=pack');
  expect(screen.getByRole('link', { name: 'Variants running low' })).toHaveAttribute('href', '/o/acme/stock?selectedtab=low');
  expect(screen.getByRole('link', { name: 'Deliveries that failed' })).toHaveAttribute('href', '/o/acme/shipping?selectedtab=delivery');
  expect(screen.queryByText('Orders to send')).not.toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Cotton shirt' })).toHaveAttribute('href', '/o/acme/products/p1');
  expect(screen.getByRole('link', { name: 'Cotton shirt (M)' })).toBeInTheDocument();
  expect(screen.queryByText(/shop is closed/)).not.toBeInTheDocument();
  expect(api.to(ROUTE)[0]!.query.get('days')).toBe('30');

  // The sales by channel as a table, in the shop's currency.
  fireEvent.click(screen.getAllByRole('button', { name: 'Table' }).at(-1)!);
  expect(await screen.findByRole('cell', { name: '₹1,200.00' })).toBeInTheDocument();

  click('7 days');
  await vi.waitFor(() => expect(api.to(ROUTE).at(-1)!.query.get('days')).toBe('7'));
  // Pressing the chosen period again keeps it.
  click('7 days');
  expect(screen.getByRole('button', { name: '7 days' })).toHaveAttribute('aria-pressed', 'true');
});

test('a new, closed shop shows that nothing is there yet', async () => {
  const none = { pack: 0, ship: 0, deliver: 0, unpaid: 0, owed: 0, returns: 0, reviews: 0, out: 0, low: 0, expiring: 0, booking: 0, pickup: 0, delivery: 0, back: 0 };
  mockApi({ [ROUTE]: dashboard({ open: false, todo: none, topProducts: [], lowStock: [], byChannel: [], byStatus: [] }) });
  open(<Dashboard title="Overview" />, '/o/acme');
  expect(await screen.findByText(/shop is closed/)).toBeInTheDocument();
  expect(screen.getByText('All done. Nothing waits for you.')).toBeInTheDocument();
  expect(screen.getByText('No sales in these days.')).toBeInTheDocument();
  expect(screen.getByText('Every product has enough stock.')).toBeInTheDocument();
});

test('a dashboard that does not load can be tried again', async () => {
  const api = mockApi({ [ROUTE]: { status: 500, body: { error: 'The shop is asleep.' } } });
  open(<Dashboard title="Overview" />, '/o/acme');
  expect(await screen.findByText('The shop is asleep.')).toBeInTheDocument();
  api.set(ROUTE, dashboard());
  click('Try again');
  expect(await screen.findByText('Best sellers')).toBeInTheDocument();
});

test('compares with the days before', () => {
  expect(against(0, 0, 7)).toBe('Nothing yet');
  expect(against(5, 0, 7)).toBe('None in the 7 days before');
  expect(against(5, 5, 7)).toBe('Like the 7 days before');
});
