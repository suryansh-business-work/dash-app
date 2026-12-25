import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { mockApi, record } from '../testing.tsx';
import { deals, session } from '../test/fixtures.ts';
import type { BoardColumn, Field, Module, RecordPage, Sort } from '../types.ts';
import { filterFields, ModuleToolbar } from './ModuleToolbar.tsx';
import { RecordBoard } from './RecordBoard.tsx';
import { RecordDialog } from './RecordDialog.tsx';
import { isSortable, nextSort, RecordTable, tableColumns } from './RecordTable.tsx';

const apps = session.apps;

describe('ModuleToolbar', () => {
  const props = () => ({
    module: deals, query: '', onQuery: vi.fn(), filters: {} as Record<string, string>, onFilter: vi.fn(),
    deleted: false, onDeleted: vi.fn(), view: 'table' as const, onView: vi.fn(), onCreate: vi.fn(),
  });

  it('offers select, multiselect and boolean filter fields only', () => {
    const module: Module = {
      ...deals,
      fields: [
        ...deals.fields,
        { key: 'm', label: 'M', type: 'multiselect', filter: true },
        { key: 't', label: 'T', type: 'text', filter: true },
        { key: 's', label: 'S', type: 'select' },
      ],
    };
    expect(filterFields(module).map((f) => f.key)).toEqual(['stage', 'hot', 'm']);
  });

  it('searches, filters, shows deleted, switches view and creates', async () => {
    const p = props();
    render(<ModuleToolbar {...p} filters={{ stage: 'won' }} />);
    fireEvent.change(screen.getByRole('textbox', { name: 'Search Deals' }), { target: { value: 'big' } });
    expect(p.onQuery).toHaveBeenCalledWith('big');
    expect(screen.getByPlaceholderText('Search deals')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('combobox', { name: 'Hot' }));
    expect(screen.getByRole('option', { name: 'All' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'Yes' }));
    expect(p.onFilter).toHaveBeenCalledWith('hot', 'true');
    expect(screen.getByRole('combobox', { name: 'Stage' })).toHaveTextContent('Won');

    await userEvent.click(screen.getByRole('button', { name: 'Show deleted' }));
    expect(p.onDeleted).toHaveBeenCalledWith(true);

    await userEvent.click(screen.getByRole('button', { name: 'Board view' }));
    expect(p.onView).toHaveBeenCalledWith('board');
    await userEvent.click(screen.getByRole('button', { name: 'Table view' }));
    expect(p.onView).toHaveBeenCalledTimes(1);

    await userEvent.click(screen.getByRole('button', { name: 'New deal' }));
    expect(p.onCreate).toHaveBeenCalled();
  });

  it('hides search, the view switch and New when they do not apply', () => {
    const plain: Module = { ...deals, boardField: undefined, fields: [{ key: 'name', label: 'Name', type: 'text' }, { key: 'k', label: 'Kind', type: 'select', filter: true }] };
    const { onCreate: _, ...p } = props();
    const { rerender } = render(<ModuleToolbar {...p} module={plain} />);
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'View' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /New/ })).not.toBeInTheDocument();
    rerender(<ModuleToolbar {...props()} deleted />);
    expect(screen.getByRole('button', { name: 'Show deleted' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByRole('group', { name: 'View' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New deal' })).toBeDisabled();
  });

  it('lists no options for a select filter without options', async () => {
    const plain: Module = { ...deals, fields: [{ key: 'k', label: 'Kind', type: 'select', filter: true }] };
    render(<ModuleToolbar {...props()} module={plain} />);
    await userEvent.click(screen.getByRole('combobox', { name: 'Kind' }));
    expect(screen.getAllByRole('option')).toHaveLength(1);
  });
});

describe('RecordBoard', () => {
  const columns: BoardColumn[] = [
    { value: 'new', label: 'New', total: 3, items: [record({ name: 'Alpha', stage: 'new', value: 10 }, { source: 'hr.people:1' })] },
    { value: 'won', label: 'Won', total: 0, items: [] },
    { value: '', label: 'No stage', total: 1, items: [record({ name: '  ', stage: null }, { id: 'r2', refs: {} })] },
  ];

  it('shows columns with counts, cards, details and what is left out', async () => {
    const onOpen = vi.fn();
    render(<RecordBoard module={deals} columns={columns} apps={apps} onOpen={onOpen} />);
    const fresh = screen.getByRole('region', { name: 'New: 3' });
    expect(within(fresh).getByText('Alpha')).toBeInTheDocument();
    expect(within(fresh).getByText('from HR')).toBeInTheDocument();
    expect(within(fresh).getByText('Value')).toBeInTheDocument();
    expect(within(fresh).getByText('2 more; use the table to see all.')).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Won: 0' })).getByText('Nothing here.')).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'No stage: 1' })).getByText('Untitled deal')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Move/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByText('Alpha'));
    expect(onOpen).toHaveBeenCalledWith(columns[0]!.items[0]);
  });

  it('moves a card to another column with the Move to menu', async () => {
    const onMove = vi.fn();
    render(<RecordBoard module={deals} columns={columns} apps={apps} onOpen={vi.fn()} onMove={onMove} />);
    await userEvent.click(screen.getByRole('button', { name: 'Move Alpha' }));
    const menu = screen.getByRole('menu');
    expect(within(menu).queryByRole('menuitem', { name: 'New' })).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: 'No stage' })).not.toBeInTheDocument();
    await userEvent.click(within(menu).getByRole('menuitem', { name: 'Won' }));
    expect(onMove).toHaveBeenCalledWith(columns[0]!.items[0], 'won');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Move Deal' }));
    expect(within(screen.getByRole('menu')).getByRole('menuitem', { name: 'New' })).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    expect(onMove).toHaveBeenCalledTimes(1);
  });

  it('offers every column of a module without a board field', async () => {
    const plain: Module = { ...deals, boardField: undefined };
    render(<RecordBoard module={plain} columns={columns} apps={apps} onOpen={vi.fn()} onMove={vi.fn()} />);
    await userEvent.click(screen.getByRole('button', { name: 'Move Alpha' }));
    expect(screen.getAllByRole('menuitem').map((item) => item.textContent)).toEqual(['Move to', 'New', 'Won']);
  });
});

describe('RecordTable', () => {
  const page: RecordPage = {
    items: [
      record({ name: 'Alpha', stage: 'won', value: 10 }, { source: 'hr.people:1', deletedAt: '2026-12-03T10:00:00Z' }),
      record({ name: 'Beta', stage: 'new' }, { id: 'r2', refs: {} }),
    ],
    total: 30, page: 2, pageSize: 10,
  };
  const props = (deleted = false) => ({
    module: deals, page, apps, sort: { field: 'name', dir: 'asc' } as Sort, onSort: vi.fn(), onPage: vi.fn(),
    onOpen: vi.fn(), onDelete: vi.fn(), onRestore: vi.fn(), deleted,
  });

  it('builds columns: title first, list fields after, at most seven', () => {
    const many: Module = { ...deals, titleField: 'missing', fields: Array.from({ length: 9 }, (_, i): Field => ({ key: `f${i}`, label: `F${i}`, type: 'text', list: true })) };
    expect(tableColumns(many).map((f) => f.key)).toEqual(['f0', 'f1', 'f2', 'f3', 'f4', 'f5', 'f6']);
    expect(tableColumns(deals).map((f) => f.key)).toEqual(['name', 'stage', 'value']);
    expect(isSortable({ key: 't', label: 'T', type: 'tags' })).toBe(false);
    expect(isSortable({ key: 'l', label: 'L', type: 'longtext' })).toBe(false);
    expect(isSortable({ key: 'n', label: 'N', type: 'number' })).toBe(true);
    expect(nextSort({ field: 'name', dir: 'asc' }, 'name')).toEqual({ field: 'name', dir: 'desc' });
    expect(nextSort({ field: 'name', dir: 'desc' }, 'name')).toEqual({ field: 'name', dir: 'asc' });
    expect(nextSort({ field: 'name', dir: 'asc' }, 'value')).toEqual({ field: 'value', dir: 'asc' });
  });

  it('hides the Actions header in a 1px box, so it cannot widen or scroll the table', () => {
    render(<RecordTable {...props()} />);
    // In sx a bare 1 means 100%: a full-size absolute span made the table scroll sideways and down.
    const label = screen.getByText('Actions');
    expect(getComputedStyle(label).width).toBe('1px');
    expect(getComputedStyle(label).height).toBe('1px');
  });

  it('sorts, opens, deletes and pages', async () => {
    const p = props();
    render(<RecordTable {...p} />);
    const table = screen.getByRole('table', { name: 'Deals' });
    expect(within(table).getByRole('columnheader', { name: /Name/ })).toHaveAttribute('aria-sort', 'ascending');
    expect(within(table).getByText('from HR')).toBeInTheDocument();
    await userEvent.click(within(table).getByRole('button', { name: /Name/ }));
    expect(p.onSort).toHaveBeenCalledWith({ field: 'name', dir: 'desc' });
    await userEvent.click(within(table).getByRole('button', { name: /Updated/ }));
    expect(p.onSort).toHaveBeenLastCalledWith({ field: 'updatedAt', dir: 'asc' });

    await userEvent.click(within(table).getByText('Beta'));
    expect(p.onOpen).toHaveBeenCalledWith(page.items[1]);
    const row = within(table).getByRole('row', { name: 'Open Beta' });
    row.focus();
    await userEvent.keyboard('{ArrowDown}{Enter}');
    expect(p.onOpen).toHaveBeenCalledTimes(2);
    await userEvent.click(within(table).getAllByRole('button', { name: 'Delete deal' })[0]!);
    expect(p.onDelete).toHaveBeenCalledWith(page.items[0]);
    expect(p.onOpen).toHaveBeenCalledTimes(2);

    await userEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    expect(p.onPage).toHaveBeenCalledWith(3, 10);
    await userEvent.click(screen.getByRole('combobox', { name: /Rows per page/ }));
    await userEvent.click(screen.getByRole('option', { name: '50' }));
    expect(p.onPage).toHaveBeenLastCalledWith(1, 50);
  });

  it('restores deleted records and does not open them', async () => {
    const p = props(true);
    render(<RecordTable {...p} />);
    await userEvent.click(screen.getByText('Beta'));
    expect(p.onOpen).not.toHaveBeenCalled();
    await userEvent.click(screen.getAllByRole('button', { name: 'Restore deal' })[1]!);
    expect(p.onRestore).toHaveBeenCalledWith(page.items[1]);
    expect(screen.queryByRole('button', { name: 'Delete deal' })).not.toBeInTheDocument();
  });

  it('shows no action buttons without handlers', () => {
    const { onDelete: _d, onRestore: _r, ...p } = props();
    const { rerender } = render(<RecordTable {...p} />);
    expect(screen.queryByRole('button', { name: /Delete|Restore/ })).not.toBeInTheDocument();
    rerender(<RecordTable {...p} deleted />);
    expect(screen.queryByRole('button', { name: /Delete|Restore/ })).not.toBeInTheDocument();
  });

  it('does not offer sorting on list columns', () => {
    const tagged: Module = { ...deals, fields: [...deals.fields, { key: 'tags', label: 'Tags', type: 'tags', list: true }] };
    render(<RecordTable {...props()} module={tagged} />);
    const header = screen.getByRole('columnheader', { name: 'Tags' });
    expect(within(header).queryByRole('button')).not.toBeInTheDocument();
    expect(within(screen.getByRole('columnheader', { name: /Stage/ })).getByRole('button')).toBeInTheDocument();
  });

  it('says when there is nothing to show', () => {
    const empty: RecordPage = { items: [], total: 0, page: 0, pageSize: 25 };
    const { rerender } = render(<RecordTable {...props()} page={empty} />);
    expect(screen.getByText('No deals yet. Create one with “New deal”.')).toBeInTheDocument();
    rerender(<RecordTable {...props(true)} page={empty} />);
    expect(screen.getByText('No deleted deals.')).toBeInTheDocument();
  });
});

describe('RecordDialog', () => {
  const existing = record({ name: 'Big deal', stage: 'new', value: 5, hot: false }, { source: 'hr.people:1', version: 3 });
  const url = 'PUT /api/o/acme/m/deals/r1';

  it('checks a new record, clears errors as fields change, and creates it', async () => {
    const api = mockApi({ 'POST /api/o/acme/m/deals': { status: 201, body: record({ name: 'Fresh' }) } });
    const onSaved = vi.fn();
    render(<RecordDialog org="acme" module={deals} record={null} apps={apps} onSaved={onSaved} onClose={vi.fn()} />);
    expect(screen.getByRole('dialog', { name: 'New deal' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByText('Name is required')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: 'Value (optional)' }), '1');
    expect(screen.getByText('Name is required')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), 'Fresh');
    expect(screen.queryByText('Name is required')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to('POST /api/o/acme/m/deals')[0]!.body).toEqual({ values: { name: 'Fresh', stage: 'new', value: 1, hot: false } });
  });

  it('edits a record: Save waits for a change and sends the version', async () => {
    const api = mockApi({ [url]: record({ name: 'Bigger deal' }) });
    const onSaved = vi.fn();
    render(<RecordDialog org="acme" module={deals} record={existing} apps={apps} onSaved={onSaved} onClose={vi.fn()} />);
    expect(screen.getByRole('dialog', { name: /Edit deal/ })).toBeInTheDocument();
    expect(screen.getByText('from HR')).toBeInTheDocument();
    expect(screen.getByText(/Created by asha@acme.com on .* · Version 3/)).toBeInTheDocument();
    const save = screen.getByRole('button', { name: 'Save' });
    expect(save).toBeDisabled();
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), 'r');
    await userEvent.click(save);
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(url)[0]!.body).toMatchObject({ values: { name: 'Big dealr' }, version: 3 });
  });

  it('offers to reload when someone else changed the record', async () => {
    const newer = record({ name: 'Their deal', stage: 'won', value: 9, hot: true }, { version: 4 });
    const api = mockApi({ [url]: { status: 409, body: { error: 'Changed', current: newer } } });
    render(<RecordDialog org="acme" module={deals} record={existing} apps={apps} onSaved={vi.fn()} onClose={vi.fn()} />);
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), 'x');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText(/Someone else changed this record/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Reload' }));
    expect(screen.queryByText(/Someone else changed this record/)).not.toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /^Name/ })).toHaveValue('Their deal');
    expect(screen.getByText(/Version 4/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), '!');
    api.set(url, { status: 409, body: null });
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Request failed (409)')).toBeInTheDocument();
    expect(api.to(url)[1]!.body).toMatchObject({ version: 4 });
  });

  it('shows field errors from the server, and plain failures', async () => {
    const api = mockApi({ 'POST /api/o/acme/m/deals': { status: 422, body: { error: 'Check the highlighted fields.', fields: { name: 'Name is taken' } } } });
    render(<RecordDialog org="acme" module={deals} record={null} apps={apps} onSaved={vi.fn()} onClose={vi.fn()} />);
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), 'Dup');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Name is taken')).toBeInTheDocument();
    expect(screen.getByText('Check the highlighted fields.')).toBeInTheDocument();
    api.set('POST /api/o/acme/m/deals', { status: 500, body: { error: 'Server down' } });
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), '2');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Server down')).toBeInTheDocument();
    vi.stubGlobal('fetch', vi.fn(async () => { throw 'offline'; }));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Something went wrong')).toBeInTheDocument();
  });

  it('cannot be closed while saving', async () => {
    let release: (r: Response) => void = () => {};
    vi.stubGlobal('fetch', vi.fn(() => new Promise<Response>((resolve) => { release = resolve; })));
    const onClose = vi.fn();
    render(<RecordDialog org="acme" module={deals} record={null} apps={apps} onSaved={vi.fn()} onClose={onClose} />);
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), 'Slow');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByRole('button', { name: 'Saving…' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeDisabled();
    await userEvent.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    release(new Response(JSON.stringify(record({ name: 'Slow' })), { status: 201 }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Save' })).toBeInTheDocument());
    // No ConfirmProvider here: the browser's own box asks.
    vi.stubGlobal('confirm', vi.fn(() => true));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('shows records of a module its extension writes read-only', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const locked: Module = { ...deals, writes: 'extension' };
    const onClose = vi.fn();
    const { container, rerender } = render(<RecordDialog org="acme" module={locked} record={null} apps={apps} onSaved={vi.fn()} onClose={onClose} />);
    expect(screen.getByRole('dialog', { name: 'Deal' })).toBeInTheDocument();
    expect(screen.getByText(/change only through this portal/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
    fireEvent.submit(document.querySelector('form')!);
    expect(fetchMock).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
    expect(container).toBeDefined();
    rerender(<RecordDialog org="acme" module={locked} record={null} apps={apps} onSaved={vi.fn()} onClose={onClose} createUrl="/api/o/acme/deals/new" />);
    expect(screen.getByRole('button', { name: 'Save' })).toBeInTheDocument();
  });

  it('shows a field added while the dialog is open', () => {
    vi.stubGlobal('fetch', vi.fn());
    const { rerender } = render(<RecordDialog org="acme" module={deals} record={existing} apps={apps} onSaved={vi.fn()} onClose={vi.fn()} />);
    const wider: Module = { ...deals, fields: [...deals.fields, { key: 'note', label: 'Note', type: 'longtext' }] };
    rerender(<RecordDialog org="acme" module={wider} record={existing} apps={apps} onSaved={vi.fn()} onClose={vi.fn()} />);
    expect(screen.getByRole('textbox', { name: 'Note (optional)' })).toHaveValue('');
  });
});

describe('RecordDialog of a long record', () => {
  const long: Module = { ...deals, writes: 'extension', fields: [...deals.fields, ...['a', 'b', 'c', 'd', 'e', 'f'].map((key) => ({ key, label: key.toUpperCase(), type: 'text' as const }))] };

  it('shows every group open while the record is only read', () => {
    render(<RecordDialog org="acme" module={long} record={null} apps={apps} onSaved={vi.fn()} onClose={vi.fn()} />);
    expect(screen.getByRole('button', { name: /Other details/ })).toHaveAttribute('aria-expanded', 'true');
  });
});
