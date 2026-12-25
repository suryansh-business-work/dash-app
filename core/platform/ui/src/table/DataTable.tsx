import FilterList from '@mui/icons-material/FilterList';
import Refresh from '@mui/icons-material/Refresh';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Chip from '@mui/material/Chip';
import IconButton from '@mui/material/IconButton';
import LinearProgress from '@mui/material/LinearProgress';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TablePagination from '@mui/material/TablePagination';
import TableRow from '@mui/material/TableRow';
import TableSortLabel from '@mui/material/TableSortLabel';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type MutableRefObject, type ReactNode } from 'react';
import { msg, t } from '../i18n/texts.ts';
import { errorMessage } from '../api.ts';
import { asError, useOrgSlug } from '../engine/org.ts';
import { useTableViews } from '../engine/views.ts';
import { useConfirmOrNative } from '../feedback/confirm.tsx';
import { notify } from '../feedback/notify.tsx';
import { useDebounced } from '../hooks.ts';
import { ScrollBox } from '../kit/ScrollBox.tsx';
import { tokens } from '../theme.ts';
import type { Sort } from '../types.ts';
import { ColumnFilterPopover } from './ColumnFilterPopover.tsx';
import {
  columnType, describeFilter, displayText, downloadBlob, exportFileName, fetchAllRows, isExportableColumn, isFilterableColumn,
  isSortableColumn, isViewState, printHtml, queryRows, TABLE_PAGE_SIZES, toCsv, toPrintHtml, toXlsx,
  type BulkAction, type ColumnFilter, type DataColumn, type FetchRows, type SavedView, type TablePage,
  type TableQuery, type TableSelection, type ViewState,
} from './model.ts';
import { mergeFilters, readSentence, searchSettingsOf, type TableSearchSettings } from './search.ts';
import { ColumnsMenu, ExportMenu, SelectRowsDialog, ViewsMenu, type ExportFormat, type ExportScope } from './TableMenus.tsx';
import { TableSearch } from './TableSearch.tsx';

export type RowTone = 'bad' | 'warn' | 'good' | 'info';
const ROW_TONE: Record<RowTone, string> = {
  bad: 'color-mix(in srgb, var(--dash-error) 7%, transparent)',
  warn: 'color-mix(in srgb, var(--dash-warning) 8%, transparent)',
  good: 'color-mix(in srgb, var(--dash-success) 7%, transparent)',
  info: tokens.violetSoft,
};

export type DataTableProps<T> = Readonly<{
  /** Unique per table: the key of its saved views and of the column and density choices kept in this browser. */
  tableId: string;
  /** The table's accessible name ("Creator leads"). */
  ariaLabel: string;
  columns: readonly DataColumn<T>[];
  /** Client mode: every row, searched, filtered, sorted and paged in the browser. */
  rows?: readonly T[];
  /** Server mode: one page for a query. Memoise it (useCallback): a new function reloads the table. */
  fetchRows?: FetchRows<T>;
  getRowId: (row: T) => string;
  /** How a row is named to screen readers ("Select Asha Rao"); default its id. */
  rowLabel?: (row: T) => string;
  onRowClick?: (row: T) => void;
  /** Tints a row (`bad` for a low quality score). */
  rowTone?: (row: T) => RowTone | undefined;
  /** Buttons at the right of the toolbar ("New lead", "Import"). */
  toolbarActions?: ReactNode;
  /** Actions on ticked rows, a row range or every matching row; they turn on the checkbox column. */
  bulkActions?: readonly BulkAction<T>[];
  /** A checkbox column even without bulk actions (read with `onSelectionChange`). */
  selectable?: boolean;
  onSelectionChange?: (selection: TableSelection<T> | null) => void;
  emptyText?: ReactNode;
  defaultSort?: Sort;
  defaultPageSize?: number;
  searchable?: boolean;
  searchPlaceholder?: string;
  /** Offer the AI search, which turns a sentence into the table's filters (default on inside an organization). */
  aiSearch?: boolean;
  /** Filters from controls outside the table (tabs, a type select): not shown as chips, part of every query. */
  externalFilters?: readonly ColumnFilter[];
  /** The column filters it opens with; they win over the person's default view. */
  initialFilters?: readonly ColumnFilter[];
  /** Filled with a reload function, for the page to call after a change it made. */
  refetchRef?: MutableRefObject<(() => void) | null>;
  /** The query on screen and the server's total, whenever either changes. */
  onQueryChange?: (query: TableQuery, total: number) => void;
  /** Named views saved per person through the engine (default on). */
  savedViews?: boolean;
  /** Export formats offered (default CSV and Excel; `'pdf'` opens the Print dialog); `[]` hides Export. */
  exportFormats?: readonly ExportFormat[];
  /** File name base of exports (default the aria label). */
  exportName?: string;
  /** Lines printed above the table of a PDF export, such as the totals of what is listed. */
  exportNotes?: readonly string[];
  /** Most rows an "all matching" export reads (default 10 000). */
  maxExportRows?: number;
}>;

type LocalPrefs = { hidden?: string[]; pageSize?: number; compact?: boolean; search?: TableSearchSettings };
const LOCAL = 'dashapp.table.';
function readLocal(tableId: string): LocalPrefs {
  try {
    return JSON.parse(localStorage.getItem(`${LOCAL}${tableId}`) ?? '{}') as LocalPrefs;
  } catch {
    return {};
  }
}
function writeLocal(tableId: string, prefs: LocalPrefs): void {
  try {
    localStorage.setItem(`${LOCAL}${tableId}`, JSON.stringify(prefs));
  } catch {
    // Not kept: the table still works.
  }
}

const pageSizeOf = (size: number | undefined, fallback: number) => (TABLE_PAGE_SIZES as readonly number[]).includes(size ?? 0) ? size! : fallback;
const stopRowClick = (target: EventTarget | null) => target instanceof Element && Boolean(target.closest('button, a, input, select, textarea, label, [role="checkbox"], [role="button"], [data-stop-row-click]'));

/**
 * A table for any rows, in the browser or paged on the server: search, column filters by type (text, number, date,
 * yes/no, a list of values), sorting, a column chooser, compact rows, saved views per person, row selection (ticks,
 * Shift+click ranges, "all matching", rows From–To) with bulk actions, and CSV / Excel export of the page, the
 * selection or every matching row. Rows open on click or Enter.
 */
export function DataTable<T>(props: DataTableProps<T>) {
  const {
    tableId, ariaLabel, columns, rows, fetchRows, getRowId, rowLabel, onRowClick, rowTone, toolbarActions, bulkActions = [],
    onSelectionChange, emptyText = t('Nothing to show.'), defaultSort, defaultPageSize = 25, searchable = true,
    searchPlaceholder = t('Search'), aiSearch = true, externalFilters, initialFilters = [], refetchRef, onQueryChange, savedViews = true,
    exportFormats = ['csv', 'xlsx'], exportName, exportNotes, maxExportRows = 10_000,
  } = props;
  const selectable = props.selectable || bulkActions.length > 0;
  const confirm = useConfirmOrNative();
  const local = useMemo(() => readLocal(tableId), [tableId]);
  const columnsRef = useRef(columns);
  columnsRef.current = columns;

  const defaultHidden = useMemo(() => columns.filter((c) => c.hidden).map((c) => c.field), [columns]);
  const org = useOrgSlug();
  const [searchSettings, setSearchSettings] = useState(() => searchSettingsOf(local.search));
  const aiAvailable = aiSearch && org !== null;
  const searching = aiAvailable ? searchSettings : { ...searchSettings, ai: false };
  const instant = searching.mode === 'typing' && !searching.ai;
  const [search, setSearch] = useState('');
  const [applied, setApplied] = useState('');
  const typed = useDebounced(search, searching.wait);
  useEffect(() => { if (instant) setApplied(typed); }, [typed, instant]);
  const [reading, setReading] = useState(false);
  const [summary, setSummary] = useState<string | null>(null);
  const [filters, setFilters] = useState<ColumnFilter[]>([...initialFilters]);
  const [sort, setSort] = useState<Sort | null>(defaultSort ?? null);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(() => pageSizeOf(local.pageSize, pageSizeOf(defaultPageSize, 25)));
  const [hidden, setHidden] = useState<Set<string>>(() => new Set(local.hidden ?? defaultHidden));
  const [compact, setCompact] = useState(local.compact ?? false);
  const [filterFor, setFilterFor] = useState<{ column: DataColumn<T>; anchor: HTMLElement } | null>(null);

  useEffect(() => writeLocal(tableId, { hidden: [...hidden], pageSize, compact, search: searchSettings }), [tableId, hidden, pageSize, compact, searchSettings]);

  // ---- The query and its rows ----
  const external = useMemo(() => [...(externalFilters ?? [])], [JSON.stringify(externalFilters ?? [])]);
  // Another search starts at its first page. Set while rendering, so the old page is never asked for with the new words.
  const asked = JSON.stringify([applied, external]);
  const [askedBefore, setAskedBefore] = useState(asked);
  if (asked !== askedBefore) {
    setAskedBefore(asked);
    setPage(1);
  }
  const query = useMemo<TableQuery>(() => ({ search: applied, page, pageSize, sort, filters: [...external, ...filters] }), [applied, page, pageSize, sort, external, filters]);
  const viewKey = JSON.stringify({ s: applied, sort, f: query.filters });
  const [tick, setTick] = useState(0);
  const reload = useCallback(() => setTick((t) => t + 1), []);
  if (refetchRef) refetchRef.current = reload;


  const clientPage = useMemo<TablePage<T> | null>(() => (rows ? queryRows(rows, query, columnsRef.current) : null), [rows, query, tick]);
  const [serverPage, setServerPage] = useState<TablePage<T> | null>(null);
  const [loading, setLoading] = useState(!rows && Boolean(fetchRows));
  const [error, setError] = useState<Error | null>(null);
  useEffect(() => {
    if (rows || !fetchRows) return undefined;
    const controller = new AbortController();
    setLoading(true);
    fetchRows(query, controller.signal)
      .then((result) => { setServerPage(result); setError(null); })
      .catch((err: unknown) => { if (!controller.signal.aborted) setError(asError(err)); })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [rows, fetchRows, query, tick]);
  const data = clientPage ?? serverPage ?? { rows: [], total: 0 };

  // A page past the end (after a delete or a narrower filter) steps back to the last one.
  useEffect(() => {
    const last = Math.max(1, Math.ceil(data.total / pageSize));
    if (!loading && page > last) setPage(last);
  }, [data.total, pageSize, page, loading]);

  useEffect(() => { onQueryChange?.(query, data.total); }, [query, data.total]);

  // ---- Selection ----
  const [ticked, setTicked] = useState<Map<string, T>>(() => new Map());
  const [allMatching, setAllMatching] = useState(false);
  const [range, setRange] = useState<{ from: number; to: number } | null>(null);
  const [pickingRows, setPickingRows] = useState(false);
  const anchorIndex = useRef<number | null>(null);
  const clearSelection = useCallback(() => {
    setTicked(new Map());
    setAllMatching(false);
    setRange(null);
    anchorIndex.current = null;
  }, []);
  // A new search, filter or sort is a different set of rows: nobody acts on rows they never saw.
  useEffect(() => clearSelection(), [viewKey, clearSelection]);

  const selection = useMemo<TableSelection<T> | null>(() => {
    const whole = { ...query, page: 1 };
    if (allMatching) return { kind: 'all', query: whole, count: data.total };
    if (range) return { kind: 'range', from: range.from, to: range.to, query: whole, count: range.to - range.from + 1 };
    if (ticked.size > 0) return { kind: 'rows', ids: [...ticked.keys()], rows: [...ticked.values()], count: ticked.size };
    return null;
  }, [allMatching, range, ticked, query, data.total]);
  useEffect(() => { onSelectionChange?.(selection); }, [selection]);

  const pageIds = data.rows.map(getRowId);
  const pageTicked = pageIds.filter((id) => ticked.has(id)).length;
  const allOnPage = pageIds.length > 0 && pageTicked === pageIds.length;

  const toggleRow = (row: T, index: number, shift: boolean) => {
    // Read the anchor now: the state update below runs later, after it has moved to this row.
    const anchor = shift ? anchorIndex.current : null;
    setAllMatching(false);
    setRange(null);
    setTicked((current) => {
      const next = new Map(current);
      const id = getRowId(row);
      const on = !next.has(id);
      if (anchor !== null) {
        const [a, b] = [Math.min(anchor, index), Math.max(anchor, index)];
        data.rows.slice(a, b + 1).forEach((r) => (on ? next.set(getRowId(r), r) : next.delete(getRowId(r))));
      } else if (on) next.set(id, row);
      else next.delete(id);
      return next;
    });
    anchorIndex.current = index;
  };
  const togglePage = () => {
    setAllMatching(false);
    setRange(null);
    setTicked((current) => {
      const next = new Map(current);
      if (allOnPage) pageIds.forEach((id) => next.delete(id));
      else data.rows.forEach((row) => next.set(getRowId(row), row));
      return next;
    });
  };

  // ---- Bulk actions ----
  const [running, setRunning] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const runAction = async (action: BulkAction<T>, selection: TableSelection<T>) => {
    setActionError(null);
    if (action.confirm) {
      const question = typeof action.confirm === 'function' ? action.confirm(selection.count) : action.confirm;
      if (!(await confirm({ title: question, destructive: action.destructive, confirmLabel: action.label }))) return;
    }
    setRunning(action.id);
    try {
      await action.run(selection);
      if (!action.keepSelection) clearSelection();
      reload();
    } catch (err) {
      setActionError(errorMessage(err));
    } finally {
      setRunning(null);
    }
  };

  // ---- Saved views ----
  const stored = useTableViews<unknown>(tableId, { enabled: savedViews });
  const blank: ViewState = { search: '', sort: defaultSort ?? null, filters: [], hidden: defaultHidden, pageSize: pageSizeOf(defaultPageSize, 25) };
  // A view saved by an older release may lack parts (the defaults fill them) or filter a column that is gone.
  const views: SavedView[] = stored.views.flatMap((v) => (isViewState(v.state)
    ? [{ id: v.id, name: v.name, isDefault: v.isDefault, state: { ...blank, ...v.state, filters: (v.state.filters ?? []).filter((f) => columns.some((c) => c.field === f.field)) } }]
    : []));
  const [activeId, setActiveId] = useState<string | null>(null);
  const active = views.find((v) => v.id === activeId) ?? null;
  const current: ViewState = { search, sort, filters, hidden: [...hidden].sort(), pageSize };
  const modified = active !== null && JSON.stringify({ ...active.state, hidden: [...active.state.hidden].sort() }) !== JSON.stringify(current);
  const applyState = (state: ViewState) => {
    setSearch(state.search);
    setApplied(state.search);
    setSort(state.sort);
    setFilters(state.filters);
    setHidden(new Set(state.hidden));
    setPageSize(pageSizeOf(state.pageSize, pageSize));
    setPage(1);
  };
  // The default view opens once, when the views first load.
  const openedDefault = useRef(initialFilters.length > 0);
  useEffect(() => {
    if (openedDefault.current || stored.loading) return;
    openedDefault.current = true;
    const first = views.find((v) => v.isDefault);
    if (first) { setActiveId(first.id); applyState(first.state); }
  }, [stored.loading]);
  const storedView = (id: string) => stored.views.find((v) => v.id === id)!;
  const changeView = async (problem: string, work: () => Promise<unknown>) => {
    try {
      await work();
    } catch (err) {
      notify(t(problem, { message: errorMessage(err) }), 'error');
    }
  };

  // ---- Export ----
  const [exporting, setExporting] = useState(false);
  const visible = columns.filter((c) => !hidden.has(c.field) || c.hideable === false);
  // Every row of the view (paging ignored), up to `maxExportRows`.
  const readAll = async (): Promise<{ rows: readonly T[]; truncated: boolean }> => {
    const whole = { ...query, page: 1 };
    if (!rows) return fetchAllRows(fetchRows!, whole, maxExportRows, new AbortController().signal);
    return { rows: queryRows(rows, { ...whole, pageSize: Math.max(1, rows.length) }, columns).rows.slice(0, maxExportRows), truncated: rows.length > maxExportRows };
  };
  const runExport = async (scope: ExportScope, format: ExportFormat) => {
    setExporting(true);
    try {
      let out: readonly T[] = scope === 'selected' ? (selection as Extract<TableSelection<T>, { kind: 'rows' }>).rows : data.rows;
      if (scope === 'all') {
        const result = await readAll();
        out = result.rows;
        if (result.truncated) notify(t('Only the first {{max}} rows were exported.', { max: maxExportRows }), 'warning');
      }
      const cols = visible.filter(isExportableColumn);
      const base = exportName ?? ariaLabel;
      if (format === 'csv') downloadBlob(new Blob([toCsv(out, cols)], { type: 'text/csv;charset=utf-8' }), exportFileName(base, 'csv'));
      else if (format === 'pdf') printHtml(toPrintHtml(out, cols, base, exportNotes));
      else downloadBlob(await toXlsx(out, cols, base), exportFileName(base, 'xlsx'));
    } catch (err) {
      notify(t('The export failed: {{message}}', { message: errorMessage(err) }), 'error');
    } finally {
      setExporting(false);
    }
  };

  // ---- Search ----
  // On Enter or the search button: the words as they are, or the AI's reading of the sentence.
  const submitSearch = async () => {
    const text = search.trim();
    if (!searching.ai || text.length < 3) { setApplied(search); return; }
    setReading(true);
    try {
      const read = await readSentence(org!, ariaLabel, text, columns);
      if (read.filters.length === 0 && !read.search) throw new Error('nothing read');
      setFilters((current) => mergeFilters(current, read.filters));
      setSearch(read.search);
      setApplied(read.search);
      setSummary(read.summary || null);
      setPage(1);
    } catch {
      setApplied(search);
      notify(t('The AI search did not work, so the words were searched instead.'), 'warning');
    } finally {
      setReading(false);
    }
  };

  // ---- Rendering ----
  const filterOf = (field: string) => filters.find((f) => f.field === field);
  const setFilter = (field: string, next: ColumnFilter | null) => {
    setFilters((current) => [...current.filter((f) => f.field !== field), ...(next ? [next] : [])]);
    setPage(1);
  };
  const onSort = (field: string) => {
    const column = columns.find((c) => c.field === field)!;
    const first = ['number', 'date', 'datetime'].includes(columnType(column)) ? 'desc' : 'asc';
    setSort((s) => (s?.field === field ? { field, dir: s.dir === 'asc' ? 'desc' : 'asc' } : { field, dir: first }));
    setPage(1);
  };
  const open = (row: T) => onRowClick?.(row);
  const onRowKey = (event: KeyboardEvent, row: T) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === 'Enter') { event.preventDefault(); open(row); }
  };
  const onRow = (event: MouseEvent, row: T) => {
    if (stopRowClick(event.target)) return;
    open(row);
  };
  const actionsFor = bulkActions.filter((action) => !selection || !action.scopes || action.scopes.includes(selection.kind));
  const span = visible.length + (selectable ? 1 : 0);
  const name = (row: T) => rowLabel?.(row) ?? getRowId(row);

  return (
    <Box sx={{ border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: 'background.paper', minWidth: 0 }}>
      <Stack spacing={1} sx={{ p: 1.5, borderBottom: 1, borderColor: 'divider' }}>
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
          {searchable && (
            <TableSearch
              value={search} placeholder={searchPlaceholder} settings={searching} aiAvailable={aiAvailable} busy={reading}
              onChange={setSearch} onSubmit={() => void submitSearch()} onSettings={setSearchSettings}
            />
          )}
          <Box sx={{ flexGrow: 1 }} />
          {savedViews && (
            <ViewsMenu
              views={views}
              active={active}
              modified={modified}
              onApply={(view) => { setActiveId(view.id); applyState(view.state); }}
              onSave={async (viewName) => {
                const view = await stored.create({ name: viewName, state: current });
                setActiveId(view.id);
              }}
              onUpdate={() => changeView(msg('Could not update the view: {{message}}'), () => stored.update(storedView(active!.id), { state: current }))}
              onDefault={() => changeView(msg('Could not update the view: {{message}}'), () => stored.update(storedView(active!.id), { isDefault: !active!.isDefault }))}
              onDelete={async () => {
                if (!(await confirm({ title: t('Delete the view “{{view}}”?', { view: active!.name }), destructive: true }))) return;
                await changeView(msg('Could not delete the view: {{message}}'), async () => {
                  await stored.remove(storedView(active!.id));
                  setActiveId(null);
                });
              }}
              onReset={() => { setActiveId(null); applyState(blank); }}
            />
          )}
          <ColumnsMenu
            columns={columns}
            hidden={hidden}
            onToggle={(field) => setHidden((current) => { const next = new Set(current); if (next.has(field)) next.delete(field); else next.add(field); return next; })}
            onReset={() => setHidden(new Set(defaultHidden))}
            compact={compact}
            onCompact={setCompact}
          />
          {exportFormats.length > 0 && (
            <ExportMenu total={data.total} pageCount={data.rows.length} selectedCount={selection?.kind === 'rows' ? selection.count : 0} formats={exportFormats} busy={exporting} onExport={(scope, format) => void runExport(scope, format)} />
          )}
          <Tooltip title={t('Reload')}><IconButton aria-label={t('Reload')} onClick={reload}><Refresh fontSize="small" /></IconButton></Tooltip>
          {toolbarActions}
        </Stack>
        {filters.length > 0 && (
          <Stack direction="row" sx={{ gap: 0.75, flexWrap: 'wrap', alignItems: 'center' }} aria-label={t('Applied filters')}>
            {filters.map((f) => (
              <Chip key={f.field} label={describeFilter(f, columns)} onDelete={() => setFilter(f.field, null)} onClick={(e) => setFilterFor({ column: columns.find((c) => c.field === f.field)!, anchor: e.currentTarget })} />
            ))}
            <Button size="small" color="inherit" onClick={() => { setFilters([]); setSummary(null); setPage(1); }}>{t('Clear filters')}</Button>
            {summary && <Typography variant="caption" color="text.secondary">{t('AI: {{summary}}', { summary })}</Typography>}
          </Stack>
        )}
        {selectable && selection && (
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center', px: 1, py: 0.5, borderRadius: 1, bgcolor: tokens.accentSoft }} role="region" aria-label={t('Selection')}>
            <Typography variant="body2" sx={{ fontWeight: 600 }} aria-live="polite">
              {selection.kind === 'all' ? t('All {{count}} matching selected', { count: selection.count })
                : selection.kind === 'range' ? t('Rows {{from}}–{{to}} selected ({{count}})', { from: selection.from, to: selection.to, count: selection.count })
                  : t('{{count}} selected', { count: selection.count })}
            </Typography>
            {actionsFor.map((action) => (
              <Button key={action.id} size="small" variant="outlined" color={action.destructive ? 'error' : 'inherit'} startIcon={action.icon} disabled={running !== null} onClick={() => void runAction(action, selection)}>
                {running === action.id ? `${action.label}…` : action.label}
              </Button>
            ))}
            <Button size="small" color="inherit" onClick={clearSelection}>{t('Clear selection')}</Button>
          </Stack>
        )}
        {selectable && !selection && data.total > data.rows.length && (
          <Box><Link component="button" type="button" variant="body2" onClick={() => setPickingRows(true)}>{t('Select rows by number…')}</Link></Box>
        )}
        {selectable && allOnPage && !allMatching && data.total > data.rows.length && (
          <Typography variant="body2">
            {t('All {{count}} on this page are selected.', { count: data.rows.length })}{' '}
            <Link component="button" type="button" onClick={() => { setRange(null); setAllMatching(true); }}>{t('Select all {{count}} matching', { count: data.total })}</Link>
          </Typography>
        )}
        {actionError && <Alert severity="error" onClose={() => setActionError(null)}>{actionError}</Alert>}
      </Stack>

      <ScrollBox label={ariaLabel} sx={{ position: 'relative' }}>
        {loading && <LinearProgress aria-label={t('Loading rows')} sx={{ position: 'absolute', top: 0, left: 0, right: 0, zIndex: 1 }} />}
        <Table aria-label={ariaLabel} sx={compact ? { '& td, & th': { py: 0.5, height: 'auto' } } : undefined} aria-busy={loading}>
          <TableHead>
            <TableRow>
              {selectable && (
                <TableCell padding="checkbox">
                  <Checkbox
                    checked={allMatching || allOnPage}
                    indeterminate={!allMatching && pageTicked > 0 && !allOnPage}
                    onChange={togglePage}
                    disabled={data.rows.length === 0}
                    slotProps={{ input: { 'aria-label': t('Select all rows on this page') } }}
                  />
                </TableCell>
              )}
              {visible.map((column, i) => {
                const sortable = isSortableColumn(column);
                const filterable = isFilterableColumn(column);
                const sorted = sort?.field === column.field;
                const filtered = Boolean(filterOf(column.field));
                return (
                  <TableCell key={column.field} align={column.align ?? (columnType(column) === 'number' ? 'right' : 'left')} sortDirection={sorted ? sort!.dir : false} sx={{ width: column.width, minWidth: column.minWidth ?? (i === 0 && !column.width ? 160 : undefined) }}>
                    <Stack direction="row" sx={{ alignItems: 'center', gap: 0.25, justifyContent: column.align === 'right' || columnType(column) === 'number' ? 'flex-end' : 'flex-start' }}>
                      {sortable
                        ? <TableSortLabel active={sorted} direction={sorted ? sort!.dir : 'asc'} onClick={() => onSort(column.field)}>{column.header}</TableSortLabel>
                        : column.header}
                      {filterable && (
                        <IconButton
                          size="small" aria-label={t(filtered ? msg('Filter by {{column}} (filtered)') : msg('Filter by {{column}}'), { column: column.header.toLowerCase() })}
                          onClick={(e) => setFilterFor({ column, anchor: e.currentTarget })}
                          sx={{ color: filtered ? 'primary.main' : 'text.disabled', '&:hover, &:focus-visible': { color: 'text.primary' } }}
                        >
                          <FilterList sx={{ fontSize: 18 }} />
                        </IconButton>
                      )}
                    </Stack>
                  </TableCell>
                );
              })}
            </TableRow>
          </TableHead>
          <TableBody>
            {error && (
              <TableRow><TableCell colSpan={span}><Alert severity="error" action={<Button color="inherit" size="small" onClick={reload}>{t('Try again')}</Button>}>{error.message}</Alert></TableCell></TableRow>
            )}
            {!error && data.rows.length === 0 && (
              <TableRow>
                <TableCell colSpan={span}>
                  <Typography variant="body2" color="text.secondary" sx={{ py: 3, textAlign: 'center' }}>{loading ? t('Loading…') : (filters.length || applied ? t('No rows match the search and filters.') : emptyText)}</Typography>
                </TableCell>
              </TableRow>
            )}
            {data.rows.map((row, index) => {
              const id = getRowId(row);
              const position = (page - 1) * pageSize + index + 1;
              const checked = allMatching || ticked.has(id) || (range !== null && position >= range.from && position <= range.to);
              const tone = rowTone?.(row);
              return (
                <TableRow
                  key={id}
                  hover
                  selected={selectable && checked}
                  tabIndex={onRowClick ? 0 : undefined}
                  onClick={onRowClick ? (e) => onRow(e, row) : undefined}
                  onKeyDown={onRowClick ? (e) => onRowKey(e, row) : undefined}
                  aria-label={onRowClick ? t('Open {{name}}', { name: name(row) }) : undefined}
                  sx={{ cursor: onRowClick ? 'pointer' : 'default', bgcolor: tone ? ROW_TONE[tone] : undefined, '&:focus-visible': { outline: `2px solid ${tokens.focus}`, outlineOffset: -2 } }}
                >
                  {selectable && (
                    <TableCell padding="checkbox" onClick={(e) => e.stopPropagation()}>
                      <Checkbox
                        checked={checked}
                        onClick={(e) => { e.stopPropagation(); toggleRow(row, index, e.shiftKey); }}
                        slotProps={{ input: { 'aria-label': t('Select {{name}}', { name: name(row) }) } }}
                      />
                    </TableCell>
                  )}
                  {visible.map((column) => (
                    <TableCell key={column.field} align={column.align ?? (columnType(column) === 'number' ? 'right' : 'left')} sx={{ maxWidth: 320, fontVariantNumeric: columnType(column) === 'number' ? 'tabular-nums' : undefined }}>
                      {column.render ? column.render(row) : displayText(column, row) || <Box component="span" sx={{ color: 'text.disabled' }}>—</Box>}
                    </TableCell>
                  ))}
                </TableRow>
              );
            })}
          </TableBody>
        </Table>
      </ScrollBox>
      <TablePagination
        component="div"
        count={data.total}
        page={Math.max(0, page - 1)}
        rowsPerPage={pageSize}
        rowsPerPageOptions={[...TABLE_PAGE_SIZES]}
        onPageChange={(_, next) => setPage(next + 1)}
        onRowsPerPageChange={(e) => { setPageSize(Number(e.target.value)); setPage(1); }}
        sx={{ borderTop: 1, borderColor: 'divider', overflow: 'hidden' }}
      />
      {filterFor && (
        <ColumnFilterPopover
          key={filterFor.column.field}
          column={filterFor.column}
          anchor={filterFor.anchor}
          filter={filterOf(filterFor.column.field)}
          onApply={(next) => { setFilter(filterFor.column.field, next); setFilterFor(null); }}
          onClose={() => setFilterFor(null)}
        />
      )}
      {pickingRows && (
        <SelectRowsDialog total={data.total} onClose={() => setPickingRows(false)} onSelect={(from, to) => { setTicked(new Map()); setAllMatching(false); setRange({ from, to }); setPickingRows(false); }} />
      )}
    </Box>
  );
}
