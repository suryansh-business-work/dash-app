import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { Invoice, Me, Order, OrderPage } from '../supplier/api.ts';
import { about } from '../supplier/Invoices.tsx';
import { orderStatus } from '../supplier/OrderView.tsx';
import { supplierOrgOf, SupplierApp } from '../supplier/SupplierApp.tsx';
import { answer, click, refused, type } from './fixtures.tsx';

const BASE = '/api/public/inventory/acme';
const GET = (path: string) => `GET ${BASE}${path}`;
const POST = (path: string) => `POST ${BASE}${path}`;
const out = refused('Sign in again.', 401);

const order = (change: Partial<Order> = {}): Order => ({ id: 'o1', number: 'PO1001', status: 'sent', total: 590, currency: 'USD', expectedOn: '2027-01-10', sentAt: '2026-12-24T10:00:00Z', confirmedAt: null, promisedOn: null, ...change });
const bill = (change: Partial<Invoice> = {}): Invoice => ({
  id: 'v1', number: 'F-7', label: 'Invoice F-7 for PO1001', order: 'o1', status: 'submitted', amount: 590, tax: 90, currency: 'USD', date: '2026-12-20', dueOn: null, sentAt: '2026-12-24T10:00:00Z', reason: null, paidOn: null, reference: null, file: 'f-7.pdf', ...change,
});
const me = (change: Partial<Me> = {}): Me => ({ name: 'Ida', email: 'ida@farm.test', supplier: 'Farm', orders: [order()], invoices: [], ...change });
const page = (change: Partial<OrderPage['order']> = {}, invoices: Invoice[] = []): OrderPage => ({
  order: { ...order(), tax: 90, note: 'Ring twice', confirmedBy: null, supplierNote: null, place: 'Shop, 1 Hill Road', ...change }, invoices,
  lines: [{ id: 'n1', label: 'Rice', unit: 'kg', quantity: 10, received: 0, price: 50, tax: 18, total: 500 }, { id: 'n2', label: 'Salt', unit: 'kg', quantity: 1, received: 0, price: 0, tax: null, total: 0 }],
});

function visit(path: string, routes: Record<string, unknown> = {}) {
  window.history.pushState({}, '', `/s/acme${path}`);
  const api = mockApi({ [GET('')]: { name: 'Acme' }, [GET('/me')]: me(), [GET('/orders/o1')]: page(), ...routes });
  return { api, ...render(<SupplierApp org="acme" />) };
}
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('the page of suppliers', () => {
  it('is at /s/<organization>', () => {
    expect(supplierOrgOf('/s/acme')).toBe('acme');
    expect(supplierOrgOf('/s/acme/orders/o1')).toBe('acme');
    expect(supplierOrgOf('/o/acme')).toBeNull();
  });

  it('says when it is closed or does not work', async () => {
    const { unmount } = visit('', { [GET('')]: refused('Not open.', 404) });
    expect(await screen.findByText('This page is not open.')).toBeInTheDocument();
    unmount();
    visit('', { [GET('')]: refused('Broken.', 500) });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });

  it('lets a supplier in with a code, and out again', async () => {
    const { api } = visit('', { [GET('/me')]: out, [POST('/code')]: { sent: true }, [POST('/verify')]: { status: 422, body: { error: 'Wrong.', fields: { code: 'This code is wrong.' } } }, [POST('/logout')]: { ok: true } });
    await click('Send me a code');
    expect(await screen.findByText('Write your email address.')).toBeInTheDocument();
    type(/^Email/, 'ida@farm.test');
    await click('Send me a code');
    expect(await screen.findByText(/^If ida@farm\.test is invited/)).toBeInTheDocument();
    await click('Use another address');
    type(/^Email/, 'ida@farm.test');
    await click('Send me a code');
    await screen.findByLabelText(/^Code/);
    type(/^Code/, '12');
    await click('Sign in');
    expect(await screen.findByText('The code has 6 digits.')).toBeInTheDocument();
    type(/^Code/, '123456');
    await click('Sign in');
    expect(await screen.findByText('This code is wrong.')).toBeInTheDocument();
    api.set(POST('/verify'), { ok: true });
    api.set(GET('/me'), me());
    type(/^Code/, '654321');
    await click('Sign in');
    expect(await screen.findByRole('heading', { name: 'Farm' })).toBeInTheDocument();
    expect(api.to(POST('/verify')).at(-1)!.body).toEqual({ email: 'ida@farm.test', code: '654321' });
    api.set(GET('/me'), out);
    await click('Sign out');
    expect(await screen.findByText('Sign in as a supplier')).toBeInTheDocument();
  });

  it('shows the orders and how they stand', async () => {
    visit('', { [GET('/me')]: me({ invoices: [bill({ status: 'paid', paidOn: '2027-01-05', reference: 'UTR7' })] }) });
    expect(await screen.findByText('2027-01-05, UTR7')).toBeInTheDocument();
    fireEvent.click((await screen.findByText('PO1001')).closest('tr')!);
    expect(await screen.findByText('Shop, 1 Hill Road')).toBeInTheDocument();
    expect(window.location.pathname).toBe('/s/acme/orders/o1');
    await click('All orders');
    expect(await screen.findByRole('heading', { name: 'Farm' })).toBeInTheDocument();
    const words = [order(), order({ confirmedAt: 'x' }), order({ status: 'partly' }), order({ status: 'received' }), order({ status: 'cancelled' })].map((o) => orderStatus(o).label);
    expect(words).toEqual(['New', 'Confirmed', 'Partly delivered', 'Delivered', 'Cancelled']);
    expect([bill({ status: 'rejected', reason: 'Too much.' }), bill({ status: 'rejected' }), bill()].map(about)).toEqual(['Too much.', '', '']);
  });

  it('confirms an order, and later another day', async () => {
    const { api } = visit('/orders/o1', { [POST('/orders/o1/confirm')]: {} });
    await click('Confirm the order');
    await answer('Cancel');
    await gone();
    await click('Confirm the order');
    api.set(GET('/orders/o1'), page({ confirmedAt: '2026-12-25T10:00:00Z', confirmedBy: 'Ida (ida@farm.test)', promisedOn: '2027-01-12', supplierNote: 'By van' }));
    await answer('Confirm the order');
    await gone();
    expect(api.to(POST('/orders/o1/confirm'))[0]!.body).toEqual({ expectedOn: '', note: '' });
    expect(await screen.findByText(/, Ida \(ida@farm\.test\)$/)).toBeInTheDocument();
    await click('Change the day or note');
    expect(await screen.findByLabelText(/^You deliver on/)).toHaveValue('2027-01-12');
    expect(screen.getByLabelText(/^Note/)).toHaveValue('By van');
  });

  it('sends an invoice with its file', async () => {
    const { api } = visit('/orders/o1', { [POST('/orders/o1/invoices')]: {} });
    await click('Send an invoice');
    const dialog = within(await screen.findByRole('dialog'));
    expect(screen.getByLabelText(/^Amount with tax/)).toHaveValue('590');
    await answer('Send the invoice');
    expect(await screen.findByText('Add the invoice as a file.')).toBeInTheDocument();
    type(/^Invoice number/, 'F-7');
    type(/^Invoice date/, '2026-12-20');
    const pickFile = () => fireEvent.change(document.querySelector('input[type=file]')!, { target: { files: [new File(['%PDF'], 'f-7.pdf', { type: 'application/pdf' })] } });
    pickFile();
    fireEvent.click(await dialog.findByRole('button', { name: 'Take off f-7.pdf' }));
    expect(dialog.queryByText('f-7.pdf')).not.toBeInTheDocument();
    pickFile();
    api.set(GET('/orders/o1'), page({ tax: null }, [bill()]));
    await answer('Send the invoice');
    await gone();
    expect(api.to(POST('/orders/o1/invoices'))[0]!.body).toMatchObject({ number: 'F-7', amount: 590, tax: 90, date: '2026-12-20', file: { name: 'f-7.pdf', data: 'JVBERg==' } });
    expect(await screen.findByText('Being checked')).toBeInTheDocument();
    await click('Send an invoice');
    expect(await screen.findByLabelText('Tax in it')).toHaveValue('');
    await answer('Cancel');
  });

  it('takes nothing for a cancelled order, and asks who left to sign in again', async () => {
    const { unmount } = visit('/orders/o1', { [GET('/orders/o1')]: page({ status: 'cancelled' }) });
    expect(await screen.findByText('Shop, 1 Hill Road')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send an invoice' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Confirm the order' })).not.toBeInTheDocument();
    unmount();
    const { api } = visit('/orders/o1', { [GET('/orders/o1')]: () => { api.set(GET('/me'), out); return out; } });
    expect(await screen.findByText('Sign in as a supplier')).toBeInTheDocument();
  });
});
