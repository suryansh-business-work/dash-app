import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { cancelSchema, paySchema } from '../orders/OrderDialogs.tsx';
import { OrdersPage } from '../orders/OrdersPage.tsx';
import { API, click, dialog, here, list, M, open, orderPage, pick, press, record, refused, type } from './fixtures.tsx';

const O = `${API}/orders/o1`;
const show = (page = orderPage(), routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') => open(OrdersPage, 'orders/o1', { [`GET ${O}`]: page, ...routes }, role);

describe('the list of orders', () => {
  it('finds orders and opens one', async () => {
    const { api } = open(OrdersPage, 'orders', {
      [`GET ${M}/orders`]: list(record('o1', { number: 'AND1024', customerName: 'Ida Moe', status: 'ready', total: 200, due: 0, dueAt: '2026-12-24T10:00:00Z' }, { branch: 'Andheri' }), record('o2', { number: 'AND1025', status: 'booked' })),
    });
    expect(await screen.findByText('AND1025')).toBeInTheDocument();
    type('Find', 'Ida');
    await pick('Status', 'Ready');
    await waitFor(() => expect(api.to(`GET ${M}/orders`).at(-1)!.query.get('q')).toBe('Ida'));
    expect(api.to(`GET ${M}/orders`).at(-1)!.query.get('f.status')).toBe('ready');
    fireEvent.click(screen.getByText('AND1024'));
    expect(here()).toBe('/orders/o1');
  });

  it('says when there are none, and goes to the counter', async () => {
    open(OrdersPage, 'orders', { [`GET ${M}/orders`]: list() });
    expect(await screen.findByText('No orders found.')).toBeInTheDocument();
    click('Take in an order');
    expect(here()).toBe('/counter');
  });
});

describe('an order', () => {
  it('shows its pieces and payments, and opens a piece at the scan station', async () => {
    show();
    expect(await screen.findByRole('heading', { name: 'Order AND1024' })).toBeInTheDocument();
    expect(screen.getByText('Ida Moe, +91 98765 43210')).toBeInTheDocument();
    const pieces = within(screen.getByRole('table', { name: 'Pieces' }));
    expect(pieces.getAllByText('Shirt')).toHaveLength(2);
    expect(within(screen.getByRole('table', { name: 'Payments' })).getByText('cash')).toBeInTheDocument();
    fireEvent.click(pieces.getByText('AND1024-01'));
    expect(here()).toBe('/scan?tag=AND1024-01');
  });

  it('goes back to every order, and shows and hides the tags', async () => {
    show(orderPage({ phone: '' }, { payments: [] }));
    expect(await screen.findByText('Nothing paid yet.')).toBeInTheDocument();
    await press('Tags');
    expect(await screen.findByRole('list', { name: 'Tags to print' })).toBeInTheDocument();
    click('Hide tags');
    expect(screen.queryByRole('list', { name: 'Tags to print' })).not.toBeInTheDocument();
    click('All orders');
    expect(here()).toBe('/orders');
  });

  it('takes money', async () => {
    expect(checkForm(paySchema, { amount: '', method: '' }).errors).toMatchObject({ amount: 'Write the amount.', method: 'Choose how they paid.' });
    const { api } = show(orderPage(), { [`POST ${O}/pay`]: record('o1', {}) });
    await press('Take money');
    const d = await dialog();
    expect(d.getByLabelText(/^Amount/)).toHaveValue('150');
    fireEvent.click(d.getByRole('button', { name: 'Take money' }));
    await waitFor(() => expect(api.to(`POST ${O}/pay`)[0]!.body).toEqual({ amount: 150, method: 'cash' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`GET ${O}`)).toHaveLength(2);
  });

  it('offers no payment when nothing is due', async () => {
    show(orderPage({ due: 0, paid: 200, payment: 'paid' }));
    expect(await screen.findByRole('heading', { name: 'Order AND1024' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Take money' })).not.toBeInTheDocument();
  });

  it('keeps a refused payment open with the field message', async () => {
    show(orderPage(), { [`POST ${O}/pay`]: refused('No.', { amount: 'Enter an amount up to 150.00.' }) });
    await press('Take money');
    const d = await dialog();
    fireEvent.click(d.getByRole('button', { name: 'Take money' }));
    expect(await d.findByText('Enter an amount up to 150.00.')).toBeInTheDocument();
    fireEvent.click(d.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('hands over what is paid, and asks an owner before handing over what is not', async () => {
    const { api } = show(orderPage(), { [`POST ${O}/handover`]: { handed: 1, order: null } });
    await press('Hand over');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${O}/handover`)).toHaveLength(0);
    click('Hand over');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Hand over' }));
    expect(await screen.findByText('The ready pieces are handed over.')).toBeInTheDocument();
    expect(api.to(`POST ${O}/handover`)[0]!.body).toEqual({ unpaidOk: true });
  });

  it('lets a member try, and says why it was refused', async () => {
    const { api } = show(orderPage(), { [`POST ${O}/handover`]: { status: 409, body: { error: '150.00 is still due. Take the payment first.' } } }, 'member');
    await press('Hand over');
    expect(await screen.findByText('150.00 is still due. Take the payment first.')).toBeInTheDocument();
    expect(api.to(`POST ${O}/handover`)[0]!.body).toEqual({ unpaidOk: false });
    expect(api.to(`GET ${O}`)).toHaveLength(1);
  });

  it('changes what the counter may change', async () => {
    const { api } = show(orderPage({ deliveryAt: '2026-12-25T10:00:00Z', address: '1 Hill Road', notes: 'Starch' }), { [`PUT ${O}`]: record('o1', {}) });
    await press('Change');
    const d = await dialog();
    fireEvent.click(d.getByLabelText('Express'));
    fireEvent.change(d.getByLabelText('Deliver at'), { target: { value: '' } });
    fireEvent.click(d.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${O}`)[0]!.body).toEqual({ express: true, deliveryAt: null, address: '1 Hill Road', notes: 'Starch' }));
    await press('Change');
    const again = await dialog();
    fireEvent.click(again.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${O}`)).toHaveLength(2));
    expect(api.to(`PUT ${O}`)[1]!.body).toMatchObject({ deliveryAt: '2026-12-25T10:00:00.000Z' });
  });

  it('cancels an order, saying why', async () => {
    expect(checkForm(cancelSchema, { reason: ' ' }).errors).toEqual({ reason: 'Say why.' });
    const { api } = show(orderPage({ address: undefined, notes: undefined }), { [`POST ${O}/cancel`]: record('o1', {}) });
    await press('Cancel the order');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    click('Cancel the order');
    const d = await dialog();
    fireEvent.change(d.getByLabelText(/^Why/), { target: { value: 'Customer changed their mind' } });
    fireEvent.click(d.getByRole('button', { name: 'Cancel the order' }));
    await waitFor(() => expect(api.to(`POST ${O}/cancel`)[0]!.body).toEqual({ reason: 'Customer changed their mind' }));
    expect(await screen.findByText('AND1024 is cancelled.')).toBeInTheDocument();
  });

  it('changes an order with no delivery time, or leaves it', async () => {
    const { api } = show(orderPage({ express: true }), { [`PUT ${O}`]: record('o1', {}) });
    expect(await screen.findByText('Yes')).toBeInTheDocument();
    await press('Change');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    click('Change');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${O}`)[0]!.body).toEqual({ express: true, deliveryAt: null, address: '', notes: '' }));
  });

  it('offers nothing but the tags on a closed order', async () => {
    show(orderPage({ status: 'delivered' }));
    expect(await screen.findByRole('button', { name: 'Tags' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Hand over' })).not.toBeInTheDocument();
  });

  it('says when it cannot be loaded', async () => {
    open(OrdersPage, 'orders/o1', { [`GET ${O}`]: { status: 404, body: { error: 'Not found.' } } });
    expect(await screen.findByText('Not found.')).toBeInTheDocument();
  });
});
