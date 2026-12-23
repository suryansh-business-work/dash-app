import { describe, expect, it, vi } from 'vitest';
import {
  cellValue, columnType, describeFilter, displayText, downloadBlob, exportCell, exportFileName, fetchAllRows, isExportableColumn,
  isFilterableColumn, isFilterComplete, isSortableColumn, isViewState, matchesFilter, optionLabelOf, printHtml, queryRows, readPath, toCsv, toPrintHtml, toXlsx,
  type ColumnFilter, type DataColumn, type TableQuery,
} from './model.ts';

type Row = { id: string; name: string | null; stage?: string | string[]; value?: number | string | null; hot?: boolean; due?: string | null; at?: string | null; meta?: { city: string } };
const columns: DataColumn<Row>[] = [
  { field: 'name', header: 'Name' },
  { field: 'stage', header: 'Stage', type: 'enum', options: [{ value: 'new', label: 'New' }, { value: 'won', label: 'Won' }] },
  { field: 'value', header: 'Value', type: 'number' },
  { field: 'hot', header: 'Hot', type: 'boolean' },
  { field: 'due', header: 'Due', type: 'date' },
  { field: 'at', header: 'At', type: 'datetime' },
  { field: 'meta.city', header: 'City' },
  { field: 'act', header: '', type: 'actions' },
];
const col = (field: string) => columns.find((c) => c.field === field)!;
const rows: Row[] = [
  { id: 'a', name: 'Asha', stage: 'new', value: 10, hot: true, due: '2026-01-05', at: '2026-01-05T10:00:00Z', meta: { city: 'Pune' } },
  { id: 'b', name: 'Bala', stage: 'won', value: 30, hot: false, due: '2026-02-01', at: 'not a date', meta: { city: 'Delhi' } },
  { id: 'c', name: null, stage: ['new', 'won'], value: null, due: null, at: null },
];
const q = (extra: Partial<TableQuery> = {}): TableQuery => ({ search: '', page: 1, pageSize: 25, sort: null, filters: [], ...extra });
const match = (filter: ColumnFilter) => rows.filter((r) => matchesFilter(r, filter, columns)).map((r) => r.id);

describe('reading values', () => {
  it('reads paths, types and flags', () => {
    expect(readPath({ a: { b: 1 } }, 'a.b')).toBe(1);
    expect(readPath({ a: null }, 'a.b')).toBeUndefined();
    expect(readPath({ a: 'x' }, 'a.b')).toBeUndefined();
    expect(columnType({ field: 'x', header: 'X' })).toBe('text');
    expect(isSortableColumn(col('act'))).toBe(false);
    expect(isSortableColumn({ field: 'x', header: 'X', sortable: false })).toBe(false);
    expect(isSortableColumn(col('name'))).toBe(true);
    expect(isFilterableColumn(col('act'))).toBe(false);
    expect(isFilterableColumn({ field: 'x', header: 'X', filterable: false })).toBe(false);
    expect(isExportableColumn(col('act'))).toBe(false);
    expect(isExportableColumn({ field: 'x', header: 'X', exportable: false })).toBe(false);
    expect(cellValue({ field: 'x', header: 'X', value: () => 5 }, rows[0]!)).toBe(5);
    expect(cellValue(col('meta.city'), rows[0]!)).toBe('Pune');
    expect(optionLabelOf(col('stage'), 'won')).toBe('Won');
    expect(optionLabelOf(col('stage'), 'lost')).toBe('lost');
    expect(optionLabelOf(col('name'), 'x')).toBe('x');
  });

  it('formats cells by type', () => {
    expect(displayText(col('name'), rows[2]!)).toBe('');
    expect(displayText(col('stage'), rows[2]!)).toBe('New, Won');
    expect(displayText(col('name'), { ...rows[0]!, name: ['x', 'y'] as unknown as string })).toBe('x, y');
    expect(displayText(col('hot'), rows[0]!)).toBe('Yes');
    expect(displayText(col('hot'), rows[1]!)).toBe('No');
    expect(displayText(col('stage'), rows[0]!)).toBe('New');
    expect(displayText(col('value'), rows[1]!)).toBe('30');
    expect(displayText(col('value'), { ...rows[1]!, value: 'n/a' })).toBe('n/a');
    expect(displayText(col('due'), rows[0]!)).toMatch(/2026/);
    expect(displayText(col('due'), { ...rows[0]!, due: 'soon' })).toBe('soon');
    expect(displayText(col('at'), rows[0]!)).toMatch(/2026/);
    expect(displayText(col('at'), rows[1]!)).toBe('not a date');
    expect(displayText(col('meta.city'), rows[1]!)).toBe('Delhi');
  });

  it('checks saved views', () => {
    expect(isViewState({})).toBe(true);
    expect(isViewState({ search: 'x' })).toBe(true);
    expect(isViewState(null)).toBe(false);
    expect(isViewState([])).toBe(false);
    expect(isViewState('x')).toBe(false);
  });
});

describe('filters', () => {
  it('matches each operator', () => {
    expect(match({ field: 'hot', op: 'is_true' })).toEqual(['a']);
    expect(match({ field: 'hot', op: 'is_false' })).toEqual(['b', 'c']);
    expect(match({ field: 'name', op: 'contains', value: 'AS' })).toEqual(['a']);
    expect(match({ field: 'name', op: 'contains' })).toEqual(['a', 'b']);
    expect(match({ field: 'value', op: 'eq', value: '30' })).toEqual(['b']);
    expect(match({ field: 'due', op: 'eq', value: '2026-01-05' })).toEqual(['a']);
    expect(match({ field: 'at', op: 'eq', value: '2026-01-05' })).toEqual(['a']);
    expect(match({ field: 'name', op: 'eq', value: 'bala' })).toEqual(['b']);
    expect(match({ field: 'stage', op: 'ne', value: 'new' })).toEqual(['b']);
    expect(match({ field: 'stage', op: 'in', values: ['Won'] })).toEqual(['b', 'c']);
    expect(match({ field: 'stage', op: 'in' })).toEqual([]);
    expect(match({ field: 'value', op: 'gte', value: '20' })).toEqual(['b']);
    expect(match({ field: 'value', op: 'gte', value: 'x' })).toEqual(['a', 'b']);
    expect(match({ field: 'value', op: 'lte', value: '20' })).toEqual(['a']);
    expect(match({ field: 'value', op: 'lte', value: '' })).toEqual(['a', 'b']);
    expect(match({ field: 'due', op: 'gte', value: '2026-01-10' })).toEqual(['b']);
    expect(match({ field: 'due', op: 'lte', value: '2026-01-10' })).toEqual(['a']);
    expect(match({ field: 'due', op: 'between', values: ['2026-01-01', '2026-01-31'] })).toEqual(['a']);
    expect(match({ field: 'due', op: 'between', values: ['', ''] })).toEqual(['a', 'b']);
    expect(match({ field: 'due', op: 'between' })).toEqual(['a', 'b']);
    expect(match({ field: 'value', op: 'between', values: ['5', '20'] })).toEqual(['a']);
    expect(match({ field: 'value', op: 'between', values: ['', ''] })).toEqual(['a', 'b']);
    expect(match({ field: 'value', op: 'eq', value: '' })).toEqual([]);
    // A field the table has no column for is read from the row as text.
    expect(match({ field: 'id', op: 'eq', value: 'c' })).toEqual(['c']);
    expect(matchesFilter({ value: Number.NaN } as unknown as Row, { field: 'value', op: 'gte', value: '1' }, columns)).toBe(false);
    expect(matchesFilter({ value: '12' } as Row, { field: 'value', op: 'gte', value: '1' }, columns)).toBe(true);
  });

  it('knows a finished filter', () => {
    expect(isFilterComplete({ field: 'hot', op: 'is_true' })).toBe(true);
    expect(isFilterComplete({ field: 'hot', op: 'is_false' })).toBe(true);
    expect(isFilterComplete({ field: 's', op: 'in', values: [] })).toBe(false);
    expect(isFilterComplete({ field: 's', op: 'in' })).toBe(false);
    expect(isFilterComplete({ field: 's', op: 'in', values: ['a'] })).toBe(true);
    expect(isFilterComplete({ field: 'v', op: 'between', values: ['', '2'] })).toBe(true);
    expect(isFilterComplete({ field: 'v', op: 'between', values: ['', ''] })).toBe(false);
    expect(isFilterComplete({ field: 'n', op: 'contains', value: ' ' })).toBe(false);
    expect(isFilterComplete({ field: 'n', op: 'contains' })).toBe(false);
    expect(isFilterComplete({ field: 'n', op: 'contains', value: 'a' })).toBe(true);
  });

  it('describes filters as chip text', () => {
    const d = (f: ColumnFilter) => describeFilter(f, columns);
    expect(d({ field: 'hot', op: 'is_true' })).toBe('Hot: Yes');
    expect(d({ field: 'hot', op: 'is_false' })).toBe('Hot: No');
    expect(d({ field: 'name', op: 'contains', value: 'as' })).toBe('Name contains “as”');
    expect(d({ field: 'name', op: 'contains' })).toBe('Name contains “”');
    expect(d({ field: 'stage', op: 'eq', value: 'won' })).toBe('Stage: Won');
    expect(d({ field: 'name', op: 'ne', value: 'x' })).toBe('Name is not x');
    expect(d({ field: 'stage', op: 'in', values: ['new', 'won'] })).toBe('Stage: New, Won');
    expect(d({ field: 'stage', op: 'in' })).toBe('Stage: ');
    expect(d({ field: 'value', op: 'gte', value: '3' })).toBe('Value ≥ 3');
    expect(d({ field: 'value', op: 'lte', value: '3' })).toBe('Value ≤ 3');
    expect(d({ field: 'due', op: 'between', values: ['2026-01-01', '2026-01-31'] })).toMatch(/^Due: .*2026 – .*2026$/);
    expect(d({ field: 'at', op: 'between', values: ['2026-01-01', ''] })).toMatch(/^At ≥ .*2026$/);
    expect(d({ field: 'due', op: 'between', values: ['', 'soon'] })).toBe('Due ≤ soon');
    expect(d({ field: 'due', op: 'between' })).toBe('Due ≤ ');
    expect(d({ field: 'other', op: 'eq', value: 'x' })).toBe('other: x');
  });
});

describe('queryRows', () => {
  it('searches text and enum columns, filters, sorts and pages', () => {
    expect(queryRows(rows, q({ search: ' asha ' }), columns).rows.map((r) => r.id)).toEqual(['a']);
    expect(queryRows(rows, q({ search: 'won' }), columns).rows.map((r) => r.id)).toEqual(['b', 'c']);
    expect(queryRows(rows, q({ filters: [{ field: 'hot', op: 'is_true' }] }), columns).total).toBe(1);
    const sorted = (field: string, dir: 'asc' | 'desc') => queryRows(rows, q({ sort: { field, dir } }), columns).rows.map((r) => r.id);
    expect(sorted('value', 'desc')).toEqual(['b', 'a', 'c']);
    expect(sorted('due', 'asc')).toEqual(['c', 'a', 'b']);
    expect(sorted('hot', 'desc')).toEqual(['a', 'b', 'c']);
    expect(sorted('name', 'asc')).toEqual(['c', 'a', 'b']);
    expect(sorted('id', 'desc')).toEqual(['c', 'b', 'a']);
    expect(sorted('at', 'asc')).toEqual(['c', 'b', 'a']);
    const page2 = queryRows(rows, q({ page: 2, pageSize: 2 }), columns);
    expect(page2).toEqual({ rows: [rows[2]], total: 3 });
    expect(queryRows(rows, q({ page: 0, pageSize: 2 }), columns).rows).toHaveLength(2);
  });
});

describe('export', () => {
  it('exports cells safely by type', () => {
    expect(exportCell({ field: 'x', header: 'X', exportValue: () => new Date('2026-01-01T00:00:00Z') }, rows[0]!)).toBe('2026-01-01T00:00:00.000Z');
    expect(exportCell({ field: 'x', header: 'X', exportValue: () => '=SUM(A1)' }, rows[0]!)).toBe("'=SUM(A1)");
    expect(exportCell({ field: 'x', header: 'X', exportValue: () => 4 }, rows[0]!)).toBe(4);
    expect(exportCell(col('name'), rows[2]!)).toBeNull();
    expect(exportCell(col('value'), rows[0]!)).toBe(10);
    expect(exportCell(col('value'), { ...rows[0]!, value: '7' })).toBe('7');
    expect(exportCell(col('hot'), rows[0]!)).toBe(true);
    expect(exportCell(col('due'), rows[0]!)).toBe('2026-01-05');
    expect(exportCell(col('stage'), rows[1]!)).toBe('Won');
    expect(exportCell(col('name'), { ...rows[0]!, name: '+1 555' })).toBe("'+1 555");
  });

  it('writes CSV with quoting and a BOM', () => {
    const csv = toCsv([{ ...rows[0]!, name: 'A "quoted", name' }, rows[1]!, rows[2]!], [col('name'), col('hot'), col('value')]);
    expect(csv).toBe('﻿Name,Hot,Value\r\n"A ""quoted"", name",Yes,10\r\nBala,No,30\r\n,,\r\n');
  });

  it('writes a page for printing, with the notes above the table', () => {
    const html = toPrintHtml([{ ...rows[0]!, name: 'A <b> & "Co"' }, rows[1]!, rows[2]!], [col('name'), col('hot'), col('value')], 'Pay <logs>', ['Paid: 10', 'Fees: 1 & 2']);
    expect(html).toContain('<title>Pay &lt;logs&gt;</title><style>');
    expect(html).toContain('<h1>Pay &lt;logs&gt;</h1><p>Paid: 10</p><p>Fees: 1 &amp; 2</p>');
    expect(html).toContain('<thead><tr><th>Name</th><th>Hot</th><th>Value</th></tr></thead>');
    expect(html).toContain('<tr><td>A &lt;b&gt; &amp; &quot;Co&quot;</td><td>Yes</td><td class="n">10</td></tr>');
    expect(html).toContain('<tr><td>Bala</td><td>No</td><td class="n">30</td></tr>');
    expect(html).toContain('<tr><td></td><td></td><td></td></tr>');
    expect(toPrintHtml([], [col('name')], 'Empty')).toContain('<h1>Empty</h1><table>');
  });

  it('opens the Print dialog for a page without leaving this one', () => {
    vi.useFakeTimers();
    const page = { document: { open: vi.fn(), write: vi.fn(), close: vi.fn() }, focus: vi.fn(), print: vi.fn() };
    vi.spyOn(HTMLIFrameElement.prototype, 'contentWindow', 'get').mockReturnValue(page as unknown as Window);
    printHtml('<p>hi</p>');
    expect(page.document.write).toHaveBeenCalledWith('<p>hi</p>');
    expect(page.print).toHaveBeenCalled();
    expect(document.querySelector('iframe')).not.toBeNull();
    vi.advanceTimersByTime(60_000);
    expect(document.querySelector('iframe')).toBeNull();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('writes an xlsx workbook', async () => {
    const blob = await toXlsx(rows, [col('name'), col('due'), col('at'), col('value')], 'A very long sheet name that goes past 31');
    expect(blob.size).toBeGreaterThan(100);
  });

  it('names files and downloads blobs', () => {
    vi.useFakeTimers();
    const create = vi.fn(() => 'blob:x');
    const revoke = vi.fn();
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: create, revokeObjectURL: revoke }));
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    downloadBlob(new Blob(['x']), 'a.csv');
    expect(click).toHaveBeenCalled();
    vi.advanceTimersByTime(1000);
    expect(revoke).toHaveBeenCalledWith('blob:x');
    vi.useRealTimers();
    const now = new Date(2026, 11, 3);
    expect(exportFileName('CRM — Leads!', 'csv', now)).toBe('crm-leads-2026-12-03.csv');
    expect(exportFileName('***', 'xlsx', now)).toBe('export-2026-12-03.xlsx');
    expect(exportFileName('x', 'csv')).toMatch(/^x-\d{4}-\d{2}-\d{2}\.csv$/);
  });

  it('reads every matching row in pages, up to a maximum', async () => {
    const all = Array.from({ length: 250 }, (_, i) => ({ id: String(i) }));
    const fetchRows = vi.fn(async (query: TableQuery) => ({ rows: all.slice((query.page - 1) * query.pageSize, query.page * query.pageSize), total: all.length }));
    const signal = new AbortController().signal;
    await expect(fetchAllRows(fetchRows, q(), 1000, signal)).resolves.toMatchObject({ truncated: false });
    expect(fetchRows).toHaveBeenCalledTimes(3);
    const capped = await fetchAllRows(fetchRows, q(), 150, signal);
    expect(capped.rows).toHaveLength(150);
    expect(capped.truncated).toBe(true);
    const short = vi.fn(async () => ({ rows: [], total: 5 }));
    await expect(fetchAllRows(short, q(), 10, signal)).resolves.toEqual({ rows: [], truncated: false });
  });
});
