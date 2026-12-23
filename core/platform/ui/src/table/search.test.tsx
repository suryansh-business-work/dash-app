import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { PortalContext } from '../context.ts';
import { ConfirmProvider } from '../feedback/confirm.tsx';
import { ToastHost } from '../feedback/notify.tsx';
import { definition, session } from '../test/fixtures.ts';
import { mockApi } from '../testing.tsx';
import { DataTable, type DataTableProps } from './DataTable.tsx';
import type { DataColumn } from './model.ts';
import { DEFAULT_SEARCH, mergeFilters, searchSettingsOf } from './search.ts';

type Lead = { id: string; name: string; stage: string; hot: boolean };
const columns: DataColumn<Lead>[] = [
  { field: 'name', header: 'Name' },
  { field: 'stage', header: 'Stage', type: 'enum', options: [{ value: 'new', label: 'New' }, { value: 'won', label: 'Won' }] },
  { field: 'hot', header: 'Hot', type: 'boolean' },
  { field: 'note', header: 'Note', filterable: false },
  { field: 'actions', header: 'Actions', type: 'actions', render: () => null },
];
const leads: Lead[] = [
  { id: 'l1', name: 'Asha', stage: 'won', hot: true },
  { id: 'l2', name: 'Ravi', stage: 'new', hot: false },
  { id: 'l3', name: 'Meera', stage: 'won', hot: false },
];
const FILTERS = 'POST /api/o/acme/search/filters';
const org = session.orgs[0]!;

function show(props: Partial<DataTableProps<Lead>> = {}, inOrg = true) {
  const table = <DataTable<Lead> tableId="leads" ariaLabel="Leads" columns={columns} rows={leads} getRowId={(r) => r.id} savedViews={false} {...props} />;
  const wrap = (children: ReactNode) => (inOrg ? <PortalContext.Provider value={{ definition, session, org }}>{children}</PortalContext.Provider> : children);
  return render(<ConfirmProvider>{wrap(table)}<ToastHost /></ConfirmProvider>);
}
const names = () => within(screen.getByRole('table', { name: 'Leads' })).getAllByRole('row').slice(1).map((r) => within(r).getAllByRole('cell')[0]?.textContent);
const box = () => screen.getByRole('searchbox', { name: 'Search' });
const stored = () => JSON.parse(localStorage.getItem('dashapp.table.leads')!).search as unknown;

async function settings() {
  await userEvent.click(screen.getByRole('button', { name: 'Search settings' }));
  return screen.findByRole('group', { name: 'Search settings' });
}
async function choose(group: HTMLElement, label: string, option: string) {
  await userEvent.click(within(group).getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
}
const close = () => userEvent.keyboard('{Escape}');

describe('Table search settings', () => {
  it('reads settings kept by an older or a broken release as the defaults', () => {
    expect(searchSettingsOf(undefined)).toEqual(DEFAULT_SEARCH);
    expect(searchSettingsOf('x')).toEqual(DEFAULT_SEARCH);
    expect(searchSettingsOf({ wait: 250, mode: 'later', ai: 'yes' })).toEqual(DEFAULT_SEARCH);
    expect(searchSettingsOf({ wait: 800, mode: 'enter', ai: true })).toEqual({ wait: 800, mode: 'enter', ai: true });
  });

  it('lets the filters read by the AI replace those of the same columns', () => {
    expect(mergeFilters([{ field: 'stage', op: 'eq', value: 'new' }, { field: 'hot', op: 'is_true' }], [{ field: 'stage', op: 'in', values: ['won'] }]))
      .toEqual([{ field: 'hot', op: 'is_true' }, { field: 'stage', op: 'in', values: ['won'] }]);
  });

  it('searches on Enter or the search button only, when the person chose so, and remembers it', async () => {
    localStorage.clear();
    const { unmount } = show();
    let group = await settings();
    expect(within(group).getByRole('combobox', { name: 'Wait after the last key' })).not.toHaveAttribute('aria-disabled');
    await choose(group, 'Wait after the last key', '1 s');
    expect(stored()).toEqual({ wait: 1000, mode: 'typing', ai: false });
    await choose(group, 'Search', 'When I press Enter');
    expect(within(group).getByRole('combobox', { name: 'Wait after the last key' })).toHaveAttribute('aria-disabled', 'true');
    await close();
    fireEvent.change(box(), { target: { value: 'Asha' } });
    await new Promise((r) => { setTimeout(r, 1100); });
    expect(names()).toHaveLength(3);
    fireEvent.keyDown(box(), { key: 'a' });
    fireEvent.keyDown(box(), { key: 'Enter' });
    await waitFor(() => expect(names()).toEqual(['Asha']));
    fireEvent.change(box(), { target: { value: 'Ravi' } });
    await userEvent.click(screen.getByRole('button', { name: 'Search now' }));
    await waitFor(() => expect(names()).toEqual(['Ravi']));
    unmount();
    // Kept for the next visit.
    show();
    expect(stored()).toEqual({ wait: 1000, mode: 'enter', ai: false });
    expect(screen.getByRole('button', { name: 'Search now' })).toBeInTheDocument();
  });

  it('turns a sentence into the table’s filters with the AI', async () => {
    localStorage.clear();
    const api = mockApi({ [FILTERS]: { search: '', filters: [{ field: 'stage', op: 'eq', value: 'won' }], summary: 'Won leads.' } });
    show({ initialFilters: [{ field: 'stage', op: 'eq', value: 'new' }, { field: 'hot', op: 'is_false' }] });
    const group = await settings();
    await userEvent.click(within(group).getByRole('switch', { name: 'Search with AI' }));
    expect(within(group).getByRole('combobox', { name: 'Search' })).toHaveAttribute('aria-disabled', 'true');
    await close();
    expect(box()).toHaveAttribute('placeholder', 'Describe the rows you want');
    fireEvent.change(box(), { target: { value: 'leads we won' } });
    fireEvent.keyDown(box(), { key: 'Enter' });
    expect(await screen.findByText('AI: Won leads.')).toBeInTheDocument();
    await waitFor(() => expect(names()).toEqual(['Meera']));
    expect(box()).toHaveValue('');
    expect(api.to(FILTERS)[0]?.body).toEqual({
      table: 'Leads', text: 'leads we won',
      columns: [
        { field: 'name', label: 'Name', type: 'text', options: [] },
        { field: 'stage', label: 'Stage', type: 'enum', options: [{ value: 'new', label: 'New' }, { value: 'won', label: 'Won' }] },
        { field: 'hot', label: 'Hot', type: 'boolean', options: [] },
      ],
    });
    await userEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(screen.queryByText('AI: Won leads.')).not.toBeInTheDocument();
    // Words the AI left are searched; no summary is no line.
    api.set(FILTERS, { search: 'Ravi', filters: [], summary: '' });
    fireEvent.change(box(), { target: { value: 'someone called Ravi' } });
    await userEvent.click(screen.getByRole('button', { name: 'Search with AI' }));
    await waitFor(() => expect(names()).toEqual(['Ravi']));
    expect(box()).toHaveValue('Ravi');
  });

  it('searches the words when the AI fails, reads nothing, or is given too little', async () => {
    localStorage.setItem('dashapp.table.leads', JSON.stringify({ search: { wait: 300, mode: 'typing', ai: true } }));
    const api = mockApi({ [FILTERS]: { status: 502, body: { error: 'No AI provider is set up.' } } });
    show();
    fireEvent.change(box(), { target: { value: 'Meera' } });
    fireEvent.keyDown(box(), { key: 'Enter' });
    expect(await screen.findByText('The AI search did not work, so the words were searched instead.')).toBeInTheDocument();
    await waitFor(() => expect(names()).toEqual(['Meera']));
    api.set(FILTERS, { search: '', filters: [], summary: 'Nothing.' });
    fireEvent.change(box(), { target: { value: 'Asha' } });
    fireEvent.keyDown(box(), { key: 'Enter' });
    await waitFor(() => expect(names()).toEqual(['Asha']));
    expect(api.to(FILTERS)).toHaveLength(2);
    fireEvent.change(box(), { target: { value: 'vi' } });
    fireEvent.keyDown(box(), { key: 'Enter' });
    await waitFor(() => expect(names()).toEqual(['Ravi']));
    expect(api.to(FILTERS)).toHaveLength(2);
  });

  it('offers no AI search outside an organization or when the page turns it off', async () => {
    localStorage.setItem('dashapp.table.leads', JSON.stringify({ search: { wait: 300, mode: 'typing', ai: true } }));
    const { unmount } = show({}, false);
    let group = await settings();
    expect(within(group).queryByRole('switch', { name: 'Search with AI' })).not.toBeInTheDocument();
    await close();
    fireEvent.change(box(), { target: { value: 'Asha' } });
    await waitFor(() => expect(names()).toEqual(['Asha']));
    unmount();
    show({ aiSearch: false });
    group = await settings();
    expect(within(group).queryByRole('switch', { name: 'Search with AI' })).not.toBeInTheDocument();
  });
});
