import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useRef, type ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../feedback/confirm.tsx';
import { ToastHost } from '../feedback/notify.tsx';
import { PortalContext } from '../context.ts';
import { deals, definition, session } from '../test/fixtures.ts';
import { mockApi, record, renderPage } from '../testing.tsx';
import { DataTable, type DataTableProps } from './DataTable.tsx';
import { ModuleDataTable, moduleColumns, moduleListQuery } from './moduleTable.tsx';
import type { DataColumn, FetchRows, TableQuery } from './model.ts';
import * as model from './model.ts';

type Lead = { id: string; name: string; stage: string; score: number; hot: boolean; due: string };
const columns: DataColumn<Lead>[] = [
  { field: 'name', header: 'Name', hideable: false },
  { field: 'stage', header: 'Stage', type: 'enum', options: [{ value: 'new', label: 'New' }, { value: 'won', label: 'Won' }] },
  { field: 'score', header: 'Score', type: 'number' },
  { field: 'hot', header: 'Hot', type: 'boolean' },
  { field: 'due', header: 'Due', type: 'date', hidden: true },
  { field: 'actions', header: 'Actions', type: 'actions', render: (row) => <button type="button">Call {row.name}</button> },
];
const leads: Lead[] = Array.from({ length: 30 }, (_, i) => ({
  id: `l${i + 1}`, name: `Lead ${String(i + 1).padStart(2, '0')}`, stage: i % 3 === 0 ? 'won' : 'new', score: i, hot: i % 2 === 0, due: `2026-01-${String((i % 28) + 1).padStart(2, '0')}`,
}));

const org = session.orgs[0]!;
function Wrap({ children }: Readonly<{ children: ReactNode }>) {
  return <PortalContext.Provider value={{ definition, session, org }}><ConfirmProvider>{children}<ToastHost /></ConfirmProvider></PortalContext.Provider>;
}
const show = (props: Partial<DataTableProps<Lead>> = {}) => render(
  <Wrap><DataTable<Lead> tableId="leads" ariaLabel="Leads" columns={columns} rows={leads} getRowId={(r) => r.id} savedViews={false} {...props} /></Wrap>,
);
const table = () => screen.getByRole('table', { name: 'Leads' });
const bodyRows = () => within(table()).getAllByRole('row').slice(1);
const names = () => bodyRows().map((r) => within(r).getAllByRole('cell')[1]?.textContent ?? '');

describe('DataTable (client rows)', () => {
  it('pages, sorts by type, hides columns and remembers them', async () => {
    localStorage.clear();
    const { unmount } = show({ defaultPageSize: 10 });
    expect(bodyRows()).toHaveLength(10);
    expect(screen.queryByRole('columnheader', { name: /Due/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Score' }));
    expect(within(bodyRows()[0]!).getByText('29')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Score' }));
    expect(within(bodyRows()[0]!).getByText('0')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Name' }));
    expect(within(bodyRows()[0]!).getByText('Lead 01')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Name' }));
    expect(within(bodyRows()[0]!).getByText('Lead 30')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Name' }));
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    expect(within(bodyRows()[0]!).getByText('Lead 11')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Columns' }));
    await userEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Due' }));
    await userEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Stage' }));
    await userEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Compact rows' }));
    await userEvent.keyboard('{Escape}');
    expect(screen.getByRole('columnheader', { name: /Due/ })).toBeInTheDocument();
    expect(screen.queryByRole('columnheader', { name: /Stage/ })).not.toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem('dashapp.table.leads')!)).toEqual({ hidden: ['stage'], pageSize: 10, compact: true, search: { wait: 300, mode: 'typing', ai: false } });
    unmount();
    show();
    expect(screen.getByRole('columnheader', { name: /Due/ })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(10);
    await userEvent.click(screen.getByRole('button', { name: 'Columns' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Reset columns' }));
    expect(screen.queryByRole('columnheader', { name: /Due/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: /Rows per page/ }));
    await userEvent.click(screen.getByRole('option', { name: '25' }));
    expect(bodyRows()).toHaveLength(25);
  });

  it('survives broken local storage and odd page sizes', () => {
    localStorage.setItem('dashapp.table.leads', '{');
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('full'); });
    show({ defaultPageSize: 7 });
    expect(bodyRows()).toHaveLength(25);
  });

  it('searches with a debounce and says when nothing matches', async () => {
    localStorage.clear();
    show({ emptyText: 'No leads yet.' });
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search' }), 'Lead 07');
    await waitFor(() => expect(bodyRows()).toHaveLength(1));
    await userEvent.clear(screen.getByRole('searchbox', { name: 'Search' }));
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search' }), 'zzz');
    expect(await screen.findByText('No rows match the search and filters.')).toBeInTheDocument();
  });

  it('shows the empty text, and no search box when not searchable', () => {
    show({ rows: [], emptyText: 'No leads yet.', searchable: false, exportFormats: [], selectable: true });
    expect(screen.getByText('No leads yet.')).toBeInTheDocument();
    expect(screen.queryByRole('searchbox')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Export' })).not.toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Select all rows on this page', hidden: true })).toBeInTheDocument();
  });

  it('filters by enum, number, boolean and date with chips', async () => {
    localStorage.clear();
    show({ selectable: true });
    await userEvent.click(screen.getByRole('button', { name: 'Filter by stage' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Won' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'New' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'New' }));
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(screen.getByRole('button', { name: 'Stage: Won' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Filter by stage (filtered)' })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(10);
    // Edit the chip: clearing it removes the filter.
    await userEvent.click(screen.getByRole('button', { name: 'Stage: Won' }));
    await userEvent.click(screen.getByRole('button', { name: 'Clear' }));
    expect(bodyRows()).toHaveLength(25);

    await userEvent.click(screen.getByRole('button', { name: 'Filter by score' }));
    await userEvent.type(screen.getByLabelText('Min'), '5');
    await userEvent.type(screen.getByLabelText('Max'), '9');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(screen.getByRole('button', { name: 'Score: 5 – 9' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Score: 5 – 9' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'Condition' }));
    await userEvent.click(screen.getByRole('option', { name: 'At least' }));
    await userEvent.type(screen.getByRole('spinbutton', { name: 'Value' }), '25');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(bodyRows()).toHaveLength(5);
    await userEvent.click(screen.getByRole('button', { name: 'Score ≥ 25' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'Condition' }));
    await userEvent.click(screen.getByRole('option', { name: 'Between' }));
    await userEvent.type(screen.getByLabelText('Min'), '28');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(screen.getByRole('button', { name: 'Score ≥ 28' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Score ≥ 28' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'Condition' }));
    await userEvent.click(screen.getByRole('option', { name: 'Between' }));
    await userEvent.type(screen.getByLabelText('Max'), '3');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(screen.getByRole('button', { name: 'Score ≤ 3' })).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Filter by hot' }));
    await userEvent.click(screen.getByRole('radio', { name: 'No' }));
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(screen.getByRole('button', { name: 'Hot: No' })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(2);
    // Removing a chip with its delete icon.
    fireEvent.click(within(screen.getByRole('button', { name: 'Hot: No' })).getByTestId('CancelIcon'));
    expect(screen.queryByRole('button', { name: 'Hot: No' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(bodyRows()).toHaveLength(25);
  });

  it('filters text and dates, keeps a one-sided date range, and drops an empty filter', async () => {
    localStorage.clear();
    const cols: DataColumn<Lead>[] = [...columns.slice(0, 4), { field: 'due', header: 'Due', type: 'date' }, { field: 'none', header: 'None', type: 'enum' }];
    show({ columns: cols });
    await userEvent.click(screen.getByRole('button', { name: 'Filter by name' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'Condition' }));
    await userEvent.click(screen.getByRole('option', { name: 'Is exactly' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Value' }), 'Lead 03');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(bodyRows()).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Name: Lead 03' }));
    await userEvent.clear(screen.getByRole('textbox', { name: 'Value' }));
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(screen.queryByRole('button', { name: /^Name: / })).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Filter by due' }));
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-01-20' } });
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    const chip = screen.getByRole('button', { name: /^Due ≥/ });
    await userEvent.click(chip);
    expect(screen.getByLabelText('From')).toHaveValue('2026-01-20');
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '' } });
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-01-02' } });
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    await userEvent.click(screen.getByRole('button', { name: /^Due ≤/ }));
    expect(screen.getByLabelText('To')).toHaveValue('2026-01-02');
    await userEvent.keyboard('{Escape}');

    await userEvent.click(screen.getByRole('button', { name: 'Filter by none' }));
    expect(screen.getByText('No values to pick.')).toBeInTheDocument();
  });

  it('opens rows on click and Enter, but not from controls inside them', async () => {
    const onRowClick = vi.fn();
    show({ onRowClick, rowLabel: (r) => r.name, rowTone: (r) => (r.hot ? 'good' : undefined), selectable: true });
    await userEvent.click(within(bodyRows()[0]!).getByText('Lead 01'));
    expect(onRowClick).toHaveBeenLastCalledWith(leads[0]);
    await userEvent.click(screen.getByRole('button', { name: 'Call Lead 02' }));
    expect(onRowClick).toHaveBeenCalledTimes(1);
    const row = screen.getByRole('row', { name: 'Open Lead 03' });
    fireEvent.keyDown(row, { key: 'Enter' });
    expect(onRowClick).toHaveBeenLastCalledWith(leads[2]);
    fireEvent.keyDown(row, { key: 'a' });
    fireEvent.keyDown(within(row).getByRole('checkbox'), { key: 'Enter' });
    expect(onRowClick).toHaveBeenCalledTimes(2);
    fireEvent.click(within(row).getAllByRole('cell')[0]!);
    expect(onRowClick).toHaveBeenCalledTimes(2);
  });

  it('selects rows, ranges with Shift, the page, all matching, and runs bulk actions', async () => {
    localStorage.clear();
    const run = vi.fn();
    const onSelectionChange = vi.fn();
    show({
      rowLabel: (r) => r.name,
      onSelectionChange,
      bulkActions: [
        { id: 'assign', label: 'Assign', run, keepSelection: true },
        { id: 'delete', label: 'Delete', destructive: true, confirm: (n) => `Delete ${n} leads?`, run, scopes: ['rows'] },
      ],
    });
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Lead 01' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select Lead 04' }), { shiftKey: true });
    expect(screen.getByText('4 selected')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select Lead 02' }), { shiftKey: true });
    expect(screen.getByText('1 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Lead 01' }));
    expect(screen.queryByRole('region', { name: 'Selection' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Lead 05' }));
    await userEvent.click(screen.getByRole('button', { name: 'Assign' }));
    expect(run).toHaveBeenLastCalledWith(expect.objectContaining({ kind: 'rows', ids: ['l5'], count: 1 }));
    expect(screen.getByText('1 selected')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    expect(await screen.findByRole('dialog', { name: 'Delete 1 leads?' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(run).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Selection' })).not.toBeInTheDocument());
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('checkbox', { name: 'Select all rows on this page' }));
    expect(screen.getByText('25 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Select all 30 matching' }));
    expect(screen.getByText('All 30 matching selected')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Assign' }));
    expect(run).toHaveBeenLastCalledWith(expect.objectContaining({ kind: 'all', count: 30 }));
    // The page box while all matching are selected clears everything.
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select all rows on this page' }));
    expect(screen.queryByRole('region', { name: 'Selection' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select all rows on this page' }));
    expect(screen.getByText('25 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select all rows on this page' }));
    expect(screen.queryByRole('region', { name: 'Selection' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Lead 01' }));
    await userEvent.click(screen.getByRole('button', { name: 'Clear selection' }));
    expect(onSelectionChange).toHaveBeenLastCalledWith(null);

    await userEvent.click(screen.getByRole('button', { name: 'Select rows by number…' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Select rows' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Select rows by number…' }));
    const dialog = screen.getByRole('dialog', { name: 'Select rows' });
    await userEvent.clear(within(dialog).getByLabelText('From row'));
    await userEvent.type(within(dialog).getByLabelText('From row'), '0');
    await userEvent.clear(within(dialog).getByLabelText('To row'));
    await userEvent.type(within(dialog).getByLabelText('To row'), '99');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Select' }));
    expect(within(dialog).getAllByText('A row from 1 to 30.')).toHaveLength(2);
    await userEvent.clear(within(dialog).getByLabelText('From row'));
    await userEvent.type(within(dialog).getByLabelText('From row'), '10');
    await userEvent.clear(within(dialog).getByLabelText('To row'));
    await userEvent.type(within(dialog).getByLabelText('To row'), '5');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Select' }));
    expect(within(dialog).getByText('Not before From.')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('To row'));
    await userEvent.type(within(dialog).getByLabelText('To row'), '26');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Select' }));
    expect(screen.getByText('Rows 10–26 selected (17)')).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Select Lead 10' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Select Lead 09' })).not.toBeChecked();
    await userEvent.click(screen.getByRole('button', { name: 'Assign' }));
    expect(run).toHaveBeenLastCalledWith(expect.objectContaining({ kind: 'range', from: 10, to: 26, count: 17 }));
  });

  it('shows a failed bulk action and keeps the selection', async () => {
    show({ bulkActions: [{ id: 'x', label: 'Break', confirm: 'Sure?', run: () => { throw new Error('Nope'); } }] });
    await userEvent.click(screen.getAllByRole('checkbox')[1]!);
    await userEvent.click(screen.getByRole('button', { name: 'Break' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Sure?' })).getByRole('button', { name: 'Break' }));
    expect(await screen.findByText('Nope')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(screen.getByText('Nope').closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close' }));
    expect(screen.getByText('1 selected')).toBeInTheDocument();
  });

  it('exports the page, the selection and all rows as CSV and Excel', async () => {
    localStorage.clear();
    const download = vi.spyOn(model, 'downloadBlob').mockImplementation(() => undefined);
    const xlsx = vi.spyOn(model, 'toXlsx').mockResolvedValue(new Blob(['x']));
    show({ selectable: true, maxExportRows: 20, exportName: 'My leads' });
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'CSV: this page (25)' }));
    await waitFor(() => expect(download).toHaveBeenCalledTimes(1));
    expect(download.mock.calls[0]![1]).toMatch(/^my-leads-.*\.csv$/);
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select l1' }));
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Excel: selected rows (1)' }));
    await waitFor(() => expect(xlsx).toHaveBeenCalledWith([leads[0]], expect.any(Array), 'My leads'));
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'CSV: all 30 matching' }));
    expect(await screen.findByText('Only the first 20 rows were exported.')).toBeInTheDocument();
    xlsx.mockRejectedValueOnce(new Error('disk full'));
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Excel: this page (25)' }));
    await waitFor(() => expect(xlsx).toHaveBeenCalledTimes(2));
  });

  it('prints the page as a PDF, with the notes above', async () => {
    localStorage.clear();
    const print = vi.spyOn(model, 'printHtml').mockImplementation(() => undefined);
    show({ exportFormats: ['pdf'], exportName: 'My leads', exportNotes: ['Total: 30'] });
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'PDF: this page (25)' }));
    await waitFor(() => expect(print).toHaveBeenCalledTimes(1));
    expect(print.mock.calls[0]![0]).toContain('<h1>My leads</h1><p>Total: 30</p>');
  });
});

describe('DataTable (server rows)', () => {
  const server = (total = 60) => {
    const calls: TableQuery[] = [];
    const fetchRows = vi.fn<FetchRows<Lead>>(async (query) => {
      calls.push(query);
      const start = (query.page - 1) * query.pageSize;
      return { rows: leads.concat(leads).slice(start, Math.min(total, start + query.pageSize)).map((l, i) => ({ ...l, id: `s${start + i}` })), total };
    });
    return { fetchRows, calls };
  };

  it('asks the server for each page, sort, filter and search, with external filters', async () => {
    const { fetchRows, calls } = server();
    const onQueryChange = vi.fn();
    show({ rows: undefined, fetchRows, externalFilters: [{ field: 'stage', op: 'eq', value: 'new' }], onQueryChange, defaultSort: { field: 'name', dir: 'asc' } });
    expect(screen.getByLabelText('Loading rows')).toBeInTheDocument();
    await waitFor(() => expect(bodyRows()).toHaveLength(25));
    expect(calls[0]).toMatchObject({ page: 1, pageSize: 25, sort: { field: 'name', dir: 'asc' }, filters: [{ field: 'stage', op: 'eq', value: 'new' }] });
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(calls.at(-1)!.page).toBe(2));
    expect(onQueryChange).toHaveBeenLastCalledWith(expect.objectContaining({ page: 2 }), 60);
  });

  it('shows errors with a retry, and steps back from a page past the end', async () => {
    localStorage.clear();
    let fail = true;
    let total = 60;
    const fetchRows = vi.fn<FetchRows<Lead>>(async (query) => {
      if (fail) throw new Error('Server down');
      const start = (query.page - 1) * query.pageSize;
      return { rows: leads.slice(0, Math.max(0, Math.min(25, total - start))), total };
    });
    const ref: { current: (() => void) | null } = { current: null };
    function WithRef() {
      const refetch = useRef<(() => void) | null>(null);
      ref.current = () => refetch.current?.();
      return <DataTable<Lead> tableId="srv" ariaLabel="Leads" columns={columns} fetchRows={fetchRows} getRowId={(r) => r.id} savedViews={false} refetchRef={refetch} />;
    }
    render(<Wrap><WithRef /></Wrap>);
    expect(await screen.findByText('Server down')).toBeInTheDocument();
    fail = false;
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(bodyRows()).toHaveLength(25));
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    await waitFor(() => expect(fetchRows.mock.calls.at(-1)![0].page).toBe(3));
    total = 30;
    act(() => ref.current!());
    await waitFor(() => expect(fetchRows.mock.calls.at(-1)![0].page).toBe(2));
  });

  it('exports every matching row through the server', async () => {
    const { fetchRows } = server(130);
    const download = vi.spyOn(model, 'downloadBlob').mockImplementation(() => undefined);
    show({ rows: undefined, fetchRows });
    await waitFor(() => expect(bodyRows()).toHaveLength(25));
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'CSV: all 130 matching' }));
    await waitFor(() => expect(download).toHaveBeenCalledTimes(1));
    expect(fetchRows.mock.calls.filter(([q]) => q.pageSize === 100)).toHaveLength(2);
  });

  it('ignores an answer that comes after the table is gone', async () => {
    let answer: (page: { rows: Lead[]; total: number }) => void = () => undefined;
    const fetchRows = vi.fn<FetchRows<Lead>>(() => new Promise((resolve) => { answer = resolve; }));
    const { unmount } = show({ rows: undefined, fetchRows });
    unmount();
    await act(async () => answer({ rows: [], total: 0 }));
    const failing = vi.fn<FetchRows<Lead>>(() => Promise.reject(new Error('late')));
    const second = show({ rows: undefined, fetchRows: failing });
    second.unmount();
  });
});

type StoredView = { id: string; table: string; name: string; state: unknown; isDefault: boolean; version: number; createdAt: string; updatedAt: string };

/** The engine's saved views of the table `leads`, kept in memory as the engine keeps them. */
function viewsServer(initial: Array<Partial<StoredView> & { id: string; name: string; state: unknown }> = []) {
  const views: StoredView[] = initial.map((v) => ({ table: 'leads', isDefault: false, version: 1, createdAt: '', updatedAt: '', ...v }));
  const base = '/api/o/acme/views/leads';
  const routes = (view: StoredView) => {
    api.set(`PUT ${base}/${view.id}`, (call: { body: unknown }) => {
      const patch = call.body as Partial<StoredView>;
      if (patch.isDefault) views.forEach((v) => { v.isDefault = false; });
      Object.assign(view, patch, { version: view.version + 1 });
      return view;
    });
    api.set(`DELETE ${base}/${view.id}`, () => {
      views.splice(views.indexOf(view), 1);
      return new Response(null, { status: 204 });
    });
  };
  let made = 0;
  const api = mockApi({
    [`GET ${base}`]: () => ({ items: [...views].sort((a, b) => Number(b.isDefault) - Number(a.isDefault)) }),
    [`POST ${base}`]: (call: { body: unknown }) => {
      made += 1;
      const view: StoredView = { table: 'leads', isDefault: false, version: 1, createdAt: '', updatedAt: '', ...(call.body as { name: string; state: unknown }), id: `view-${made}` };
      views.push(view);
      routes(view);
      return { status: 201, body: view };
    },
  });
  views.forEach(routes);
  return { api, views, base };
}

function captureToasts() {
  const messages: string[] = [];
  const listen = (event: Event) => messages.push((event as CustomEvent<{ message: string }>).detail.message);
  window.addEventListener('dashapp:notify', listen);
  return { messages, stop: () => window.removeEventListener('dashapp:notify', listen) };
}

describe('DataTable saved views', () => {
  it('says when there are no saved views, and exports all rows of the browser', async () => {
    localStorage.clear();
    viewsServer();
    const download = vi.spyOn(model, 'downloadBlob').mockImplementation(() => undefined);
    show({ savedViews: true });
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Views' }));
    expect(screen.getByRole('menuitem', { name: 'No saved views yet' })).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'CSV: all 30 matching' }));
    await waitFor(() => expect(download).toHaveBeenCalledTimes(1));
    expect(screen.queryByText(/rows were exported/)).not.toBeInTheDocument();
  });

  it('saves, applies, updates, makes default, deletes and resets views', async () => {
    localStorage.clear();
    const { api, base } = viewsServer([{ id: 'other', name: 'Other', state: {} }]);
    show({ savedViews: true });
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Views' }));
    expect(await screen.findByRole('menuitem', { name: 'Other' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('menuitem', { name: 'Save current view as…' }));
    const dialog = screen.getByRole('dialog', { name: 'Save view' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save view' }));
    expect(within(dialog).getByText('Give the view a name.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByRole('textbox', { name: 'Name' }), 'x'.repeat(61));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save view' }));
    expect(within(dialog).getByText('Keep the name under 60 characters.')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByRole('textbox', { name: 'Name' }));
    await userEvent.type(within(dialog).getByRole('textbox', { name: 'Name' }), 'Hot ones');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save view' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Saved views: Hot ones' })).toBeInTheDocument());
    expect(api.to(`POST ${base}`)[0]!.body).toMatchObject({ name: 'Hot ones', state: { search: '', filters: [], pageSize: 25 } });

    // Change the view: it shows as changed and can be updated.
    await userEvent.click(screen.getByRole('button', { name: 'Score' }));
    expect(screen.getByRole('button', { name: 'Saved views: Hot ones (changed)' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Hot ones (changed)' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Update “Hot ones”' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Saved views: Hot ones' })).toBeInTheDocument());
    expect(api.to(`PUT ${base}/view-1`)[0]!.body).toMatchObject({ state: { sort: { field: 'score' } }, version: 1 });

    // Open it by default, then stop.
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Hot ones' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Open by default' }));
    await waitFor(() => expect(api.to(`PUT ${base}/view-1`)).toHaveLength(2));
    expect(api.to(`PUT ${base}/view-1`)[1]!.body).toEqual({ isDefault: true, version: 2 });
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Hot ones' }));
    expect(await screen.findByText('Opens by default')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('menuitem', { name: 'Stop opening by default' }));
    await waitFor(() => expect(api.to(`PUT ${base}/view-1`)[2]!.body).toEqual({ isDefault: false, version: 3 }));

    // A second name that clashes is refused.
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Hot ones' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Save current view as…' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'hot ONES');
    await userEvent.click(screen.getByRole('button', { name: 'Save view' }));
    expect(screen.getByText('A view with that name exists.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // Reset, then apply the saved view again.
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Hot ones' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Reset to default' }));
    expect(screen.getByRole('button', { name: 'Saved views: Views' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Views' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Hot ones' }));
    expect(within(bodyRows()[0]!).getByText('29')).toBeInTheDocument();

    // Delete asks first.
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Hot ones' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Delete “Hot ones”' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete the view “Hot ones”?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Saved views: Hot ones' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Delete “Hot ones”' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Saved views: Views' })).toBeInTheDocument());
    expect(api.to(`DELETE ${base}/view-1`)).toHaveLength(1);
  });

  it('opens the default view with its missing parts filled, skips unusable ones, and reports failed changes', async () => {
    localStorage.clear();
    const { api, base } = viewsServer([
      { id: 'bad', name: 'Bad', state: 'not a view' },
      { id: 'old', name: 'Old', isDefault: true, state: { filters: [{ field: 'gone', op: 'eq', value: 'x' }, { field: 'hot', op: 'is_true' }] } },
    ]);
    api.set(`PUT ${base}/old`, { status: 500, body: { error: 'down' } });
    api.set(`DELETE ${base}/old`, { status: 500, body: { error: 'down' } });
    api.set(`POST ${base}`, { status: 422, body: { error: 'Too many views.', fields: { name: 'Too many views.' } } });
    const toasts = captureToasts();
    show({ savedViews: true });
    expect(await screen.findByRole('button', { name: 'Saved views: Old' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Hot: Yes' })).toBeInTheDocument();
    expect(screen.queryByText(/gone/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Old' }));
    expect(screen.queryByRole('menuitem', { name: 'Bad' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('menuitem', { name: 'Stop opening by default' }));
    await waitFor(() => expect(toasts.messages).toEqual(['Could not update the view: down']));

    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Old' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Delete “Old”' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(toasts.messages.at(-1)).toBe('Could not delete the view: down'));
    expect(await screen.findByRole('button', { name: 'Saved views: Old' })).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Saved views: Old' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Save current view as…' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'New');
    await userEvent.click(screen.getByRole('button', { name: 'Save view' }));
    expect(await within(screen.getByRole('dialog', { name: 'Save view' })).findByText('Too many views.')).toBeInTheDocument();
    toasts.stop();
  });
});

describe('ModuleDataTable', () => {
  it('builds columns and the engine query from a module', () => {
    const cols = moduleColumns({ ...deals, fields: [...deals.fields, { key: 'owner', label: 'Owner', type: 'ref', module: 'people' }, { key: 'doc', label: 'Doc', type: 'file' }, { key: 'tags', label: 'Tags', type: 'tags', list: true }] });
    expect(cols.map((c) => c.field)).toEqual(['name', 'stage', 'value', 'hot', 'owner', 'tags', 'updatedAt']);
    const owner = cols.find((c) => c.field === 'owner')!;
    expect(owner.sortable).toBe(false);
    expect(owner.exportValue!(record({}, { refs: { owner: { id: 'p', title: 'Asha', deleted: false } } }))).toBe('Asha');
    expect(owner.exportValue!(record({}))).toBeNull();
    expect(cols[0]!.value!(record({ name: 'Big' }))).toBe('Big');
    expect(cols.find((c) => c.field === 'stage')).toMatchObject({ type: 'enum', filterable: true, hidden: false });
    expect(cols.find((c) => c.field === 'hot')).toMatchObject({ type: 'boolean', filterable: true, hidden: true });
    expect(cols.find((c) => c.field === 'value')).toMatchObject({ align: 'right' });
    expect(cols.find((c) => c.field === 'tags')).toMatchObject({ sortable: false });
    const q = (filters: TableQuery['filters'], pageSize = 25): string => moduleListQuery({ search: ' x ', page: 2, pageSize, sort: { field: 'name', dir: 'asc' }, filters });
    expect(q([{ field: 'hot', op: 'is_true' }, { field: 'stage', op: 'in', values: ['won'] }])).toBe('q=x&f.hot=true&f.stage=won&sort=name&dir=asc&page=2&pageSize=25');
    expect(q([{ field: 'hot', op: 'is_false' }, { field: 'stage', op: 'eq', value: 'new' }, { field: 'a', op: 'eq' }, { field: 'b', op: 'in' }, { field: 'c', op: 'contains', value: 'z' }], 7)).toBe('q=x&f.hot=false&f.stage=new&sort=name&dir=asc&page=2&pageSize=100');
    expect(moduleListQuery({ search: '', page: 1, pageSize: 10, sort: null, filters: [] })).toBe('page=1&pageSize=10');
  });

  it('lists a module\'s records from the engine', async () => {
    localStorage.clear();
    const api = mockApi({
      'GET /api/o/acme/m/deals': { items: [record({ name: 'Big deal', stage: 'won', value: 10 }), record({ stage: 'new' }, { id: 'r2' })], total: 2, page: 1, pageSize: 25 },
      'GET /api/o/acme/views/deals': { items: [] },
    });
    const onRowClick = vi.fn();
    renderPage(<ModuleDataTable module={deals} tableId="deals" onRowClick={onRowClick} />);
    expect(await screen.findByText('Big deal')).toBeInTheDocument();
    expect(api.to('GET /api/o/acme/m/deals')[0]!.query.get('sort')).toBe('updatedAt');
    expect(screen.getByRole('table', { name: 'Deals' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('row', { name: 'Open r2' }));
    expect(onRowClick).toHaveBeenCalledWith(expect.objectContaining({ id: 'r2' }));
  });

  it('takes a label, a default sort and a column change', async () => {
    mockApi({ 'GET /api/o/acme/m/deals': { items: [], total: 0, page: 1, pageSize: 25 } });
    renderPage(<ModuleDataTable module={deals} tableId="deals2" ariaLabel="All deals" savedViews={false} defaultSort={{ field: 'name', dir: 'asc' }} columns={(cols) => cols.filter((c) => c.field !== 'updatedAt')} />);
    expect(await screen.findByRole('table', { name: 'All deals' })).toBeInTheDocument();
    expect(screen.queryByRole('columnheader', { name: /Updated/ })).not.toBeInTheDocument();
  });
});
