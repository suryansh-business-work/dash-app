import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { M, member, owner } from './fixtures.ts';
import { Benefits, cellsOf, grouped, Plans, priceText } from './Membership.tsx';

const free = record({ name: 'Free', key: 'free', billing: 'free', price: 0, sortOrder: 0, active: true }, { id: 'p1' });
const plus = record({ name: 'Plus', key: 'plus', billing: 'monthly', price: 499, sortOrder: 1, active: true, badgeLabel: 'Popular' }, { id: 'p2', version: 5 });
const events = record({ label: 'Events', group: 'Access', cells: '{"free":"2 a month","plus":true}', sortOrder: 0, active: true }, { id: 'b1', version: 2 });
const lounge = record({ label: 'Lounge', group: 'Perks', cells: '{"plus":"✓"}', sortOrder: 1, active: true }, { id: 'b2' });
const pageOf = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

const PRICE = /^Price \(.+\)$/;

describe('Membership plans', () => {
  it('words the price', () => {
    expect(priceText(free.values)).toBe('Free');
    expect(priceText({ ...plus.values, priceLabel: 'Ask us' })).toBe('Ask us');
    expect(priceText(plus.values)).toMatch(/499.*\/ month$/);
    expect(priceText({ billing: 'one-time' })).toBe('—');
  });

  it('shows the plans in order and an empty state', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([plus, free]) });
    const { unmount } = renderPage(<Plans title="Plans" />, { session: owner });
    expect(await screen.findByText('Popular')).toBeInTheDocument();
    const shown = document.body.textContent ?? '';
    expect(shown.indexOf('Key: free')).toBeLessThan(shown.indexOf('Key: plus'));
    unmount();
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([]) });
    renderPage(<Plans title="Plans" />, { session: owner });
    expect(await screen.findByText('No plans yet.')).toBeInTheDocument();
  });

  it('checks a new plan and fills its key', async () => {
    const api = mockApi({ [`GET ${M}/membership-plans`]: pageOf([]), [`POST ${M}/membership-plans`]: plus });
    renderPage(<Plans title="Plans" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'New plan' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Colour'), 'purple');
    await userEvent.type(within(dialog).getByLabelText(PRICE), '-1');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add plan' }));
    expect(await within(dialog).findByText('Name the plan')).toBeInTheDocument();
    expect(within(dialog).getByText('Use a hex colour like #5B3DF5')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter a price of 0 or more')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Plus Annual');
    expect(within(dialog).getByLabelText('Key')).toHaveValue('plus-annual');
    await userEvent.clear(within(dialog).getByLabelText('Colour'));
    await userEvent.type(within(dialog).getByLabelText('Colour'), '#5B3DF5');
    await userEvent.clear(within(dialog).getByLabelText(PRICE));
    await userEvent.type(within(dialog).getByLabelText(PRICE), '4999');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add plan' }));
    await screen.findByRole('button', { name: 'New plan' });
    expect(api.to(`POST ${M}/membership-plans`)[0]?.body).toEqual({
      values: {
        name: 'Plus Annual', key: 'plus-annual', tagline: '', priceLabel: '', priceNote: '', price: 4999, billing: 'monthly',
        badgeLabel: '', accentColor: '#5B3DF5', ctaLabel: '', sortOrder: 0, active: true,
      },
    });
  });

  it('keeps the key of a plan being edited', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([plus]) });
    renderPage(<Plans title="Plans" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Plus' }));
    expect(within(screen.getByRole('dialog')).getByLabelText('Key')).toBeDisabled();
  });
});

describe('Membership benefits', () => {
  it('reads cells and groups rows', () => {
    expect(cellsOf(events)).toEqual({ free: '2 a month', plus: '✓' });
    expect(cellsOf(record({ cells: 'broken' }))).toEqual({});
    expect(grouped([lounge, events]).map(([g, items]) => [g, items.length])).toEqual([['Access', 1], ['Perks', 1]]);
  });

  it('asks for a plan before benefits', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([]), [`GET ${M}/membership-benefits`]: pageOf([]) });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    expect(await screen.findByText('Add a plan first: each plan is a column here.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New benefit' })).toBeDisabled();
  });

  it('shows the comparison table', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([free, plus]), [`GET ${M}/membership-benefits`]: pageOf([events, lounge]) });
    renderPage(<Benefits title="Benefits" />, { session: member });
    const table = await screen.findByRole('table', { name: 'Benefits' });
    expect(within(table).getByText('2 a month')).toBeInTheDocument();
    expect(within(table).getAllByText('✓')).toHaveLength(2);
    expect(within(table).getByText('Perks')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Edit Events' })).not.toBeInTheDocument();
  });

  it('saves a benefit with only the plans that include it', async () => {
    const api = mockApi({
      [`GET ${M}/membership-plans`]: pageOf([free, plus]),
      [`GET ${M}/membership-benefits`]: pageOf([events]),
      [`PUT ${M}/membership-benefits/b1`]: events,
    });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Events' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.clear(within(dialog).getByLabelText('Free'));
    await userEvent.clear(within(dialog).getByLabelText('Benefit'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Say what the benefit is')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Benefit'), 'Member events');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await screen.findByRole('button', { name: 'New benefit' });
    const body = api.to(`PUT ${M}/membership-benefits/b1`)[0]?.body as { values: Record<string, unknown>; version: number };
    expect(body.version).toBe(2);
    expect(body.values.label).toBe('Member events');
    expect(JSON.parse(body.values.cells as string)).toEqual({ plus: '✓' });
  });
});

describe('Membership plans, more cases', () => {
  const gold = record(
    { name: 'Gold', key: 'gold', billing: 'lifetime', price: 9000, active: false, accentColor: '#F59E0B', priceNote: 'Billed once', tagline: 'For keeps' },
    { id: 'p3', version: 1 },
  );
  const alpha = record({ name: 'Alpha', key: 'alpha', billing: 'one-time', price: 100, active: true }, { id: 'p4' });

  it('words a one-time price without a period', () => {
    expect(priceText(alpha.values)).toMatch(/100/);
    expect(priceText(alpha.values)).not.toMatch(/\//);
  });

  it('shows a failed load, and an empty answer as no plans', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: { status: 500, body: { error: 'Plans are down' } } });
    const { unmount } = renderPage(<Plans title="Plans" />, { session: owner });
    expect(await screen.findByText('Plans are down')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${M}/membership-plans`]: null });
    renderPage(<Plans title="Plans" />, { session: member });
    expect(await screen.findByText('No plans yet.')).toBeInTheDocument();
    expect(screen.getByText('Only organization owners and admins can change this. You can look but not edit.')).toBeInTheDocument();
  });

  it('shows the whole card and sorts plans of the same order by name', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([gold, alpha]) });
    renderPage(<Plans title="Plans" />, { session: owner });
    expect(await screen.findByText('Billed once')).toBeInTheDocument();
    expect(screen.getByText('For keeps')).toBeInTheDocument();
    expect(screen.getByText('Hidden')).toBeInTheDocument();
    expect(screen.getByText('Key: gold · Not set')).toBeInTheDocument();
    const shown = document.body.textContent ?? '';
    expect(shown.indexOf('Key: alpha')).toBeLessThan(shown.indexOf('Key: gold'));
  });

  it('edits a plan and saves it at its version', async () => {
    const api = mockApi({ [`GET ${M}/membership-plans`]: pageOf([plus]), [`PUT ${M}/membership-plans/p2`]: plus });
    renderPage(<Plans title="Plans" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Plus' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.clear(within(dialog).getByLabelText(PRICE));
    await userEvent.clear(within(dialog).getByLabelText('Order'));
    await userEvent.type(within(dialog).getByLabelText('Name'), ' Plus');
    expect(within(dialog).getByLabelText('Key')).toHaveValue('plus');
    await userEvent.click(within(dialog).getByLabelText('Shown to people'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const body = api.to(`PUT ${M}/membership-plans/p2`)[0]?.body as { values: Record<string, unknown>; version: number };
    expect(body.version).toBe(5);
    expect(body.values).toMatchObject({ name: 'Plus Plus', key: 'plus', price: null, sortOrder: 0, active: false });
  });

  it('keeps a key typed by hand, and cancels', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([]) });
    renderPage(<Plans title="Plans" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'New plan' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Key'), 'vip');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Very important');
    expect(within(dialog).getByLabelText('Key')).toHaveValue('vip');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('deletes a plan, or keeps it on cancel', async () => {
    const api = mockApi({ [`GET ${M}/membership-plans`]: pageOf([plus]), [`DELETE ${M}/membership-plans/p2`]: null });
    renderPage(<Plans title="Plans" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Plus' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete Plus' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${M}/membership-plans/p2`)[0]?.query.get('version')).toBe('5');
  });
});

describe('Membership benefits, more cases', () => {
  const quiet = record({ label: 'Badge', cells: '{"free":false,"plus":3}', active: false }, { id: 'b3' });
  const also = record({ label: 'Album', cells: '{}', active: true }, { id: 'b4' });

  it('reads cells that are neither ticks nor notes as empty, and groups the rest under Other', () => {
    expect(cellsOf(quiet)).toEqual({ free: '', plus: '' });
    expect(grouped([quiet, also]).map(([g, items]) => [g, items.map((b) => b.values.label)])).toEqual([['Other', ['Album', 'Badge']]]);
  });

  it('shows failed loads of plans and of benefits', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: { status: 500, body: { error: 'Plans are down' } }, [`GET ${M}/membership-benefits`]: pageOf([]) });
    const { unmount } = renderPage(<Benefits title="Benefits" />, { session: owner });
    expect(await screen.findByText('Plans are down')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([free]), [`GET ${M}/membership-benefits`]: { status: 500, body: { error: 'Benefits are down' } } });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    expect(await screen.findByText('Benefits are down')).toBeInTheDocument();
  });

  it('treats empty answers as nothing yet', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: null, [`GET ${M}/membership-benefits`]: null });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    expect(await screen.findByText('Add a plan first: each plan is a column here.')).toBeInTheDocument();
  });

  it('adds the first benefit in a new group', async () => {
    const api = mockApi({ [`GET ${M}/membership-plans`]: pageOf([free, plus]), [`GET ${M}/membership-benefits`]: pageOf([]), [`POST ${M}/membership-benefits`]: events });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    expect(await screen.findByText('No benefits yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New benefit' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText('Group')).toHaveValue('');
    expect(within(dialog).queryByText(/Existing:/)).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Benefit'), 'Events');
    await userEvent.type(within(dialog).getByLabelText('Group'), 'Access');
    await userEvent.clear(within(dialog).getByLabelText('Order'));
    await userEvent.type(within(dialog).getByLabelText('Plus'), '✓');
    await userEvent.click(within(dialog).getByLabelText('Shown in the table'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add benefit' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M}/membership-benefits`)[0]?.body).toEqual({
      values: { label: 'Events', group: 'Access', sortOrder: 0, active: false, cells: '{"plus":"✓"}' },
    });
  });

  it('starts a new benefit in the first group and cancels it', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([free, plus]), [`GET ${M}/membership-benefits`]: pageOf([events, lounge]) });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'New benefit' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByLabelText('Group')).toHaveValue('Access');
    expect(within(dialog).getByText('Existing: Access, Perks')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('shows hidden rows and empty cells, and edits a benefit a plan lacks', async () => {
    mockApi({ [`GET ${M}/membership-plans`]: pageOf([free, plus]), [`GET ${M}/membership-benefits`]: pageOf([lounge, quiet]) });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    const row = (await screen.findByText('Badge')).closest('tr')!;
    expect(within(row).getByText('No')).toBeInTheDocument();
    expect(within(row).getAllByText('—')).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Edit Lounge' }));
    expect(within(screen.getByRole('dialog')).getByLabelText('Free')).toHaveValue('');
  });

  it('deletes a benefit, or keeps it on cancel', async () => {
    const api = mockApi({ [`GET ${M}/membership-plans`]: pageOf([free]), [`GET ${M}/membership-benefits`]: pageOf([events]), [`DELETE ${M}/membership-benefits/b1`]: null });
    renderPage(<Benefits title="Benefits" />, { session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete Events' }));
    expect(within(screen.getByRole('dialog')).getByText('Delete “Events” from every plan?')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete Events' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${M}/membership-benefits/b1`)[0]?.query.get('version')).toBe('2');
  });
});
