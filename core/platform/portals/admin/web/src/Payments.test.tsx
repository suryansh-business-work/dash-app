import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Payment, Payments } from './api.ts';
import { ADMIN, owner } from './fixtures.ts';
import { PersonPayments } from './Payments.tsx';

const PATH = `${ADMIN}/members/asha%40acme.com/payments`;
const payment = (id: string, more: Partial<Payment> = {}): Payment => ({ id, reference: `PAY-${id}`, about: 'Yoga class', method: 'upi', status: 'success', on: '2026-12-09T08:00:00Z', total: 100, refunded: 0, ...more });
const answer = (items: Payment[], more: Partial<Payments> = {}): Payments => ({ email: 'asha@acme.com', currency: 'INR', paid: { count: 2, total: 150 }, refunded: { count: 1, total: 30.5 }, kept: 119.5, items, total: items.length, ...more });
const open = () => renderPage(<PersonPayments email="asha@acme.com" />, { session: owner });

describe('What a person paid', () => {
  it('shows the totals and each payment, page by page', async () => {
    const api = mockApi({ [`GET ${PATH}`]: answer([payment('1', { status: 'partially-refunded', refunded: 30.5 }), payment('2', { status: 'on-hold', about: '', method: '' }), payment('3', { status: '', method: 'barter', reference: '' })], { total: 30 }) });
    open();
    const row = within((await screen.findByText('PAY-1')).closest('tr')!);
    expect(row.getByText('Partly refunded')).toBeInTheDocument();
    expect(row.getByText(/30\.50/)).toBeInTheDocument();
    expect(row.getByText('UPI')).toBeInTheDocument();
    expect(screen.getByText('barter')).toBeInTheDocument();
    const about = (label: string) => screen.getByText(label, { selector: 'span' }).closest('.MuiBox-root')!;
    expect(about('Total paid')).toHaveTextContent(/150.*Payments: 2/);
    expect(about('Paid less refunds')).toHaveTextContent(/119\.50/);
    const odd = within(screen.getByText('on-hold').closest('tr')!);
    expect(odd.getAllByText('—')).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(Object.fromEntries(api.to(`GET ${PATH}`).at(-1)!.query)).toEqual({ page: '2', pageSize: '25' }));
  });

  it('says when there are none, and when they cannot be read', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { status: 500, body: { error: 'Payments are down' } } });
    open();
    expect(await screen.findByText('Payments are down')).toBeInTheDocument();
    expect(screen.queryByText('Total paid')).not.toBeInTheDocument();
    api.set(`GET ${PATH}`, answer([], { paid: { count: 0, total: 0 }, refunded: { count: 0, total: 0 }, kept: 0 }));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No payments yet.')).toBeInTheDocument();
    expect(screen.getByText('Total paid')).toBeInTheDocument();
  });
});
