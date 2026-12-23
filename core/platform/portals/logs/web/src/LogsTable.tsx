/**
 * The table of every log page: search, filters on any column, columns to choose, saved searches, exports, and for
 * owners and admins a delete that removes exactly the logs that were counted. Tabs over one field stay in the address.
 */
import {
  canManage, DataTable, DetailDrawer, displayValue, LogDetail, moduleColumns, notifySuccess, StatusChip, UrlTabs, usePortal,
  type BulkAction, type ColumnFilter, type DataColumn, type DataTableProps, type FetchRows, type Module, type PortalRecord, type TableQuery,
} from '@dashapp/platform-ui';
import { useCallback, useMemo, useRef, useState, type MutableRefObject, type ReactNode } from 'react';
import { deleteLogs, searchBody, searchLogs, tone, type Found } from './api.ts';

/** The most rows an export of everything found reads. */
export const EXPORT_LIMIT = 20_000;

type Props = Readonly<{
  module: Module;
  /** A select field as tabs: everything first, then one for each choice. */
  tabs?: { field: string; all: string };
  /** Filters always applied. */
  pinned?: readonly ColumnFilter[];
  /** The fields shown until the person chooses others. */
  columns: readonly string[];
  /** Columns worked out from a log, after the title. */
  extra?: readonly DataColumn<PortalRecord>[];
  empty: string;
  /** Opens a log somewhere else; without it a side panel shows every value. */
  onOpen?: (log: PortalRecord) => void;
  actions?: ReactNode;
  refetchRef?: MutableRefObject<(() => void) | null>;
  onQuery?: (query: TableQuery) => void;
  onFound?: (found: Found) => void;
  /** Formats of the Export menu, when it is not the usual CSV and Excel. */
  exportFormats?: DataTableProps<PortalRecord>['exportFormats'];
  /** Lines above the table of a PDF export. */
  exportNotes?: readonly string[];
}>;

/** The module's columns as a log shows them: any of them can be filtered, and states are coloured. */
function columnsOf(module: Module, shown: readonly string[], extra: readonly DataColumn<PortalRecord>[]): DataColumn<PortalRecord>[] {
  const all = moduleColumns(module).flatMap((column): DataColumn<PortalRecord>[] => {
    const field = module.fields.find((f) => f.key === column.field);
    if (!field) return [];
    const chip = (log: PortalRecord) => {
      const value = log.values[field.key];
      const colour = typeof value === 'string' ? tone(field.key, value) : undefined;
      return colour ? <StatusChip label={displayValue(field, value)} tone={colour} /> : column.render?.(log);
    };
    return [{ ...column, filterable: true, hidden: !shown.includes(field.key), render: chip }];
  });
  return [...all.slice(0, 1), ...extra, ...all.slice(1)];
}

/** Logs the portals write about money and campaigns: they are the books, so nobody deletes them here. */
const KEPT = ['payment-logs', 'campaign-logs', 'campaign-recipient-logs'];
const NONE: readonly DataColumn<PortalRecord>[] = [];

export function LogsTable(props: Props) {
  const { module, tabs, pinned = [] } = props;
  if (!tabs) return <Rows {...props} filters={pinned} />;
  const options = module.fields.find((f) => f.key === tabs.field)!.options!;
  const items = [{ value: 'all', label: tabs.all }, ...options.map((o) => ({ value: o.value, label: o.label }))];
  return (
    <UrlTabs label={`${module.name} by ${tabs.field}`} items={items}>
      {(tab) => <Rows {...props} filters={tab === 'all' ? pinned : [...pinned, { field: tabs.field, op: 'eq', value: tab }]} />}
    </UrlTabs>
  );
}

function Rows({ module, columns: shown, extra = NONE, filters, empty, onOpen, actions, refetchRef, onQuery, onFound, exportFormats, exportNotes }: Props & Readonly<{ filters: readonly ColumnFilter[] }>) {
  const { org, session } = usePortal();
  const [opened, setOpened] = useState<PortalRecord | null>(null);
  // When the number on screen was counted: a delete of everything found goes no further than that moment.
  const counted = useRef<Pick<Found, 'total' | 'at'>>({ total: 0, at: '' });
  const told = useRef(onFound);
  told.current = onFound;

  const fetchRows = useCallback<FetchRows<PortalRecord>>(async (query, signal) => {
    const found = await searchLogs(org.slug, module.id, query, signal);
    if (found.total !== counted.current.total || !counted.current.at) counted.current = { total: found.total, at: found.at };
    told.current?.(found);
    return { rows: found.items, total: found.total };
  }, [org.slug, module.id]);
  const columns = useMemo(() => columnsOf(module, shown, extra), [module, shown, extra]);

  const remove: BulkAction<PortalRecord> = {
    id: 'delete', label: 'Delete', destructive: true, scopes: ['rows', 'all'],
    confirm: (count) => `Delete ${count} ${count === 1 ? module.singular.toLowerCase() : module.name.toLowerCase()} for good?`,
    run: async (selection) => {
      if (selection.kind !== 'rows' && counted.current.total !== selection.count) throw new Error('More logs came in since these were counted. Reload the list and choose again.');
      const { deleted } = await deleteLogs(org.slug, module.id, selection.kind === 'rows'
        ? { ids: selection.ids }
        : { ...searchBody(selection.query), before: counted.current.at });
      counted.current = { total: 0, at: '' };
      notifySuccess(`Deleted ${deleted}.`);
    },
  };
  const mayDelete = canManage(session, org) && !KEPT.includes(module.id);

  return (
    <>
      <DataTable<PortalRecord>
        tableId={`logs.${module.id}`} ariaLabel={module.name} columns={columns} fetchRows={fetchRows} externalFilters={filters}
        getRowId={(log) => log.id} rowLabel={(log) => String(log.values[module.titleField] ?? log.id)}
        defaultSort={module.defaultSort} maxExportRows={EXPORT_LIMIT} exportFormats={exportFormats} exportNotes={exportNotes} emptyText={empty} refetchRef={refetchRef}
        onRowClick={onOpen ?? setOpened} onQueryChange={onQuery} toolbarActions={actions} bulkActions={mayDelete ? [remove] : undefined}
      />
      <DetailDrawer open={opened !== null} onClose={() => setOpened(null)} title={String(opened?.values[module.titleField] ?? '')} subtitle={module.singular}>
        {opened && <LogDetail module={module} record={opened} />}
      </DetailDrawer>
    </>
  );
}
