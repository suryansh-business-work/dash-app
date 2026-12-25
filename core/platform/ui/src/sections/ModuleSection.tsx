import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Skeleton from '@mui/material/Skeleton';
import Snackbar from '@mui/material/Snackbar';
import Stack from '@mui/material/Stack';
import { useEffect, useState } from 'react';
import { t } from '../i18n/texts.ts';
import { ApiError, boardQuery, errorMessage, listQuery, moduleApi, recordApi, request, useApi, withQuery } from '../api.ts';
import { usePortal } from '../context.ts';
import { useBulkDelete } from '../engine/bulk.ts';
import { onRecordsChanged } from '../engine/happened.ts';
import { recordTitle } from '../fields.ts';
import { ModuleToolbar, type ModuleView } from '../records/ModuleToolbar.tsx';
import { RecordBoard } from '../records/RecordBoard.tsx';
import { RecordDialog } from '../records/RecordDialog.tsx';
import { RecordTable } from '../records/RecordTable.tsx';
import { ModuleDataTable } from '../table/moduleTable.tsx';
import type { Board, Module, PortalRecord, RecordPage, Sort } from '../types.ts';
import { useDebounced } from '../hooks.ts';
import { useAddressFilters } from './listFilters.ts';
import { SectionHeader } from './SectionHeader.tsx';
import { themePalette } from '../brand/colorThemes.ts';
import { useColorMode } from '../colorMode.tsx';

type Notice = { id: number; message: string; undo?: PortalRecord };
let lastNotice = 0;

/**
 * A module's records: search, filters, sort, table or board, create, edit, delete with undo, and restore.
 * `createUrl`: for a module written by its extension (`writes: 'extension'`), the extension's route that takes a new
 * record; its records stay read-only here, but "New" works through that route.
 * `onOpen`: what a click on a record does instead of opening its form (a page of its own).
 * `level`: 1 when it is the whole page; a part of a portal's own page has an h2.
 */
export function ModuleSection({ module, title, createUrl, level = 2, onOpen }: Readonly<{ module: Module; title: string; createUrl?: string; level?: 1 | 2; onOpen?: (record: PortalRecord) => void }>) {
  const { org, session } = usePortal();
  const base = moduleApi(org.slug, module.id);
  const [view, setView] = useState<ModuleView>('table');
  const [query, setQuery] = useState('');
  const [filters, setFilters] = useState(useAddressFilters(module));
  const [deleted, setDeleted] = useState(false);
  const [paging, setPaging] = useState({ page: 1, pageSize: 25 });
  const [sort, setSort] = useState<Sort>(module.defaultSort);
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const open = onOpen ?? setEditing;
  const [problem, setProblem] = useState<{ message: string; conflict: boolean } | null>(null);
  const [notices, setNotices] = useState<Notice[]>([]);
  const search = useDebounced(query, 300);
  const { mode, colorTheme } = useColorMode();

  const [selecting, setSelecting] = useState(false);
  const bulkActions = useBulkDelete(module);
  const board = view === 'board' && !!module.boardField && !deleted;
  const listed = listQuery({ q: search, filters, sort, page: paging.page, pageSize: paging.pageSize, deleted });
  const table = useApi<RecordPage>(board || selecting ? null : withQuery(base, listed));
  const columns = useApi<Board>(board ? withQuery(`${base}/board`, boardQuery(search, filters)) : null);
  const active = board ? columns : table;
  const reload = active.reload;
  useEffect(() => onRecordsChanged(module.id, reload), [module.id, reload]);
  const firstPage = () => setPaging((current) => ({ ...current, page: 1 }));
  const writable = module.writes !== 'extension';
  const name = (record: PortalRecord) => recordTitle(module.titleField, record, module.singular);

  const notice = notices[0];
  const tell = (message: string, undo?: PortalRecord) => setNotices([{ id: ++lastNotice, message, undo }]);
  // Only the notice itself: the timer of one must not take away the next, which may have come a moment before.
  const hide = () => setNotices((shown) => shown.filter((one) => one !== notice));

  const run = async (action: () => Promise<unknown>) => {
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem({ message: errorMessage(error), conflict: error instanceof ApiError && error.status === 409 });
    } finally {
      reload();
    }
  };

  const restore = (record: PortalRecord) => run(async () => {
    await request(`${recordApi(org.slug, module.id, record.id)}/restore`, { method: 'POST' });
    tell(t('Restored “{{record}}”.', { record: name(record) }));
  });
  const remove = (record: PortalRecord) => run(async () => {
    await request(withQuery(recordApi(org.slug, module.id, record.id), `version=${record.version}`), { method: 'DELETE' });
    tell(t('Deleted “{{record}}”.', { record: name(record) }), record);
  });
  const undo = notice?.undo;
  const move = (record: PortalRecord, value: string) => run(() => request(recordApi(org.slug, module.id, record.id), {
    method: 'PUT',
    body: { version: record.version, values: { ...record.values, [module.boardField as string]: value } },
  }));

  return (
    <Stack spacing={1.5} sx={{ position: 'relative' }}>
      <SectionHeader title={title} description={module.description} level={level} />
      {selecting ? (
        <ModuleDataTable
          module={module} tableId={`select.${module.id}`} bulkActions={bulkActions} savedViews={false} onRowClick={open}
          toolbarActions={<Button variant="contained" color="inherit" onClick={() => { setSelecting(false); reload(); }}>{t('Done')}</Button>}
        />
      ) : <ModuleToolbar
        module={module} listed={listed} onSelect={writable && !board && !deleted ? () => setSelecting(true) : undefined}
        query={query} onQuery={(value) => { setQuery(value); firstPage(); }}
        filters={filters} onFilter={(key, value) => { setFilters((current) => ({ ...current, [key]: value })); firstPage(); }}
        deleted={deleted} onDeleted={(value) => { setDeleted(value); firstPage(); }}
        view={view} onView={setView} onCreate={writable || (createUrl && !org.limits?.readOnly) ? () => setEditing('new') : undefined}
      />}
      {problem && (
        <Alert severity={problem.conflict ? 'warning' : 'error'} onClose={() => setProblem(null)} action={problem.conflict ? <Button color="inherit" onClick={() => { setProblem(null); reload(); }}>{t('Reload')}</Button> : undefined}>
          {problem.conflict ? t('Someone else changed this record. Reload to see the latest version.') : problem.message}
        </Alert>
      )}
      {active.error && <Alert severity="error" action={<Button color="inherit" onClick={reload}>{t('Retry')}</Button>}>{active.error.message}</Alert>}
      {/* Over the page, not in it: a row that moves while somebody presses its button loses the press. */}
      {active.loading && active.data && <LinearProgress aria-label={t('Loading {{module}}', { module: module.name })} sx={{ position: 'absolute', left: 0, right: 0, height: 2 }} />}
      {!selecting && !active.data && !active.error && <Skeleton variant="rounded" height={280} />}
      {!board && !selecting && table.data && (
        <RecordTable
          module={module} page={table.data} apps={session.apps} deleted={deleted}
          sort={sort} onSort={(next) => { setSort(next); firstPage(); }}
          onPage={(page, pageSize) => setPaging({ page, pageSize })}
          onOpen={open} onDelete={writable ? (record) => void remove(record) : undefined} onRestore={writable ? (record) => void restore(record) : undefined}
        />
      )}
      {board && columns.data && <RecordBoard module={module} columns={columns.data.columns} apps={session.apps} onOpen={open} onMove={writable ? (record, value) => void move(record, value) : undefined} />}
      {editing && (
        <RecordDialog
          org={org.slug} module={module} record={editing === 'new' ? null : editing} apps={session.apps} createUrl={createUrl}
          onClose={() => setEditing(null)}
          onSaved={(saved) => { setEditing(null); tell(t('Saved “{{record}}”.', { record: name(saved) })); reload(); }}
        />
      )}
      <Snackbar
        key={notice?.id} open={!!notice} autoHideDuration={undo ? 8000 : 4000} onClose={(_, reason) => reason !== 'clickaway' && hide()}
        message={notice?.message}
        action={undo ? (
          <Button size="small" sx={{ color: themePalette(colorTheme ?? 'dash', mode === 'dark' ? 'light' : 'dark').accentText }} onClick={() => { hide(); void restore(undo); }}>{t('Undo')}</Button>
        ) : undefined}
      />
    </Stack>
  );
}
