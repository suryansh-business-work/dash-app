import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { formatMoney } from '@dashapp/platform-ui';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Coupons } from './Coupons.tsx';
import { API, definition, member } from './fixtures.ts';

const ten = record({ code: 'TEN', description: 'Ten off', discountPct: 10, maxUses: 100, usedCount: 4, active: true }, { id: 'c1' });
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

describe('Coupons', () => {
  it('says when there are none', async () => {
    mockApi({ [`GET ${API}/m/coupons`]: page([]) });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    expect(await screen.findByText('No coupons yet.')).toBeInTheDocument();
  });

  it('shows an error with a retry', async () => {
    mockApi({ [`GET ${API}/m/coupons`]: { status: 500, body: { error: 'Coupons are not available' } } });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    expect(await screen.findByText('Coupons are not available')).toBeInTheDocument();
  });

  it('checks a new coupon and saves it upper-cased', async () => {
    const api = mockApi({ [`GET ${API}/m/coupons`]: page([]), [`POST ${API}/m/coupons`]: ten });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'New coupon' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Code'), 'x');
    const pct = within(dialog).getByLabelText('Discount (%)');
    await userEvent.clear(pct);
    await userEvent.type(pct, '0');
    await userEvent.type(within(dialog).getByLabelText('Uses in all'), '0');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create coupon' }));
    expect(await within(dialog).findByText('Code must be 3-30 chars: A-Z, 0-9, - or _')).toBeInTheDocument();
    expect(within(dialog).getByText('Minimum 1%')).toBeInTheDocument();
    expect(within(dialog).getByText('Must be at least 1')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Code'), 'mas20');
    await userEvent.clear(pct);
    await userEvent.type(pct, '20');
    await userEvent.clear(within(dialog).getByLabelText('Uses in all'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create coupon' }));
    await screen.findByText('No coupons yet.');
    expect(api.to(`POST ${API}/m/coupons`)[0]?.body).toMatchObject({ values: { code: 'XMAS20', discountPct: 20, maxUses: null, active: true, usedCount: 0 } });
  });

  it('shows usage and tries a code', async () => {
    mockApi({
      [`GET ${API}/m/coupons`]: page([ten]),
      [`GET ${API}/coupons/c1/usage`]: { redeemed: 4, maxUses: 100, left: 96, members: 3, discountGiven: 200, redemptions: [] },
      [`POST ${API}/coupons/quote`]: { status: 422, body: { error: 'Coupon has expired' } },
    });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    expect(await screen.findByText('4 / 100')).toBeInTheDocument();
    await userEvent.click(screen.getByText('TEN'));
    expect(await screen.findByText('4 of 100')).toBeInTheDocument();
    expect(screen.getByText('96 left')).toBeInTheDocument();
    expect(screen.getByText('Nobody has used this coupon yet.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Coupon code'), 'TEN');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('Enter the order amount.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Order amount'), '500');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('Coupon has expired')).toBeInTheDocument();
  });

  it('asks before deleting', async () => {
    const api = mockApi({ [`GET ${API}/m/coupons`]: page([ten]), [`DELETE ${API}/m/coupons/c1`]: {} });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Delete coupon "TEN"?')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(api.to(`DELETE ${API}/m/coupons/c1`)[0]?.query.get('version')).toBe('1');
  });
});

describe('Coupons, more', () => {
  it('shows every kind of validity and the defaults, and searches', async () => {
    const from = record({ code: 'FROM', validFrom: '2026-01-05', active: false }, { id: 'c2' });
    const until = record({ code: 'UNTIL', validUntil: '2026-02-05' }, { id: 'c3' });
    const both = record({ code: 'BOTH', validFrom: '2026-01-05', validUntil: '2026-02-05' }, { id: 'c4' });
    const api = mockApi({ [`GET ${API}/m/coupons`]: page([from, until, both]) });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    expect(await screen.findByText('FROM (off)')).toBeInTheDocument();
    expect(screen.getByText(/^From /)).toBeInTheDocument();
    expect(screen.getByText(/^Until /)).toBeInTheDocument();
    expect(screen.getByText(/ – /)).toBeInTheDocument();
    expect(screen.getAllByText('0%')).toHaveLength(3);
    expect(screen.getAllByText('0 / ∞')).toHaveLength(3);
    await userEvent.type(screen.getByLabelText('Search code or description'), 'fr');
    await waitFor(() => expect(api.to(`GET ${API}/m/coupons`).at(-1)?.query.get('q')).toBe('fr'));
  });

  it('edits a coupon with all its fields', async () => {
    const full = record({ code: 'FULL', description: 'All set', discountPct: 15, minOrder: 500, maxUses: 10, perUserLimit: 1, validFrom: '2026-01-01', validUntil: '2026-12-31', active: true, usedCount: 2 }, { id: 'c5' });
    const api = mockApi({ [`GET ${API}/m/coupons`]: page([full]), [`PUT ${API}/m/coupons/c5`]: full });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    let dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Edit FULL')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Minimum order')).toHaveValue('500');
    expect(within(dialog).getByLabelText('Valid until')).toHaveValue('2026-12-31');
    const pct = within(dialog).getByLabelText('Discount (%)');
    await userEvent.clear(pct);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Discount must be a number')).toBeInTheDocument();
    await userEvent.type(pct, '25');
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Active' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${API}/m/coupons/c5`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/m/coupons/c5`)[0]?.body).toMatchObject({
      values: { code: 'FULL', description: 'All set', discountPct: 25, minOrder: 500, maxUses: 10, perUserLimit: 1, validFrom: '2026-01-01', validUntil: '2026-12-31', active: false },
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('shows uncapped usage with redemptions, and closes it when its coupon is deleted', async () => {
    const free = record({ code: 'FREE' }, { id: 'c6' });
    const usage = {
      redeemed: 2, maxUses: null, left: null, members: 2, discountGiven: 300,
      redemptions: [
        { at: '2026-12-01T10:00:00Z', email: 'a@x.com', reference: 'ORD-1', original: 200, discount: 200, total: 0 },
        { at: '2026-12-02T10:00:00Z', email: '', reference: '', original: 100, discount: 100, total: 0 },
      ],
    };
    const api = mockApi({ [`GET ${API}/m/coupons`]: page([free]), [`GET ${API}/coupons/c6/usage`]: usage, [`DELETE ${API}/m/coupons/c6`]: {} });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    await userEvent.click(await screen.findByText('FREE'));
    expect(await screen.findByText('No usage cap')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'FREE' })).toBeInTheDocument();
    expect(screen.getByText('ORD-1')).toBeInTheDocument();
    expect(screen.getAllByText('0%')).toHaveLength(2);
    expect(screen.getAllByText('—')).toHaveLength(2);
    expect(screen.getByText(formatMoney(300))).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'FREE' })).toBeNull());
    expect(api.to(`DELETE ${API}/m/coupons/c6`)).toHaveLength(1);
  });

  it('keeps the open usage when another coupon is deleted', async () => {
    const other = record({ code: 'OTHER', discountPct: 5 }, { id: 'c7' });
    mockApi({
      [`GET ${API}/m/coupons`]: page([ten, other]),
      [`GET ${API}/coupons/c1/usage`]: { redeemed: 0, maxUses: 100, left: 100, members: 0, discountGiven: 0, redemptions: [] },
      [`DELETE ${API}/m/coupons/c7`]: {},
    });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    await userEvent.click(await screen.findByText('TEN'));
    expect(await screen.findByRole('heading', { name: 'TEN' })).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Delete' })[1]!);
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByRole('heading', { name: 'TEN' })).toBeInTheDocument();
  });

  it('shows a usage error and nothing for an empty answer', async () => {
    let answer: unknown = { status: 500, body: { error: 'Usage is down' } };
    mockApi({ [`GET ${API}/m/coupons`]: page([ten]), [`GET ${API}/coupons/c1/usage`]: () => answer });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    await userEvent.click(await screen.findByText('TEN'));
    expect(await screen.findByText('Usage is down')).toBeInTheDocument();
    answer = null;
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(screen.queryByText('Usage is down')).toBeNull());
    expect(screen.queryByRole('heading', { name: 'TEN' })).toBeNull();
  });

  it('asks for a code and a valid amount, then shows the price', async () => {
    const api = mockApi({ [`GET ${API}/m/coupons`]: page([]), [`POST ${API}/coupons/quote`]: { code: 'TEN', original: 500, discount: 50, total: 450, discountPct: 10 } });
    renderPage(<Coupons title="Coupons" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'Check' }));
    expect(await screen.findByText('Enter a code.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Coupon code'), 'TEN');
    await userEvent.type(screen.getByLabelText('Order amount'), '-5');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText('Amounts cannot be negative')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Order amount'));
    await userEvent.type(screen.getByLabelText('Order amount'), '500');
    await userEvent.click(screen.getByRole('button', { name: 'Check' }));
    expect(await screen.findByText(`TEN: ${formatMoney(50)} off, ${formatMoney(450)} to pay.`)).toBeInTheDocument();
    expect(api.to(`POST ${API}/coupons/quote`)[0]?.body).toMatchObject({ code: 'TEN', amount: 500 });
  });
});
