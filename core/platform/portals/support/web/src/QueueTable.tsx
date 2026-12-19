/**
 * The table of a queue (tickets, callbacks, questions, urgent alerts, learnings, mailboxes, alert rules): every field as a
 * column with its filter and sort, search, saved views and export, answered by the server a page at a time, and up to date
 * by itself. A link can open it filtered: `?f.<field>=` with a value, several with commas, or two ends with `..`.
 */
import {
  DataTable, moduleColumns, notifySuccess, notifyWarning, usePortal, type BulkAction, type ColumnFilter, type DataColumn, type FetchRows, type PortalRecord, type TableSelection,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { useCallback, useMemo, useRef, useState, type ReactNode } from 'react';
import { useSearchParams } from 'react-router-dom';
import { actOnRows, tableBody, tableRows, type BulkAnswer, type RowsAction } from './api.ts';
import { SelectField, type Option } from './common.tsx';
import { useLiveReload } from './live.ts';

const NEWEST = { field: 'createdAt', dir: 'desc' } as const;

export type Cells = Record<string, (record: PortalRecord) => ReactNode>;

type Props = Readonly<{
  module: string;
  ariaLabel: string;
  /** The columns shown first, in order; every other field waits in the column chooser. */
  shown: readonly string[];
  cells?: Cells;
  /** What createdAt is called here ("Asked"). */
  createdLabel: string;
  /** The status select above the table, for a module with a status, and the one it starts with. */
  statuses?: readonly Option[];
  startStatus?: string;
  /** Controls next to the status select. */
  extra?: ReactNode;
  filters?: readonly ColumnFilter[];
  urgentFirst?: boolean;
  /** The order it starts in (default the newest first). */
  sort?: Readonly<{ field: string; dir: 'asc' | 'desc' }>;
  /** Columns that are not fields, after the shown ones. */
  more?: readonly DataColumn<PortalRecord>[];
  /** The buttons at the end of a row. */
  actions?: (record: PortalRecord) => ReactNode;
  /** How a row is named to a screen reader: this field, else the second one shown. */
  nameField?: string;
  onOpen?: (id: string) => void;
  emptyText: string;
  searchPlaceholder: string;
  bulkActions?: readonly BulkAction<PortalRecord>[];
  reloadRef?: { current: (() => void) | null };
}>;

/** The filters a link asks for, for the columns the table has. */
export function linkedFilters(params: URLSearchParams, columns: readonly DataColumn<PortalRecord>[]): ColumnFilter[] {
  return columns.flatMap(({ field }): ColumnFilter[] => {
    const value = params.get(`f.${field}`);
    if (!value) return [];
    if (value === 'true' || value === 'false') return [{ field, op: value === 'true' ? 'is_true' : 'is_false' }];
    if (value.includes('..')) {
      const [from, to] = value.split('..') as [string, string];
      return [from && to ? { field, op: 'between', values: [from, to] } : from ? { field, op: 'gte', value: from } : { field, op: 'lte', value: to }];
    }
    return [value.includes(',') ? { field, op: 'in', values: value.split(',') } : { field, op: 'eq', value }];
  });
}

/** Says how a change to many rows went. `what`: "2 tickets changed". */
export function sayDone({ changed, failed }: BulkAnswer, what: (n: number) => string) {
  if (failed.length) notifyWarning(`${what(changed)}, ${failed.length} could not be: ${failed[0]!.error}`);
  else notifySuccess(`${what(changed)}.`);
}

/** One action for every chosen row of `module`, after which the table loads again. */
export function useRowsAction(module: string, reload: { current: (() => void) | null }) {
  const { org } = usePortal();
  return useCallback(async (selection: TableSelection<PortalRecord>, action: RowsAction, what: (n: number) => string) => {
    sayDone(await actOnRows(org.slug, module, selection, action), what);
    reload.current?.();
  }, [org.slug, module, reload]);
}

/** A module's columns as a queue shows them: `shown` first, all of them filterable the way their type allows. */
export function useQueueColumns(module: string, shown: readonly string[], createdLabel: string, cells: Cells = {}): DataColumn<PortalRecord>[] {
  const found = usePortal().definition.modules.find((m) => m.id === module)!;
  return useMemo(() => {
    const rank = (field: string) => (shown.includes(field) ? shown.indexOf(field) : shown.length);
    const created: DataColumn<PortalRecord> = { field: 'createdAt', header: createdLabel, type: 'datetime', value: (r) => r.createdAt };
    return [...moduleColumns(found), created]
      .map((c) => ({
        ...c,
        hidden: !shown.includes(c.field),
        // The status has its select above the table; a link holds an id, which nobody types.
        filterable: c.field !== 'status' && found.fields.find((f) => f.key === c.field)?.type !== 'ref',
        ...(cells[c.field] ? { render: cells[c.field] } : {}),
      }))
      .sort((a, b) => rank(a.field) - rank(b.field));
  }, [found, shown, createdLabel, cells]);
}

export function QueueTable({
  module, ariaLabel, shown, cells, createdLabel, statuses, startStatus = '', extra, filters, urgentFirst = false, sort = NEWEST, more, actions, nameField = shown[1]!, onOpen, emptyText, searchPlaceholder, bulkActions, reloadRef,
}: Props) {
  const { org } = usePortal();
  const [params] = useSearchParams();
  const own = useRef<(() => void) | null>(null);
  const reload = reloadRef ?? own;
  const fields = useQueueColumns(module, shown, createdLabel, cells);
  const columns = useMemo<DataColumn<PortalRecord>[]>(() => [
    ...fields.filter((c) => !c.hidden), ...(more ?? []), ...fields.filter((c) => c.hidden),
    ...(actions ? [{ field: 'actions', header: 'Actions', type: 'actions' as const, align: 'right' as const, render: actions }] : []),
  ], [fields, more, actions]);
  // What the link asked for when the page opened; after that the table's own controls decide.
  const [linked] = useState(() => linkedFilters(params, columns));
  const asked = linked.find((f) => f.field === 'status' && statuses?.some((s) => s.value === f.value))?.value;
  const [status, setStatus] = useState(asked ?? (linked.length ? '' : startStatus));
  const fetchRows = useCallback<FetchRows<PortalRecord>>(async (query, signal) => {
    const page = await tableRows(org.slug, module, tableBody(query, urgentFirst), signal);
    return { rows: page.items, total: page.total };
  }, [org.slug, module, urgentFirst]);
  useLiveReload([module], () => reload.current?.());
  const external: ColumnFilter[] = [...(filters ?? []), ...(status ? [{ field: 'status', op: 'eq', value: status } as const] : [])];

  return (
    <Stack spacing={1.5}>
      {statuses && (
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5} sx={{ alignItems: { sm: 'center' } }}>
          <Box sx={{ width: { xs: '100%', sm: 220 } }}><SelectField label="Status" value={status} onChange={setStatus} options={statuses} all="All statuses" /></Box>
          {extra}
        </Stack>
      )}
      <DataTable<PortalRecord>
        tableId={`support.${module}`}
        ariaLabel={ariaLabel}
        columns={columns}
        fetchRows={fetchRows}
        getRowId={(r) => r.id}
        rowLabel={(r) => String(r.values[nameField] ?? r.id)}
        onRowClick={onOpen && ((r) => onOpen(r.id))}
        externalFilters={external}
        initialFilters={linked.filter((f) => !asked || f.field !== 'status')}
        defaultSort={sort}
        emptyText={emptyText}
        searchPlaceholder={searchPlaceholder}
        bulkActions={bulkActions}
        refetchRef={reload}
        exportName={module}
      />
    </Stack>
  );
}
