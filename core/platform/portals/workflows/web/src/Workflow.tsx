import { Loading, Problem, request, UrlTabs, useApi, useConfirm, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink, useNavigate } from 'react-router-dom';
import { at, flowAt, flowPage, runPage, type Catalog, type Flow } from './api.ts';
import { Builder } from './Builder.tsx';
import { Status, useAct, useOpened, when } from './common.tsx';
import { Details, Insights, Versions } from './FlowTabs.tsx';
import { Ideas } from './Ideas.tsx';
import { RunDialog } from './Inputs.tsx';
import { RunList } from './Runs.tsx';

const TABS = [
  { value: 'drawing', label: 'Drawing' }, { value: 'runs', label: 'Runs' }, { value: 'figures', label: 'Figures' },
  { value: 'versions', label: 'Versions' }, { value: 'about', label: 'About' },
];

type Props = Readonly<{ flow: Flow; catalog: Catalog; org: string; onSaved: (flow: Flow) => void }>;

function Page({ flow, catalog, org, onSaved }: Props) {
  const navigate = useNavigate();
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const [dirty, setDirty] = useState(false);
  const [started, setStarted] = useState<'run' | 'test' | null>(null);
  const { workflow: w, live, may } = flow;
  const here = flowAt(org, w.id);
  const { name } = w.values;
  const change = async (work: () => Promise<Flow>, done: string) => {
    const answer = await act(work, done);
    if (answer) onSaved(answer);
  };
  const makeLive = () => change(() => request<Flow>(`${here}/live`, { method: 'POST' }), 'Live: it runs from now on');
  const pause = async () => {
    if (await confirm({ title: `Pause ${name}?`, message: 'It starts no new runs. Runs on their way finish.', confirmLabel: 'Pause' })) {
      await change(() => request<Flow>(`${here}/live`, { method: 'DELETE' }), 'Paused');
    }
  };
  const copy = async () => {
    const answer = await act(() => request<Flow>(at(org, 'flows'), { method: 'POST', body: { copyOf: w.id } }), 'Copied as a new draft');
    if (answer) navigate(flowPage(org, answer.workflow.id));
  };
  const remove = async () => {
    const message = 'Its schedules go with it. Its runs stay until they are cleaned up.';
    if (!(await confirm({ title: `Delete ${name}?`, message, confirmLabel: 'Delete', destructive: true }))) return;
    if (await act(() => request(here, { method: 'DELETE' }), 'Deleted')) navigate(`/o/${org}/workflows`);
  };
  const unready = dirty || flow.issues.some((i) => i.level === 'error');
  const button = (label: string, onClick: () => unknown, off = false) => (
    <Button size="small" variant="outlined" color="inherit" disabled={busy || off} onClick={() => void onClick()}>{label}</Button>
  );
  const inputs = started === 'run' ? catalog.workflows.find((x) => x.id === w.id)?.inputs : null;
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
        <Box sx={{ flexGrow: 1, minWidth: 0 }}>
          <Link component={RouterLink} to={`/o/${org}/workflows`} variant="caption" color="inherit">All workflows</Link>
          <Typography variant="h1">{name}</Typography>
          <Typography variant="body2" color="text.secondary">
            {`Version ${flow.revision}`}{live && live.revision !== flow.revision && `, version ${live.revision} is live`}{dirty && ', with changes that are not saved'}
          </Typography>
        </Box>
        <Status status={w.values.status} />
        {live && button('Run', () => setStarted('run'), !may.run)}
        {may.edit && button('Test', () => setStarted('test'), unready)}
        {live && may.manage && button('Pause', pause)}
        {may.manage && live?.revision !== flow.revision && (
          <Button size="small" variant="contained" color="inherit" disabled={busy || unready} onClick={() => void makeLive()}>{live ? `Make version ${flow.revision} live` : 'Make it live'}</Button>
        )}
        {button('Copy', copy)}
        {may.edit && !live && button('Delete', remove)}
      </Stack>
      {live?.skipped && <Alert severity="warning">{`It did not start on an event (${when(live.skippedAt)}): ${live.skipped}`}</Alert>}
      {!live && !may.manage && <Alert severity="info">An owner or admin makes it live once it is ready.</Alert>}
      <UrlTabs items={TABS} label="Workflow">
        {(tab) => (
          <>
            {/* Kept while other tabs are open, so what is not saved yet is not lost. */}
            <Box hidden={tab !== 'drawing'}><Builder key={flow.revision} flow={flow} catalog={catalog} org={org} onSaved={onSaved} onDirty={setDirty} /></Box>
            {tab === 'runs' && <RunList workflow={w.id} />}
            {tab === 'figures' && <Stack spacing={1.5}><Insights flow={flow} catalog={catalog} org={org} /><Ideas flow={flow} org={org} onSaved={onSaved} /></Stack>}
            {tab === 'versions' && <Versions flow={flow} catalog={catalog} org={org} onSaved={onSaved} />}
            {tab === 'about' && <Details flow={flow} catalog={catalog} org={org} onSaved={onSaved} />}
          </>
        )}
      </UrlTabs>
      {started && (
        <RunDialog
          org={org} test={started === 'test'} flow={{ id: w.id, name, inputs: inputs ?? flow.drawing.inputs }}
          onClose={() => setStarted(null)} onStarted={(run) => navigate(runPage(org, run.id))}
        />
      )}
    </Stack>
  );
}

/** One workflow: its drawing, runs, figures, versions and details. */
export function Workflow() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Flow>(flowAt(org.slug, useOpened()));
  const catalog = useApi<Catalog>(at(org.slug, 'flow-catalog'));
  const [saved, setSaved] = useState<Flow | null>(null);
  const failed = error ?? catalog.error;
  if (failed) return <Problem error={failed} retry={() => { reload(); catalog.reload(); }} />;
  if (!data || !catalog.data) return <Loading />;
  return <Page flow={saved ?? data} catalog={catalog.data} org={org.slug} onSaved={(next) => { setSaved(next); catalog.reload(); }} />;
}
