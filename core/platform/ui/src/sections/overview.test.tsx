import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it } from 'vitest';
import { deals, definition } from '../test/fixtures.ts';
import { mockApi, renderPage } from '../testing.tsx';
import { ModuleDataTable } from '../table/moduleTable.tsx';
import type { ChartSpec, PortalDefinition } from '../types.ts';
import { arranged, inOrder, isArrangement } from './ArrangeOverview.tsx';
import { columnFilters, listLink } from './listFilters.ts';
import { ModuleSection } from './ModuleSection.tsx';
import { OverviewSection } from './OverviewSection.tsx';

const LAYOUT = '/api/o/acme/layouts/overview';
const LIST = 'GET /api/o/acme/m/deals';
const kpi = (id: string, label: string) => ({ id, label, value: 3, format: 'number' as const, hint: '' });
const chart = (id: string, title: string): ChartSpec => ({ id, title, description: '', type: 'bar', axis: 'category', labels: [], series: [], format: 'number' });
const summary = { kpis: [kpi('open', 'Open deals'), kpi('won', 'Won deals'), kpi('extra', 'Extra')], charts: [chart('a', 'By stage'), chart('b', 'By month')] };
const count = { module: 'deals', kind: 'count' as const, format: 'number' as const, hint: '' };
const portal: PortalDefinition = {
  ...definition,
  kpis: [{ ...count, id: 'open', label: 'Open deals' }, { ...count, id: 'won', label: 'Won deals', where: [{ field: 'stage', op: 'eq', value: 'won' }] }],
};
const stored = (layout: unknown) => ({ board: 'overview', layout, updatedAt: null });
const headings = () => screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent);

beforeEach(() => localStorage.clear());

describe('A number of the overview', () => {
  it('opens the list it counts, filtered the same way', async () => {
    const api = mockApi({ 'GET /api/o/acme/summary': summary, [LIST]: { items: [], total: 0, page: 1, pageSize: 25 } });
    renderPage(<Routes><Route path="/o/acme" element={<OverviewSection />} /><Route path="/o/acme/deals" element={<ModuleSection module={deals} title="Deals" />} /></Routes>, { definition: portal });
    expect(await screen.findByRole('link', { name: /Open deals/ })).toHaveAttribute('href', '/o/acme/deals');
    expect(screen.queryByRole('link', { name: /Extra/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('link', { name: /Won deals/ }));
    await waitFor(() => expect(api.to(LIST)[0]?.query.get('f.stage')).toBe('won'));
  });

  it('leaves out filters the list does not have, and lists nobody can open', () => {
    const at = (where: NonNullable<(typeof portal.kpis)[0]['where']>, sections = definition.sections) => listLink({ ...count, id: 'x', label: 'X', where }, [deals], sections, 'acme');
    expect(at([{ field: 'stage', op: 'in', value: ['won'] }, { field: 'name', op: 'eq', value: 'x' }, { field: 'gone', op: 'eq', value: 1 }, { field: 'hot', op: 'eq', value: true }])).toBe('/o/acme/deals?f.hot=true');
    expect(at([], [])).toBeNull();
  });

  it('opens a table of a portal’s own page with the same filters', async () => {
    const api = mockApi({ [LIST]: { items: [], total: 0, page: 1, pageSize: 25 } });
    renderPage(<ModuleDataTable module={deals} tableId="deals" />, { path: '/o/acme/deals?f.stage=won&f.hot=false&f.name=x' });
    await waitFor(() => expect(Object.fromEntries(api.to(LIST)[0]?.query ?? [])).toMatchObject({ 'f.stage': 'won', 'f.hot': 'false' }));
    expect(api.to(LIST)[0]!.query.has('f.name')).toBe(false);
    expect(columnFilters(deals, { hot: 'true' })).toEqual([{ field: 'hot', op: 'is_true' }]);
  });
});

describe('Arranging the overview', () => {
  const open = async () => {
    await userEvent.click(await screen.findByRole('button', { name: 'Arrange the overview' }));
    return within(screen.getByRole('dialog', { name: 'Arrange the overview' }));
  };

  it('orders the parts as a person wants them, the new ones last', () => {
    const parts = ['a', 'b', 'c', 'd'].map((id) => ({ id }));
    const ids = (all: Array<{ id: string }>) => all.map((p) => p.id).join('');
    expect(ids(inOrder(parts, { order: ['c', 'a'], hidden: ['a'] }))).toBe('cabd');
    expect(ids(arranged(parts, { order: ['c', 'a'], hidden: ['a'] }))).toBe('cbd');
    expect(ids(arranged(parts, null))).toBe('abcd');
    for (const wrong of [null, 'x', {}, { order: [1], hidden: [] }, { order: [] }]) expect(isArrangement(wrong)).toBe(false);
  });

  it('moves and hides parts, for this person only', async () => {
    const api = mockApi({ 'GET /api/o/acme/summary': summary, [`GET ${LAYOUT}`]: stored(null), [`PUT ${LAYOUT}`]: stored(null) });
    renderPage(<OverviewSection />, { definition: portal });
    const dialog = await open();
    expect(dialog.queryByRole('button', { name: 'Reset' })).not.toBeInTheDocument();
    expect(dialog.getByRole('button', { name: 'Move Open deals up' })).toBeDisabled();
    await userEvent.click(dialog.getByRole('button', { name: 'Move By month up' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Move Open deals down' }));
    for (const name of ['Extra', 'Won deals', 'Won deals']) await userEvent.click(dialog.getByRole('checkbox', { name }));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${LAYOUT}`)[0]!.body).toEqual({ layout: { order: ['won', 'open', 'extra', 'b', 'a'], hidden: ['extra'] } });
    expect(headings()).toEqual(['By month', 'By stage']);
    expect(screen.queryByText('Extra')).not.toBeInTheDocument();
  });

  it('goes back to the portal’s own order, and says when it cannot', async () => {
    const api = mockApi({ 'GET /api/o/acme/summary': { ...summary, kpis: [] }, [`GET ${LAYOUT}`]: stored({ order: ['b'], hidden: ['a'] }), [`DELETE ${LAYOUT}`]: { status: 500, body: { error: 'Out of order' } } });
    renderPage(<OverviewSection />, { definition: portal });
    await waitFor(() => expect(headings()).toEqual(['By month']));
    const dialog = await open();
    expect(dialog.queryByText('Numbers')).not.toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Reset' }));
    expect(await screen.findByText('Could not save the layout: Out of order')).toBeInTheDocument();
    api.set(`DELETE ${LAYOUT}`, new Response(null, { status: 204 }));
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(headings()).toEqual(['By stage', 'By month']);
  });
});
