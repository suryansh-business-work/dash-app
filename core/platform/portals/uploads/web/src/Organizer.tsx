/** The media organizer: plan how loose files go into folders, look at the plan, apply it, or take a run back. */
import {
  type DataColumn, DataTable, errorMessage, FormDialog, FormSelect, FormSwitch, formatDateTime, notifyError, notifySuccess, Problem, request, SectionHeader, StatusChip, type Tone,
  useApi, useConfirm, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useCallback, useRef, useState } from 'react';
import { libraryApi, useLibrary } from './api.ts';

type Counts = { pending: number; done: number; inPlace: number; failed: number; rolledBack: number };
type Run = { id: string; rule: string; scope: string; status: 'planned' | 'applied' | 'rolled-back'; dryRun: boolean; by: string; startedAt: string; appliedAt: string | null; rolledBackAt: string | null; counts: Counts };
type Rule = { key: string; label: string };
type Runs = { items: Run[]; rules: Rule[]; maxFiles: number };
type Move = { id: string; file: string; name: string; from: string | null; to: string; status: string; error: string | null };
type RunPage = Run & { files: Move[]; total: number; page: number; pageSize: number };

const STATUS: Record<Run['status'], { label: string; tone: Tone }> = { planned: { label: 'Preview', tone: 'info' }, applied: { label: 'Applied', tone: 'good' }, 'rolled-back': { label: 'Rolled back', tone: 'neutral' } };
const MOVE: Record<string, { label: string; tone: Tone }> = {
  pending: { label: 'Waiting', tone: 'info' }, done: { label: 'Moved', tone: 'good' }, 'in-place': { label: 'Already there', tone: 'neutral' }, failed: { label: 'Not moved', tone: 'bad' }, 'rolled-back': { label: 'Put back', tone: 'neutral' },
};
const SCOPES = [{ value: 'unfiled', label: 'Only files in no folder' }, { value: 'all', label: 'Every file of the library' }];
const PLAN = y.object({ rule: y.string().required('Choose a way.'), scope: y.string().required(), now: y.boolean() });

function Plan({ rules, max, onClose, onMade }: Readonly<{ rules: Rule[]; max: number; onClose: () => void; onMade: (run: RunPage) => void }>) {
  const { org } = useLibrary();
  const form = useSchemaForm(PLAN, {
    defaultValues: { rule: rules[0]!.key, scope: 'unfiled', now: false },
    onSubmit: async ({ rule, scope, now }) => onMade(await request<RunPage>(libraryApi(org, '/organizer'), { method: 'POST', body: { rule, scope, dryRun: !now } })),
  });
  return (
    <FormDialog title="Organize files" description={`Files go into folders by a rule. The first ${max} files are planned in one run. A preview moves nothing.`} submitLabel="Plan it" onClose={onClose} form={form}>
      <FormSelect name="rule" label="Put files in folders" options={rules.map((r) => ({ value: r.key, label: r.label }))} />
      <FormSelect name="scope" label="Which files" options={SCOPES} />
      <FormSwitch name="now" label="Move the files now, without a preview" />
    </FormDialog>
  );
}

function Files({ id, status, stamp }: Readonly<{ id: string; status: string; stamp: number }>) {
  const { org } = useLibrary();
  const columns: DataColumn<Move>[] = [
    { field: 'name', header: 'File', hideable: false, filterable: false, sortable: false },
    { field: 'from', header: 'Was in', filterable: false, sortable: false, value: (m) => m.from ?? 'Top level' },
    { field: 'to', header: 'Goes to', filterable: false, sortable: false },
    { field: 'status', header: 'State', filterable: false, sortable: false, render: (m) => <StatusChip {...MOVE[m.status]!} /> },
    { field: 'error', header: 'Why not', filterable: false, sortable: false },
  ];
  const fetchRows = useCallback(async (q: { page: number; pageSize: number }, signal?: AbortSignal) => {
    const page = await request<RunPage>(`${libraryApi(org, `/organizer/${id}`)}?page=${q.page}&pageSize=${q.pageSize}`, { signal });
    return { rows: page.files, total: page.total };
  }, [org, id, stamp, status]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <DataTable<Move> tableId="uploads-organizer-files" ariaLabel="Files of the run" columns={columns} fetchRows={fetchRows} getRowId={(m) => m.id} savedViews={false} emptyText="No files in this run." />
  );
}

export function Organizer({ title }: Readonly<{ title: string }>) {
  const { org, admin } = useLibrary();
  const confirm = useConfirm();
  const runs = useApi<Runs>(admin ? libraryApi(org, '/organizer') : null);
  const [planning, setPlanning] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const [stamp, setStamp] = useState(0);
  const busy = useRef(false);
  if (!admin) return <Alert severity="info">Only owners and admins organize files.</Alert>;
  const step = async (run: Run, what: 'apply' | 'rollback') => {
    const [question, message, label] = what === 'apply'
      ? [`Move ${run.counts.pending} files?`, 'Files go into folders as the preview shows. A file that was moved by someone since is left alone. You can roll the run back.', 'Move the files']
      : ['Roll this run back?', 'Every file it moved goes back to the folder it came from. Folders the run made are removed when they are empty.', 'Roll back'];
    if (busy.current || !(await confirm({ title: question, message, confirmLabel: label }))) return;
    busy.current = true;
    try {
      await request(libraryApi(org, `/organizer/${run.id}/${what}`), { method: 'POST' });
      notifySuccess(what === 'apply' ? 'The files were moved.' : 'The run was rolled back.');
      setStamp((n) => n + 1);
      runs.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      busy.current = false;
    }
  };
  const columns: DataColumn<Run>[] = [
    { field: 'startedAt', header: 'Started', type: 'datetime', hideable: false, render: (r) => formatDateTime(r.startedAt) },
    { field: 'rule', header: 'Way', value: (r) => runs.data!.rules.find((x) => x.key === r.rule)?.label ?? r.rule },
    { field: 'status', header: 'State', render: (r) => <StatusChip {...STATUS[r.status]} /> },
    { field: 'counts', header: 'Files', filterable: false, sortable: false, value: (r) => `${r.counts.pending} waiting, ${r.counts.done} moved, ${r.counts.failed} not moved, ${r.counts.rolledBack} put back` },
    { field: 'by', header: 'By' },
    { field: 'actions', header: 'Actions', type: 'actions', render: (r) => (
      <Stack direction="row" spacing={1}>
        <Button size="small" onClick={() => setOpen(open === r.id ? null : r.id)}>{open === r.id ? 'Hide files' : 'Files'}</Button>
        {r.status === 'planned' && <Button size="small" variant="contained" onClick={() => void step(r, 'apply')}>Move the files</Button>}
        {r.status === 'applied' && <Button size="small" color="error" onClick={() => void step(r, 'rollback')}>Roll back</Button>}
      </Stack>
    ) },
  ];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="File the library's loose files into folders by kind, month or person. Plan first, look, then move. A run can be rolled back." actions={<Button variant="contained" disabled={!runs.data} onClick={() => setPlanning(true)}>Organize files</Button>} />
      {runs.error && <Problem error={runs.error} retry={runs.reload} />}
      {runs.data && <DataTable<Run> tableId="uploads-organizer" ariaLabel="Organizer runs" columns={columns} rows={runs.data.items} getRowId={(r) => r.id} defaultSort={{ field: 'startedAt', dir: 'desc' }} savedViews={false} emptyText="No runs yet." />}
      {open && <Files key={open} id={open} status={runs.data?.items.find((r) => r.id === open)?.status ?? ''} stamp={stamp} />}
      {planning && runs.data && (
        <Plan rules={runs.data.rules} max={runs.data.maxFiles} onClose={() => setPlanning(false)} onMade={(run) => { setPlanning(false); setOpen(run.id); runs.reload(); }} />
      )}
    </Stack>
  );
}
