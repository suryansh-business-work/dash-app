/** What the DashApp food app brought, as the owner of a restaurant and as DashApp itself see it. */
import { dates, type PortalDefinition } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import portal from '../../../portal.json';
import type { MarketStatement } from '../api.ts';
import { Market } from '../Market.tsx';
import { API, click, here, open, pick, refused, type } from './fixtures.tsx';

const now = dates.monthOf(dates.todayKey());
const statement: MarketStatement = {
  month: now, currency: 'INR', orders: 1, sales: 660, commission: 66, rows: [{ id: 'o1', number: 'D1001', closedAt: '2026-12-24T10:00:00Z', sales: 660, percent: 10, commission: 66 }],
};

describe('the marketplace', () => {
  it('shows an owner the orders and the commission of a month', async () => {
    const { api } = open(Market, 'market', { [`GET ${API}/market/statement`]: statement });
    expect(await screen.findByText('D1001')).toBeInTheDocument();
    expect(screen.getByText('10%')).toBeInTheDocument();
    expect(screen.queryByText('Every business')).not.toBeInTheDocument();
    expect(screen.queryByText(/Only the newest/)).not.toBeInTheDocument();
    const before = dates.shiftMonth(now, -1);
    api.set(`GET ${API}/market/statement`, { ...statement, month: before, orders: 501 });
    await pick('Month', dates.formatMonth(before));
    expect(await screen.findByText(/Only the newest orders/)).toBeInTheDocument();
    expect(api.to(`GET ${API}/market/statement`).map((c) => c.query.get('month'))).toEqual([now, before]);
    screen.getByText('D1001').click();
    await waitFor(() => expect(here()).toBe('/orders/o1'));
  });

  it('is nothing for the team', async () => {
    const { api } = open(Market, 'market', {}, 'member');
    expect(await screen.findByText('Only owners and admins see this.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/market/statement`)).toEqual([]);
  });

  it('lets DashApp set the percent and see every business', async () => {
    const terms = { percent: 10, savedAt: '', savedBy: '' };
    const api = mockApi({
      [`GET ${API}/market/statement`]: { ...statement, orders: 0, sales: 0, commission: 0, rows: [] }, [`GET ${API}/market`]: terms, [`PUT ${API}/market`]: refused('Not saved.'),
      [`GET ${API}/market/totals`]: { month: now, organizations: [{ org: 'casa', name: 'Casa Foods', currency: 'INR', orders: 7, sales: 5000, commission: 500 }] },
    });
    renderPage(<Market title="Marketplace" />, { definition: portal as PortalDefinition, session: sessionAs('dine', 'admin', 'asha@dashapp.cloud', true), path: '/o/acme/market' });
    expect(await screen.findByText('Casa Foods')).toBeInTheDocument();
    await screen.findByLabelText(/^Percent of/);
    type(/^Percent of/, '101');
    await click('Save');
    expect(await screen.findByText('Use 0 to 100.')).toBeInTheDocument();
    type(/^Percent of/, '12.5');
    await click('Save');
    expect(await screen.findByText('Not saved.')).toBeInTheDocument();
    api.set(`PUT ${API}/market`, terms);
    await click('Save');
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/market`).at(-1)!.body).toEqual({ percent: 12.5 });
    await waitFor(() => expect(api.to(`GET ${API}/market`).length).toBe(2));
  });
});
