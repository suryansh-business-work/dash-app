import { screen, waitFor, within } from '@testing-library/react';
import { custom } from '../custom.tsx';
import { nextSteps } from '../OrderView.tsx';
import { answer, API, click, here, M, one, open, order, page, pick, rec, refused, type } from './fixtures.tsx';

const Orders = custom.orders!;
const said = (text: string | RegExp) => screen.findByText(text);

describe('the list of orders', () => {
  it('shows open and closed orders of a restaurant, and opens one', async () => {
    const { api } = open(Orders, 'orders', { [`GET ${API}/orders`]: { open: [order({ status: 'placed' }), rec('o2', { ...order({ kind: 'takeaway' }).values })], done: [order({ status: 'completed' })], taken: 328 } });
    expect(await screen.findByText('Waiting for a yes')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Open orders' })).getByText('Takeaway')).toBeInTheDocument();
    expect(screen.getAllByText('1 × Pizza (Small), 2 × Cola')).toHaveLength(3);
    await pick('Restaurant', 'Mall');
    expect(here()).toBe('/orders?branch=b2');
    await waitFor(() => expect(api.to(`GET ${API}/orders`).at(-1)!.query.get('branch')).toBe('b2'));
    await click('New order');
    expect(here()).toBe('/orders/new?branch=b2');
    expect(await said('Nothing is on this menu yet.')).toBeInTheDocument();
    await click('All orders');
    await pick('Restaurant', 'Every restaurant');
    expect(here()).toBe('/orders');
    await click('New order');
    expect(await said('Choose the restaurant to see its menu.')).toBeInTheDocument();
    await click('All orders');
    const row = within(await screen.findByRole('table', { name: 'Closed lately' })).getAllByRole('row')[1]!;
    row.click();
    await waitFor(() => expect(here()).toBe('/orders/o1'));
  });
});

describe('a new order', () => {
  it('takes dishes with their sizes and extras to a table', async () => {
    const { api } = open(Orders, 'orders/new?table=t1', { [`GET ${M}/branches`]: one, [`POST ${API}/orders`]: page(), [`GET ${API}/orders/o1`]: page() });
    await click('Add Pizza');
    expect(screen.getByText('Olives (+₹30.00)')).toBeInTheDocument();
    await click('Back to the menu');
    await click('Add Pizza');
    await pick(/^Size/, /Large/);
    await click(/Olives/, 'checkbox');
    type(/^How many/, '2');
    type('For the kitchen', 'crisp');
    await click('Add it');
    const chosen = within(await screen.findByRole('list', { name: 'Chosen' }));
    expect(chosen.getByText('2 × Pizza (Large, Olives)')).toBeInTheDocument();
    await click('Add Pizza');
    await pick(/^Size/, /Child/);
    await click('Add it');
    await click('Add Cola');
    await click('Add it');
    expect(await screen.findByText('Dishes: ₹860.00')).toBeInTheDocument();
    await click('Take off Pizza (Child)');
    expect(screen.getByText('Dishes: ₹710.00')).toBeInTheDocument();
    expect(screen.getByText('Not now')).toBeInTheDocument();
    await click('Send to the kitchen');
    await waitFor(() => expect(here()).toBe('/orders/o1'));
    expect(api.to(`POST ${API}/orders`)[0]!.body).toMatchObject({
      kind: 'dine-in', branch: 'b1', table: 't1', lines: [{ dish: 'd1', quantity: 2, choices: ['s2', 'x1'], note: 'crisp' }, { dish: 'd2', quantity: 1, choices: [], note: '' }],
    });
  });

  it('asks a delivery for its address, and starts again for another kind', async () => {
    const { api } = open(Orders, 'orders/new?branch=b1', { [`POST ${API}/orders`]: page({ kind: 'delivery' }), [`GET ${API}/orders/o1`]: page({ kind: 'delivery' }) });
    await click('Add Cola');
    await click('Add it');
    await click('Delivery', 'radio');
    expect(screen.queryByRole('list', { name: 'Chosen' })).not.toBeInTheDocument();
    await click('Add Cola');
    await click('Add it');
    await click('Send to the kitchen');
    expect(await said('Write where it goes.')).toBeInTheDocument();
    type(/^Deliver to/, '1 Hill Road');
    type(/^Phone number|^Phone\s\*/, '9876543210');
    await click('Send to the kitchen');
    await waitFor(() => expect(api.to(`POST ${API}/orders`)).toHaveLength(1));
    const body = api.to(`POST ${API}/orders`)[0]!.body;
    expect(body).toMatchObject({ kind: 'delivery', address: '1 Hill Road' });
    expect(body).not.toHaveProperty('table');
  });
});

describe('one order', () => {
  it('is accepted, served, moved and cancelled', async () => {
    const { api } = open(Orders, 'orders/o1', {
      [`GET ${API}/orders/o1`]: page({ status: 'placed', note: 'Birthday' }), [`POST ${API}/orders/o1/accept`]: page(), [`POST ${API}/orders/o1/status`]: page(), [`POST ${API}/orders/o1/move`]: page(),
    });
    expect(await said('Birthday')).toBeInTheDocument();
    expect(await said(/Casa, Table T1/)).toBeInTheDocument();
    api.set(`GET ${API}/orders/o1`, page());
    await click('Accept');
    await click('It is served');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/status`)[0]!.body).toEqual({ status: 'served' }));
    await click('Move to another table');
    await click('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await click('Move to another table');
    await pick(/^Table/, 'T2');
    api.set(`POST ${API}/orders/o1/move`, refused('T2 is not in use.'));
    await click('Move');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/move`)).toHaveLength(1));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Move' })).toBeEnabled());
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    api.set(`POST ${API}/orders/o1/move`, page());
    await click('Move');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/move`)[1]!.body).toEqual({ table: 't2' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(`POST ${API}/orders/o1/status`, refused('This order is completed.'));
    await click('Cancel the order');
    type(/^Why/, 'Oven broke');
    await answer('Cancel the order');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/status`)).toHaveLength(2));
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await waitFor(() => expect(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel the order' })).toBeEnabled());
    api.set(`POST ${API}/orders/o1/status`, page());
    api.set(`GET ${API}/orders/o1`, page({ status: 'cancelled', cancelReason: 'Oven broke' }));
    await answer('Cancel the order');
    expect(await said('Cancelled: Oven broke')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel the order' })).not.toBeInTheDocument();
    await click('All orders');
    expect(here()).toBe('/orders');
  });

  it('gets more dishes, and loses one', async () => {
    const { api } = open(Orders, 'orders/o1', { [`GET ${API}/orders/o1`]: page(), [`POST ${API}/orders/o1/add`]: refused('Cola is not served now.'), [`POST ${API}/orders/o1/take-off`]: page() });
    await click('Add Cola');
    await click('Add it');
    await click('Send to the kitchen');
    expect(await said('Cola is not served now.')).toBeInTheDocument();
    expect(screen.getByText('To add')).toBeInTheDocument();
    api.set(`POST ${API}/orders/o1/add`, page());
    await click('Send to the kitchen');
    await waitFor(() => expect(screen.queryByText('To add')).not.toBeInTheDocument());
    await click('Take off Cola');
    await answer('Cancel');
    await click('Take off Cola');
    await answer('Take it off');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/take-off`)[0]!.body).toEqual({ line: 'l2' }));
  });

  it('is paid, and owners give discounts and money back', async () => {
    const part = page({ status: 'served', paid: 100, due: 228, payment: 'partly', discount: 10 }, { payments: [rec('p1', { amount: 100, method: 'cash', status: 'received' }), rec('p2', { amount: 20, method: 'upi', status: 'returned' })] });
    const { api } = open(Orders, 'orders/o1', { [`GET ${API}/orders/o1`]: page(), [`POST ${API}/orders/o1/pay`]: page(), [`POST ${API}/orders/o1/discount`]: page(), [`POST ${API}/orders/o1/give-back`]: page() });
    await screen.findByLabelText(/^Discount\s\*/);
    type(/^Discount\s\*/, '10');
    await click('Give it');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/discount`)[0]!.body).toEqual({ amount: 10 }));
    api.set(`GET ${API}/orders/o1`, part);
    await pick(/^How/, 'UPI');
    await click('Take the payment');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/pay`)[0]!.body).toEqual({ amount: 328, method: 'upi' }));
    expect(await said('Received ₹100.00 by cash')).toBeInTheDocument();
    expect(screen.getByText('Given back ₹20.00 by upi')).toBeInTheDocument();
    api.set(`GET ${API}/orders/o1`, page({ status: 'cancelled', paid: 80, due: 0, payment: 'refund' }));
    await click('Take this payment');
    await click('It is given back');
    await waitFor(() => expect(api.to(`POST ${API}/orders/o1/give-back`)[0]!.body).toEqual({ amount: 80, method: 'cash' }));
  });

  it('shows a member who brings a delivery, without the money of owners', async () => {
    open(Orders, 'orders/o1', { [`GET ${API}/orders/o1`]: page({ kind: 'delivery', status: 'out', rider: 'Ravi', trackUrl: 'https://track.test/1', rating: 5, ratingNote: 'Hot!' }) }, 'member');
    expect(await screen.findByRole('link', { name: 'Open the map' })).toHaveAttribute('href', 'https://track.test/1');
    expect(screen.getByText('5 of 5 Hot!')).toBeInTheDocument();
    expect(screen.queryByLabelText(/^Discount\s\*/)).not.toBeInTheDocument();
    expect(screen.queryByText('Mains')).not.toBeInTheDocument();
  });

  it('knows what comes next', () => {
    const next = (kind: string, status: string) => nextSteps(kind, status).map((s) => s.label);
    expect(next('delivery', 'ready')).toEqual(['The rider has it', 'It is finished']);
    expect(next('takeaway', 'ready')).toEqual(['It is picked up']);
    expect(next('dine-in', 'placed')).toEqual([]);
    open(Orders, 'orders/o1', { [`GET ${API}/orders/o1`]: page({ status: 'completed', rating: 4, paid: 328, due: 0, payment: 'paid' }) });
    return expect(said(/^4 of 5/)).resolves.toBeInTheDocument();
  });
});
