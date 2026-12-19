import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { t } from '../i18n/texts.ts';
import { listQuery, moduleApi, request, withQuery } from '../api.ts';
import { usePortal } from '../context.ts';
import { onRecordsChanged } from '../engine/happened.ts';
import { isNumericField } from '../fields.ts';
import { ChangeLogButton } from '../records/ChangeLog.tsx';
import { FieldValue } from '../records/FieldValue.tsx';
import { columnFilters, useAddressFilters } from '../sections/listFilters.ts';
import type { Field, Module, PortalRecord, RecordPage } from '../types.ts';
import { DataTable, type DataTableProps } from './DataTable.tsx';
import type { ColumnType, DataColumn, FetchRows, TableQuery } from './model.ts';

const TYPE: Partial<Record<Field['type'], ColumnType>> = {
  number: 'number', currency: 'number', date: 'date', datetime: 'datetime', boolean: 'boolean', select: 'enum', multiselect: 'enum',
};

/**
 * DataTable columns for a module's fields: the title field first, then every field (fields not marked `list` start
 * hidden in the column chooser), then Updated. Sorting follows the engine (no lists, long text, refs or files);
 * filtering only on fields the module marks `filter` with a select, multiselect or boolean type, which is what the
 * engine's `f.<field>=` query answers.
 */
export function moduleColumns(module: Module): DataColumn<PortalRecord>[] {
  const ordered = [...module.fields].sort((a, b) => Number(b.key === module.titleField) - Number(a.key === module.titleField));
  const columns = ordered.filter((field) => field.type !== 'file' || field.list).map<DataColumn<PortalRecord>>((field) => {
    const type = TYPE[field.type] ?? 'text';
    const listy = field.type === 'multiselect' || field.type === 'tags';
    return {
      field: field.key,
      header: field.label,
      type,
      options: field.options,
      hidden: !field.list && field.key !== module.titleField,
      hideable: field.key !== module.titleField,
      sortable: !listy && !['longtext', 'ref', 'file'].includes(field.type),
      filterable: Boolean(field.filter) && ['select', 'multiselect', 'boolean'].includes(field.type),
      align: isNumericField(field) ? 'right' : 'left',
      value: (record) => record.values[field.key],
      exportValue: field.type === 'ref' ? (record) => record.refs?.[field.key]?.title ?? null : undefined,
      render: (record) => <FieldValue field={field} value={record.values[field.key]} link={record.refs?.[field.key]} />,
    };
  });
  return [...columns, { field: 'updatedAt', header: t('Updated'), type: 'datetime', value: (record) => record.updatedAt, filterable: false }];
}

/** The engine's list query for a DataTable query: `q`, `f.<field>=` for one-value filters, sort and paging. */
export function moduleListQuery(query: TableQuery): string {
  const filters: Record<string, string> = {};
  for (const filter of query.filters) {
    if (filter.op === 'is_true') filters[filter.field] = 'true';
    else if (filter.op === 'is_false') filters[filter.field] = 'false';
    else if (filter.op === 'eq' && filter.value) filters[filter.field] = filter.value;
    else if (filter.op === 'in' && filter.values?.length) filters[filter.field] = filter.values[0]!;
  }
  const pageSize = [10, 25, 50, 100].includes(query.pageSize) ? query.pageSize : 100;
  return listQuery({ q: query.search, filters, sort: query.sort ?? undefined, page: query.page, pageSize });
}

/** A `fetchRows` over a module of the open organization (memoised per org and module). */
export function useModuleRows(module: Module): FetchRows<PortalRecord> {
  const { org } = usePortal();
  return useCallback<FetchRows<PortalRecord>>(async (query, signal) => {
    const page = await request<RecordPage>(withQuery(moduleApi(org.slug, module.id), moduleListQuery(query)), { signal });
    return { rows: page.items, total: page.total };
  }, [org.slug, module.id]);
}

type ModuleTableProps = Omit<DataTableProps<PortalRecord>, 'columns' | 'rows' | 'fetchRows' | 'getRowId' | 'ariaLabel'> & {
  module: Module;
  ariaLabel?: string;
  /** The button that opens the change log of the rows on screen (default on). */
  changeLog?: boolean;
  /** Changes the generated columns (add a computed column, replace a cell). */
  columns?: (columns: DataColumn<PortalRecord>[]) => DataColumn<PortalRecord>[];
};

/**
 * A module's records in a DataTable (saved views, chooser, selection, export) instead of the plain `RecordTable`.
 * Filters the engine cannot answer are not offered. `bulkActions={useBulkDelete(module)}` lets people delete many rows.
 */
export function ModuleDataTable({ module, ariaLabel, changeLog = true, columns: change, ...rest }: Readonly<ModuleTableProps>) {
  const [view, setView] = useState('');
  const inner = useRef<(() => void) | null>(null);
  const refetchRef = rest.refetchRef ?? inner;
  useEffect(() => onRecordsChanged(module.id, () => refetchRef.current!()), [module.id, refetchRef]);
  const fetchRows = useModuleRows(module);
  const asked = useAddressFilters(module);
  const columns = useMemo(() => (change ? change(moduleColumns(module)) : moduleColumns(module)), [module, change]);
  return (
    <DataTable<PortalRecord>
      ariaLabel={ariaLabel ?? module.name}
      columns={columns}
      fetchRows={fetchRows}
      getRowId={(record) => record.id}
      rowLabel={(record) => String(record.values[module.titleField] ?? record.id)}
      initialFilters={columnFilters(module, asked)}
      {...rest}
      refetchRef={refetchRef}
      onQueryChange={(query, total) => { setView(moduleListQuery(query)); rest.onQueryChange?.(query, total); }}
      toolbarActions={<>{changeLog && <ChangeLogButton module={module} view={view} />}{rest.toolbarActions}</>}
      defaultSort={rest.defaultSort ?? module.defaultSort}
    />
  );
}
