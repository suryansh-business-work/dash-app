import { formatDateTime } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { CustomerHistory, HistoryItem, ShopOrder } from './api.ts';
import { CustomerCard, Customers } from './Customers.tsx';
import { agent, API } from './fixtures.ts';

const GET = `GET ${API}/customer`;
const item = (over: Partial<HistoryItem>): HistoryItem => ({ module: 'tickets', id: 't1', no: 'ST-ABC123', title: 'Refund not received', status: 'open', at: '2026-12-10T10:00:00Z', ...over });
const history = (over: Partial<CustomerHistory> = {}): CustomerHistory => ({
  name: 'Asha', email: 'asha@example.com', phone: '+919800000000', firstSeen: '2026-11-01T10:00:00Z', lastSeen: '2026-12-10T10:00:00Z', openTickets: 1, rating: 4.5,
  counts: { tickets: 1, callbacks: 0, chats: 1, problems: 0, 'faq-submissions': 0 },
  items: [item({}), item({ module: 'chats', id: 'h1', no: null, title: '', status: 'closed' })],
  orders: [],
  ...over,
});
const order = (over: Partial<ShopOrder> = {}): ShopOrder => ({ number: '1001', status: 'shipped', payment: 'paid', total: 499.5, items: '2 x Tea', at: '2026-12-01T10:00:00Z', ...over });

describe('Customer history', () => {
  it('asks for an email or a phone, then shows everything that customer asked', async () => {
    const api = mockApi({ [GET]: history() });
    renderPage(<Customers title="Customers" />, { session: agent });
    expect(screen.getByText('Enter an email or a phone number.')).toBeInTheDocument();
    expect(api.to(GET)).toHaveLength(0);
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: ' asha@example.com ' } });
    fireEvent.change(screen.getByLabelText('Phone'), { target: { value: '+919800000000' } });
    await userEvent.click(screen.getByRole('button', { name: 'Show history' }));
    expect(await screen.findByText('4.5/5')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Refund not received' })).toHaveAttribute('href', '/o/acme/tickets?ticket=t1');
    expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', '/o/acme/live-chat?chat=h1');
    expect(screen.getByText('Ticket ST-ABC123')).toBeInTheDocument();
    expect(screen.getByText(formatDateTime('2026-11-01T10:00:00Z'))).toBeInTheDocument();
    const { query } = api.to(GET)[0]!;
    expect([query.get('email'), query.get('phone')]).toEqual(['asha@example.com', '+919800000000']);
  });

  it('shows what they bought, also when they never asked anything', async () => {
    mockApi({ [GET]: history({ items: [], orders: [order(), order({ number: '1002', items: '' })] }) });
    renderPage(<Customers title="Customers" />, { session: agent, path: '/o/acme?email=asha@example.com' });
    expect(await screen.findByText('Order 1001')).toBeInTheDocument();
    expect(screen.getByText(/2 x Tea/)).toBeInTheDocument();
    expect(screen.getByText('Order 1002')).toBeInTheDocument();
  });

  it('shows gaps as dashes when little is known', async () => {
    mockApi({ [GET]: history({ name: null, email: null, phone: null, firstSeen: null, lastSeen: null, rating: null }) });
    renderPage(<Customers title="Customers" />, { session: agent, path: '/o/acme?phone=98' });
    expect(await screen.findByText('Customer')).toBeInTheDocument();
    expect(screen.getAllByText('—')).toHaveLength(5);
  });

  it('says when nobody is found, and when the search fails', async () => {
    const api = mockApi({ [GET]: { status: 500, body: { error: 'History is down' } } });
    renderPage(<Customers title="Customers" />, { session: agent, path: '/o/acme?email=new@example.com' });
    expect(await screen.findByText('History is down')).toBeInTheDocument();
    api.set(GET, history({ items: [] }));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Nobody with these details has asked anything yet.')).toBeInTheDocument();
  });
});

describe('The customer of a ticket', () => {
  const card = (email = 'asha@example.com', phone = '') => renderPage(<CustomerCard email={email} phone={phone} ticket="t1" />, { session: agent });

  it('is not shown without an email or a phone number', () => {
    const api = mockApi({});
    card('');
    expect(screen.queryByText('Customer')).not.toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });

  it('lists what else they asked, with the full history one click away', async () => {
    const many = Array.from({ length: 6 }, (_, n) => item({ module: 'callbacks', id: `c${n}`, no: `CB-${n}`, title: `Call ${n}`, status: 'pending' }));
    mockApi({ [GET]: history({ orders: [order()], items: [item({}), item({ module: 'problems', id: 'p1', no: null, title: '' }), ...many] }) });
    card();
    expect(await screen.findByRole('link', { name: 'Reported problem · Open' })).toHaveAttribute('href', '/o/acme/problems?problem=p1');
    expect(screen.getByRole('link', { name: 'Callback CB-3 · Call 3' })).toBeInTheDocument();
    expect(screen.queryByText(/Call 4/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Refund not received/)).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Full history' })).toHaveAttribute('href', '/o/acme/customers?email=asha%40example.com&phone=');
    expect(screen.getByText('4.5/5')).toBeInTheDocument();
    expect(screen.getByText('Order 1001')).toBeInTheDocument();
  });

  it('says when this is their first request, and when it cannot be read', async () => {
    const api = mockApi({ [GET]: { status: 500, body: { error: 'History is down' } } });
    card('', '98');
    expect(await screen.findByText('History is down')).toBeInTheDocument();
    api.set(GET, history({ items: [item({})], rating: null }));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Their first request.')).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
  });
});
