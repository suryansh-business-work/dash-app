import type { ReactNode } from 'react';
import { t } from '../i18n/texts.ts';
import { dateText, dateTimeText, numberText } from '../i18n/formats.ts';
import type { Sort } from '../types.ts';

/**
 * What a column holds. Its filter control, its filter operators, its first sort direction and the client-side
 * comparisons all follow from it.
 * - `text` contains / equals; `number` = ≥ ≤ between; `date` and `datetime` from / to; `boolean` yes / no;
 *   `enum` one or more of `options`; `actions` row buttons (never sorted, filtered or exported).
 */
export type ColumnType = 'text' | 'number' | 'date' | 'datetime' | 'boolean' | 'enum' | 'actions';
export type ColumnOption = { value: string; label: string };

export type DataColumn<T> = {
  /** The server's sort and filter key, and the row accessor (a dotted path reads nested values). */
  field: string;
  header: string;
  type?: ColumnType;
  /** `enum` columns: the values and their labels. */
  options?: readonly ColumnOption[];
  sortable?: boolean;
  filterable?: boolean;
  /** Hidden until the person shows it in the column chooser. */
  hidden?: boolean;
  /** `false` keeps the column always shown (the name column). */
  hideable?: boolean;
  width?: number | string;
  minWidth?: number;
  align?: 'left' | 'right' | 'center';
  /** The raw value (sorting and filtering in client mode, and exports). Default: the `field` path. */
  value?: (row: T) => unknown;
  /** The cell. Default: the value formatted by type. */
  render?: (row: T) => ReactNode;
  /** The exported value. Default: the value, with enum labels and Yes/No. */
  exportValue?: (row: T) => string | number | boolean | Date | null;
  exportable?: boolean;
};

export type FilterOp = 'contains' | 'eq' | 'ne' | 'in' | 'gte' | 'lte' | 'between' | 'is_true' | 'is_false';
/** One column's filter: `value` for single-value ops, `values` for `in` and `between` ([min, max]). */
export type ColumnFilter = { field: string; op: FilterOp; value?: string; values?: string[] };

/** What the table asks its source for. `page` starts at 1; dates are YYYY-MM-DD (datetime filters too). */
export type TableQuery = { search: string; page: number; pageSize: number; sort: Sort | null; filters: ColumnFilter[] };
export type TablePage<T> = { rows: T[]; total: number };
export type FetchRows<T> = (query: TableQuery, signal: AbortSignal) => Promise<TablePage<T>>;

export const TABLE_PAGE_SIZES = [10, 25, 50, 100] as const;
export type TablePageSize = (typeof TABLE_PAGE_SIZES)[number];

/**
 * Which rows a bulk action covers:
 * - `rows`: the ticked rows (on any page of the current view);
 * - `all`: every row matching `query` (search, filters, sort; paging ignored), `count` from the server's total;
 * - `range`: rows `from`..`to` (1-based, both included) of `query` in its sort order.
 */
export type TableSelection<T> =
  | { kind: 'rows'; ids: string[]; rows: T[]; count: number }
  | { kind: 'all'; query: TableQuery; count: number }
  | { kind: 'range'; from: number; to: number; query: TableQuery; count: number };

export type BulkAction<T> = {
  id: string;
  label: string;
  icon?: ReactNode;
  destructive?: boolean;
  /** Asks first: a question, or one built from how many rows are covered. */
  confirm?: string | ((count: number) => string);
  /** The selections it works on (default all three). */
  scopes?: ReadonlyArray<TableSelection<T>['kind']>;
  /** Cleared after a run unless `keepSelection`. Throw to show the error and keep the selection. */
  run: (selection: TableSelection<T>) => Promise<unknown> | unknown;
  keepSelection?: boolean;
};

/** A table setup, saved per person under a name through the engine's saved views (`useTableViews(tableId)`). */
export type ViewState = { search: string; sort: Sort | null; filters: ColumnFilter[]; hidden: string[]; pageSize: number };
export type SavedView = { id: string; name: string; isDefault: boolean; state: ViewState };

/** A stored view state the table can use: an object (an older release's may lack parts; the defaults fill them). */
export const isViewState = (value: unknown): value is Partial<ViewState> => typeof value === 'object' && value !== null && !Array.isArray(value);

// ---- Reading values ----

export const columnType = <T>(column: DataColumn<T>): ColumnType => column.type ?? 'text';
export const isSortableColumn = <T>(column: DataColumn<T>) => columnType(column) !== 'actions' && column.sortable !== false;
export const isFilterableColumn = <T>(column: DataColumn<T>) => columnType(column) !== 'actions' && column.filterable !== false;
export const isExportableColumn = <T>(column: DataColumn<T>) => columnType(column) !== 'actions' && column.exportable !== false;

/** Reads `a.b.c` from an object. */
export function readPath(row: unknown, path: string): unknown {
  let value: unknown = row;
  for (const part of path.split('.')) {
    if (value === null || value === undefined || typeof value !== 'object') return undefined;
    value = (value as Record<string, unknown>)[part];
  }
  return value;
}

export const cellValue = <T>(column: DataColumn<T>, row: T): unknown => (column.value ? column.value(row) : readPath(row, column.field));

export function optionLabelOf<T>(column: DataColumn<T>, value: unknown): string {
  return column.options?.find((option) => option.value === String(value))?.label ?? String(value);
}

/** The plain text a cell shows (and exports) by its type. */
export function displayText<T>(column: DataColumn<T>, row: T): string {
  const value = cellValue(column, row);
  if (value === null || value === undefined || value === '') return '';
  if (Array.isArray(value)) return value.map((item) => (columnType(column) === 'enum' ? optionLabelOf(column, item) : String(item))).join(', ');
  switch (columnType(column)) {
    case 'boolean': return value ? t('Yes') : t('No');
    case 'enum': return optionLabelOf(column, value);
    case 'number': return typeof value === 'number' ? numberText(value, { maximumFractionDigits: 2 }) : String(value);
    case 'date': {
      const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(String(value));
      return match ? dateText(new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]))) : String(value);
    }
    case 'datetime': {
      const date = new Date(String(value));
      return Number.isNaN(date.getTime()) ? String(value) : dateTimeText(date);
    }
    default: return String(value);
  }
}

// ---- Filters ----

const asNumber = (value: unknown): number | null => {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null;
  if (typeof value === 'string' && value.trim() !== '') {
    const n = Number(value);
    return Number.isFinite(n) ? n : null;
  }
  return null;
};

/** YYYY-MM-DD of a date or datetime value, in the viewer's zone for instants. */
const dayOf = (value: unknown): string | null => {
  if (value === null || value === undefined || value === '') return null;
  const text = String(value);
  if (/^\d{4}-\d{2}-\d{2}$/.test(text)) return text;
  const date = new Date(text);
  if (Number.isNaN(date.getTime())) return null;
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
};

const textOf = (value: unknown) => (value == null ? '' : String(value));
const numberOf = (value: unknown) => asNumber(value) ?? 0;

function compareForType(type: ColumnType, a: unknown, b: unknown): number {
  if (type === 'number') return numberOf(a) - numberOf(b);
  if (type === 'date' || type === 'datetime') return textOf(dayOf(a)).localeCompare(textOf(dayOf(b))) || textOf(a).localeCompare(textOf(b));
  if (type === 'boolean') return Number(Boolean(a)) - Number(Boolean(b));
  return textOf(a).localeCompare(textOf(b), undefined, { sensitivity: 'base', numeric: true });
}

/** Does `row` pass `filter` (client mode)? Unknown fields pass. */
export function matchesFilter<T>(row: T, filter: ColumnFilter, columns: readonly DataColumn<T>[]): boolean {
  const column = columns.find((c) => c.field === filter.field);
  const raw = column ? cellValue(column, row) : readPath(row, filter.field);
  const type = column ? columnType(column) : 'text';
  const values = (Array.isArray(raw) ? raw : [raw]).filter((v) => v != null).map((v) => String(v).toLowerCase());
  const wanted = (filter.value ?? '').toLowerCase();
  const list = filter.values ?? [];
  const date = type === 'date' || type === 'datetime';
  const key = date ? dayOf(raw) : null;
  const num = asNumber(raw);
  switch (filter.op) {
    case 'is_true': return raw === true;
    case 'is_false': return raw !== true;
    case 'contains': return values.some((v) => v.includes(wanted));
    case 'eq':
      if (type === 'number') return num !== null && num === asNumber(wanted);
      return date ? key === wanted : values.includes(wanted);
    case 'ne': return !values.includes(wanted);
    case 'in': return list.some((v) => values.includes(v.toLowerCase()));
    case 'gte': return date ? key !== null && key >= wanted : num !== null && num >= (asNumber(wanted) ?? -Infinity);
    case 'lte': return date ? key !== null && key <= wanted : num !== null && num <= (asNumber(wanted) ?? Infinity);
    default: {
      // between
      const [min = '', max = ''] = list;
      if (date) return key !== null && (!min || key >= min) && (!max || key <= max);
      return num !== null && (min === '' || num >= Number(min)) && (max === '' || num <= Number(max));
    }
  }
}

/** Search, filter, sort and page `rows` in the browser: the client-mode source of a DataTable. */
export function queryRows<T>(rows: readonly T[], query: TableQuery, columns: readonly DataColumn<T>[]): TablePage<T> {
  const search = query.search.trim().toLowerCase();
  const searchable = columns.filter((c) => ['text', 'enum'].includes(columnType(c)));
  let out = rows.filter((row) => (!search || searchable.some((c) => displayText(c, row).toLowerCase().includes(search)))
    && query.filters.every((f) => matchesFilter(row, f, columns)));
  const sort = query.sort;
  if (sort) {
    const column = columns.find((c) => c.field === sort.field);
    const type = column ? columnType(column) : 'text';
    const dir = sort.dir === 'desc' ? -1 : 1;
    out = [...out].sort((a, b) => dir * compareForType(type, column ? cellValue(column, a) : readPath(a, sort.field), column ? cellValue(column, b) : readPath(b, sort.field)));
  }
  const start = (Math.max(1, query.page) - 1) * query.pageSize;
  return { rows: out.slice(start, start + query.pageSize), total: out.length };
}

/** A filter a person has not finished (an empty value) is not applied. */
export function isFilterComplete(filter: ColumnFilter): boolean {
  const list = filter.values ?? [];
  switch (filter.op) {
    case 'is_true':
    case 'is_false': return true;
    case 'in': return list.length > 0;
    case 'between': return list.some((v) => v !== '');
    default: return (filter.value ?? '').trim() !== '';
  }
}

/** The chip text of an applied filter: "Status: New, Won", "Created: 1 Jan 2026 – 31 Jan 2026". */
export function describeFilter<T>(filter: ColumnFilter, columns: readonly DataColumn<T>[]): string {
  const column = columns.find((c) => c.field === filter.field);
  const header = column ? column.header : filter.field;
  const type = column ? columnType(column) : 'text';
  const show = (value: string) => {
    if (type === 'enum') return optionLabelOf(column!, value);
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
    if ((type === 'date' || type === 'datetime') && m) return dateText(new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])));
    return value;
  };
  const value = show(filter.value ?? '');
  const list = filter.values ?? [];
  switch (filter.op) {
    case 'is_true': return `${header}: ${t('Yes')}`;
    case 'is_false': return `${header}: ${t('No')}`;
    case 'contains': return t('{{column}} contains “{{value}}”', { column: header, value });
    case 'eq': return `${header}: ${value}`;
    case 'ne': return t('{{column}} is not {{value}}', { column: header, value });
    case 'in': return `${header}: ${list.map(show).join(', ')}`;
    case 'gte': return `${header} ≥ ${value}`;
    case 'lte': return `${header} ≤ ${value}`;
    default: {
      // between
      const [min = '', max = ''] = list;
      if (min && max) return `${header}: ${show(min)} – ${show(max)}`;
      return min ? `${header} ≥ ${show(min)}` : `${header} ≤ ${show(max)}`;
    }
  }
}

// ---- Export ----

/** Cells that start like a formula are prefixed so a spreadsheet never runs them (CSV injection). */
const safeText = (text: string) => (/^[=+\-@\t\r]/.test(text) ? `'${text}` : text);

export function exportCell<T>(column: DataColumn<T>, row: T): string | number | boolean | null {
  if (column.exportValue) {
    const value = column.exportValue(row);
    if (value instanceof Date) return value.toISOString();
    return typeof value === 'string' ? safeText(value) : value;
  }
  const value = cellValue(column, row);
  if (value === null || value === undefined) return null;
  const type = columnType(column);
  if (type === 'number' && typeof value === 'number') return value;
  if (type === 'boolean') return value === true;
  if (type === 'date' || type === 'datetime') return String(value);
  return safeText(displayText(column, row));
}

/** CSV text (RFC 4180, with a BOM so Excel reads UTF-8) of `rows` in `columns`. */
export function toCsv<T>(rows: readonly T[], columns: readonly DataColumn<T>[]): string {
  const quote = (value: string | number | boolean | null) => {
    if (value === null) return '';
    const text = typeof value === 'boolean' ? (value ? t('Yes') : t('No')) : String(value);
    return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
  };
  const lines = [columns.map((c) => quote(c.header)).join(','), ...rows.map((row) => columns.map((c) => quote(exportCell(c, row))).join(','))];
  return `﻿${lines.join('\r\n')}\r\n`;
}

const HTML_ESCAPES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };

/**
 * A page of `rows` in `columns` made for printing: the browser's Print dialog saves it as a PDF. `notes` are lines above
 * the table (the totals of what is listed). Numbers sit on the right.
 */
export function toPrintHtml<T>(rows: readonly T[], columns: readonly DataColumn<T>[], title: string, notes: readonly string[] = []): string {
  const escape = (text: string) => text.replace(/[&<>"]/g, (c) => HTML_ESCAPES[c]!);
  const cell = (value: string | number | boolean | null) => escape(typeof value === 'boolean' ? (value ? t('Yes') : t('No')) : String(value ?? ''));
  const head = columns.map((c) => `<th>${escape(c.header)}</th>`).join('');
  const body = rows.map((row) => `<tr>${columns.map((c) => {
    const value = exportCell(c, row);
    return `<td${typeof value === 'number' ? ' class="n"' : ''}>${cell(value)}</td>`;
  }).join('')}</tr>`).join('');
  const style = '@page{margin:12mm}body{font:12px system-ui,sans-serif;color:#111}h1{font-size:18px;margin:0 0 8px}p{margin:2px 0}'
    + 'table{border-collapse:collapse;width:100%;margin-top:12px}th,td{border:1px solid #bbb;padding:4px 6px;text-align:left}th{background:#eee}td.n{text-align:right}';
  return `<!doctype html><html><head><meta charset="utf-8"><title>${escape(title)}</title><style>${style}</style></head><body><h1>${escape(title)}</h1>${notes.map((n) => `<p>${escape(n)}</p>`).join('')}<table><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table></body></html>`;
}

/** Opens the Print dialog for `html` (from `toPrintHtml`) without leaving the page. */
export function printHtml(html: string): void {
  const frame = document.createElement('iframe');
  frame.setAttribute('aria-hidden', 'true');
  frame.style.cssText = 'position:fixed;right:0;bottom:0;width:0;height:0;border:0';
  document.body.appendChild(frame);
  const page = frame.contentWindow!;
  page.document.open();
  page.document.write(html);
  page.document.close();
  page.focus();
  page.print();
  setTimeout(() => frame.remove(), 60_000);
}

/** Offers `blob` as a download named `fileName`. */
export function downloadBlob(blob: Blob, fileName: string): void {
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = fileName;
  anchor.rel = 'noopener';
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** An .xlsx workbook of `rows` (one sheet, bold header, numbers and dates as real cells). Loaded only when used. */
export async function toXlsx<T>(rows: readonly T[], columns: readonly DataColumn<T>[], sheet = 'Sheet 1'): Promise<Blob> {
  const { default: writeExcelFile } = await import('write-excel-file/browser');
  const header = columns.map((c) => ({ value: c.header, fontWeight: 'bold' as const }));
  const body = rows.map((row) => columns.map((c) => {
    const value = exportCell(c, row);
    const type = columnType(c);
    if (value === null) return null;
    if (type === 'date' && typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value)) return { value: new Date(`${value}T00:00:00Z`), type: Date, format: 'yyyy-mm-dd' };
    if (type === 'datetime' && typeof value === 'string' && !Number.isNaN(Date.parse(value))) return { value: new Date(value), type: Date, format: 'yyyy-mm-dd hh:mm' };
    return { value };
  }));
  const widths = columns.map((c) => ({ width: Math.min(60, Math.max(10, c.header.length + 2)) }));
  return writeExcelFile([header, ...body] as never, { sheet: sheet.slice(0, 31), columns: widths } as never, { worker: false } as never).toBlob();
}

/** "crm-leads-2026-12-13.csv" */
export function exportFileName(base: string, extension: 'csv' | 'xlsx', now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  const slug = base.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '') || 'export';
  return `${slug}-${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}.${extension}`;
}

/** Every row matching `query`, 100 at a time, up to `max`. */
export async function fetchAllRows<T>(fetchRows: FetchRows<T>, query: TableQuery, max: number, signal: AbortSignal): Promise<{ rows: T[]; truncated: boolean }> {
  const rows: T[] = [];
  let total = Infinity;
  for (let page = 1; rows.length < Math.min(total, max); page += 1) {
    const result = await fetchRows({ ...query, page, pageSize: 100 }, signal);
    total = result.total;
    rows.push(...result.rows);
    if (result.rows.length === 0) break;
  }
  return { rows: rows.slice(0, max), truncated: total > max };
}
