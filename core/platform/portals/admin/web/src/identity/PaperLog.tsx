/** Every step of the checks, and who opened a number or a file. */
import { DataTable, msg, request, t, usePortal, type ColumnFilter, type DataColumn, type FetchRows } from '@dashapp/platform-ui';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import { useCallback, useMemo, useState } from 'react';
import { text } from '../common.tsx';
import { logPath, type Line, type Lines } from './api.ts';
import { WHAT } from './words.tsx';

const HEADS = { by: msg('Who'), label: msg('Document'), person: msg('Of'), text: msg('Text') };

export function PaperLog() {
  const { org } = usePortal();
  const [days, setDays] = useState('30');
  const within = useMemo<ColumnFilter[]>(() => [{ field: 'days', op: 'eq', value: days }], [days]);
  const columns = useMemo<DataColumn<Line>[]>(() => {
    // The server sorts by the time and filters by what happened.
    const plain = (field: keyof typeof HEADS): DataColumn<Line> => ({ field, header: t(HEADS[field]), sortable: false, filterable: false, render: (l) => l[field] || '—' });
    return [
      { field: 'at', header: t('When'), type: 'datetime', sortable: false, filterable: false },
      plain('by'),
      { field: 'what', header: t('What'), type: 'enum', options: Object.entries(WHAT).map(([value, label]) => ({ value, label })), sortable: false },
      plain('label'), plain('person'), plain('text'),
    ];
  }, []);
  const fetchRows = useCallback<FetchRows<Line>>(async (query, signal) => {
    const { items, total } = await request<Lines>(logPath(org.slug, query), { signal });
    return { rows: items, total };
  }, [org.slug]);
  return (
    <DataTable<Line>
      tableId="admin-identity-log"
      ariaLabel={t('Log')}
      columns={columns}
      fetchRows={fetchRows}
      getRowId={(l) => l.id}
      externalFilters={within}
      searchPlaceholder={t('Search by address')}
      emptyText={t('Nothing happened in these days.')}
      toolbarActions={(
        <TextField select label={t('Days')} value={days} onChange={text(setDays)} size="small" sx={{ minWidth: 140 }}>
          {['1', '7', '30', '90', '365'].map((d) => <MenuItem key={d} value={d}>{d === '1' ? t('Last day') : t('Last {{days}} days', { days: d })}</MenuItem>)}
        </TextField>
      )}
    />
  );
}
