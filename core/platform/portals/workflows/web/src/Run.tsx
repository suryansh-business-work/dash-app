import { Card, KeyValues, Loading, Problem, request, Stat, tokens, useApi, useConfirm, useOrgStream, usePolling, usePortal, type Tone } from '@dashapp/platform-ui';
import ExpandMore from '@mui/icons-material/ExpandMore';
import Accordion from '@mui/material/Accordion';
import AccordionDetails from '@mui/material/AccordionDetails';
import AccordionSummary from '@mui/material/AccordionSummary';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Rating from '@mui/material/Rating';
import Slider from '@mui/material/Slider';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { Link as RouterLink, useNavigate } from 'react-router-dom';
import { at, flowPage, runAt, runPage, type Catalog, type RunDetail, type RunLine, type StepRow, type Turn } from './api.ts';
import { QuestionCard } from './Approvals.tsx';
import { Canvas, type Mark } from './Canvas.tsx';
import { count, Data, ENDED, Figures, KindIcon, lasted, Status, statusOf, triggerOf, useAct, WAITS, when } from './common.tsx';

/** How every step of the drawing went; one that ran several times shows its worst. */
export function marksOf(rows: readonly StepRow[]): Record<string, Mark> {
  const worst: Tone[] = ['neutral', 'good', 'info', 'bad'];
  const out: Record<string, Mark> = {};
  for (const r of rows) {
    const [label, tone] = statusOf(r.status);
    const old = out[r.node];
    const times = rows.filter((x) => x.node === r.node).length;
    const note = (r.wait && WAITS[r.wait]) || label;
    if (!old || worst.indexOf(tone) > worst.indexOf(old.tone)) out[r.node] = { tone, note: times > 1 ? `${note} (${times} times)` : note };
  }
  return out;
}

const took = (r: StepRow) => (r.startedAt && r.finishedAt ? `${((Date.parse(r.finishedAt) - Date.parse(r.startedAt)) / 1000).toFixed(1)} s` : '');

const TOOLS: Record<string, string> = {
  change_record: 'Changed a record', read_web: 'Read a web address', tell_team: 'Emailed a colleague', send_message: 'Sent a message', ask_person: 'Asked a person',
  finish: 'Finished', retried: 'Went on after a retry',
};

/** What an AI agent did, turn by turn, with its reasons. */
function Turns({ log, title }: Readonly<{ log: readonly Turn[]; title: string }>) {
  return (
    <Stack component="ol" aria-label={`What ${title} did`} spacing={1} sx={{ m: 0, pl: 2.5 }}>
      {log.map((t, n) => (
        <Box component="li" key={n}>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{`${TOOLS[t.tool] ?? t.tool}${t.done ? '' : ' (waiting)'}`}</Typography>
          {t.why && <Typography variant="body2" color="text.secondary">{t.why}</Typography>}
          {t.args !== null && <Data label={`Turn ${n + 1}: what it asked for`} value={t.args} />}
          {t.result !== null && <Data label={`Turn ${n + 1}: what came back`} value={t.result} />}
        </Box>
      ))}
    </Stack>
  );
}

function StepCard({ row }: Readonly<{ row: StepRow }>) {
  const shown = (v: unknown) => v !== null && v !== undefined;
  return (
    <Accordion disableGutters variant="outlined" slotProps={{ transition: { unmountOnExit: true } }}>
      <AccordionSummary expandIcon={<ExpandMore />}>
        <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap', minWidth: 0, flexGrow: 1, pr: 1 }}>
          <KindIcon kind={row.kind} />
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{row.title}</Typography>
          {row.path && <Typography variant="caption" color="text.secondary">{row.path.replace(/\/$/, '')}</Typography>}
          <Status status={row.status} />
          {row.exit && row.exit !== 'next' && <Typography variant="caption" color="text.secondary">{`left by "${row.exit}"`}</Typography>}
          <Typography variant="caption" color="text.secondary" sx={{ ml: 'auto' }}>{took(row)}</Typography>
        </Stack>
      </AccordionSummary>
      <AccordionDetails>
        <Stack spacing={1}>
          {row.error && <Alert severity="error">{row.error}</Alert>}
          {row.wait && <Alert severity="info">{`${WAITS[row.wait] ?? 'Waiting'}${row.wakeAt ? `, until ${when(row.wakeAt)}` : ''}`}</Alert>}
          <KeyValues items={[
            ['Started', when(row.startedAt)], ['Finished', when(row.finishedAt)], ['Tries', String(row.attempt)],
            ...(row.tokens ? [['AI tokens', count(row.tokens)] as [string, string]] : []), ...(row.changed ? [['Changed', row.changed] as [string, string]] : []),
          ]} />
          {shown(row.input) && <><Typography variant="caption">What it got</Typography><Data label={`Input of ${row.title}`} value={row.input} /></>}
          {row.log.length > 0 && <><Typography variant="caption">What it did</Typography><Turns log={row.log} title={row.title} /></>}
          {shown(row.output) && <><Typography variant="caption">What it gave</Typography><Data label={`Output of ${row.title}`} value={row.output} /></>}
        </Stack>
      </AccordionDetails>
    </Accordion>
  );
}

function Stars({ run, onSaved, org }: Readonly<{ run: RunDetail; onSaved: () => void; org: string }>) {
  const [stars, setStars] = useState(run.rating);
  const [comment, setComment] = useState(run.comment);
  const { busy, act } = useAct();
  const save = async () => { if (await act(() => request(runAt(org, run.id, '/rate'), { method: 'POST', body: { stars, comment } }), 'Thank you')) onSaved(); };
  return (
    <Card title="Was it useful?">
      <Stack spacing={1} sx={{ alignItems: 'flex-start' }}>
        <Rating value={stars} onChange={(_, next) => setStars(next ?? 0)} aria-label="Stars" />
        <TextField size="small" fullWidth label="Comment" value={comment} onChange={(e) => setComment(e.target.value)} />
        <Button size="small" variant="outlined" color="inherit" disabled={busy || (stars === run.rating && comment === run.comment)} onClick={() => void save()}>Save</Button>
        {run.ratedBy && <Typography variant="caption" color="text.secondary">{`Last rated by ${run.ratedBy}`}</Typography>}
      </Stack>
    </Card>
  );
}

/** Plays an ended run on its drawing, step by step. */
function Replay({ rows, at: shown, onAt }: Readonly<{ rows: readonly StepRow[]; at: number | null; onAt: (at: number | null) => void }>) {
  const [playing, setPlaying] = useState(false);
  const now = shown ?? rows.length;
  useEffect(() => {
    if (!playing) return undefined;
    const next = setTimeout(() => {
      if (now < rows.length) onAt(now + 1);
      else { setPlaying(false); onAt(null); }
    }, 800);
    return () => clearTimeout(next);
  }, [playing, now, rows.length, onAt]);
  return (
    <Stack direction="row" sx={{ alignItems: 'center', gap: 2, px: 1 }}>
      <Button size="small" variant="outlined" color="inherit" onClick={() => { if (!playing) onAt(shown ?? 0); setPlaying(!playing); }}>{playing ? 'Hold' : 'Replay'}</Button>
      <Slider size="small" aria-label="Steps shown" min={0} max={rows.length} value={now} onChange={(_, next) => onAt(next === rows.length ? null : next as number)} />
      <Typography variant="caption" noWrap sx={{ minWidth: 200 }}>{shown === null ? `All ${rows.length} steps` : `${now} of ${rows.length}${now ? `: ${rows[now - 1].title}` : ''}`}</Typography>
    </Stack>
  );
}

type Action = { action: string; label: string; done: string; ask?: string; askCreated?: string };
/** What can be done with a run as it is. */
export function actionsOf(run: RunDetail): Action[] {
  const ended = ENDED.includes(run.status);
  const undo = (run.undo.updates.length > 0 || run.undo.created.length > 0) && !run.undoneBy;
  return [
    ...(!ended && run.status !== 'paused' ? [{ action: 'pause', label: 'Pause', done: 'Paused' }] : []),
    ...(run.status === 'paused' ? [{ action: 'resume', label: 'Resume', done: 'It goes on' }] : []),
    ...(!ended ? [{ action: 'stop', label: 'Stop', done: 'Stopped', ask: 'It does not go on from here. What it already did stays.' }] : []),
    ...(['failed', 'stopped'].includes(run.status) ? [{ action: 'retry', label: 'Retry from the failed step', done: 'It goes on from there' }] : []),
    ...(ended && run.trigger !== 'undo' ? [{ action: 'rerun', label: 'Run again', done: 'A new run has started' }] : []),
    ...(ended && undo ? [{
      action: 'undo', label: 'Undo its changes', done: 'The old values are being put back',
      ask: `Puts ${run.undo.updates.length} changed or deleted records back as they were, with your rights.${run.undo.created.length ? ` ${run.undo.created.length} records it created stay unless you choose next to delete them.` : ''}`,
      askCreated: run.undo.created.length ? `${run.undo.created.length} records were created by this run. You can bring them back from the bin of their portal.` : undefined,
    }] : []),
  ];
}

/** One run: how it went step by step, live while it runs, and what can be done with it. */
export function Run({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const navigate = useNavigate();
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const { data: run, error, reload } = useApi<RunDetail>(runAt(org.slug, id));
  const { data: catalog } = useApi<Catalog>(at(org.slug, 'flow-catalog'));
  const [picked, setPicked] = useState<string | null>(null);
  /** How many steps of the replay are shown; null = all. */
  const [shown, setShown] = useState<number | null>(null);
  useOrgStream({ 'workflows.run': (event) => { if ((event as { id?: string }).id === id) reload(); } }, { onResync: reload });
  usePolling(reload, { intervalMs: 5000, enabled: Boolean(run && !ENDED.includes(run.status)) });

  if (error) return <Problem error={error} retry={reload} />;
  if (!run || !catalog) return <Loading />;
  const perform = async (a: Action) => {
    if (a.ask && !(await confirm({ title: `${a.label}?`, message: a.ask, confirmLabel: a.label }))) return;
    const deleteCreated = a.askCreated !== undefined && await confirm({ title: 'Delete the records it created?', message: a.askCreated, confirmLabel: 'Delete them', cancelLabel: 'Keep them', destructive: true });
    const options = { method: 'POST' as const, ...(a.action === 'undo' ? { body: { deleteCreated } } : {}) };
    const answer = await act(() => request<RunLine>(runAt(org.slug, id, `/${a.action}`), options), a.done);
    if (answer && answer.id !== id) navigate(runPage(org.slug, answer.id));
    else reload();
  };
  const open = run.approvals.filter((a) => a.status === 'open');
  const rows = picked ? run.stepRows.filter((r) => r.node === picked) : run.stepRows;
  const toRun = (to: string, text: string) => <Link component={RouterLink} to={runPage(org.slug, to)}>{text}</Link>;
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
        <Box sx={{ flexGrow: 1, minWidth: 0 }}>
          <Typography variant="h1">{run.name}</Typography>
          <Typography variant="body2" color="text.secondary">
            {`${run.test ? 'Test' : triggerOf(run.trigger)}${run.triggerLabel ? `: ${run.triggerLabel}` : ''} · `}
            <Link component={RouterLink} to={flowPage(org.slug, run.workflow)} color="inherit">{`version ${run.revision}`}</Link>
          </Typography>
          <Typography variant="caption" color="text.secondary">{`${when(run.startedAt ?? run.createdAt)}, ${run.startedBy ? `started by ${run.startedBy}` : 'started on its own'}, with the rights of ${run.person}`}</Typography>
        </Box>
        <Status status={run.status} />
        {run.mayControl && actionsOf(run).map((a) => <Button key={a.action} size="small" variant="outlined" color="inherit" disabled={busy} onClick={() => void perform(a)}>{a.label}</Button>)}
      </Stack>
      {run.error && <Alert severity={run.status === 'failed' ? 'error' : 'info'}>{run.error}</Alert>}
      {open.map((q) => <QuestionCard key={q.id} question={q} onAnswered={reload} />)}
      <Figures>
        <Stat label="Took" value={lasted(run.seconds)} />
        <Stat label="Steps" value={count(run.steps)} />
        <Stat label="Records changed" value={count(run.changes)} />
        <Stat label="AI tokens" value={count(run.tokens)} />
      </Figures>
      <Canvas drawing={run.drawing} catalog={catalog} selected={picked} onSelect={setPicked} marks={marksOf(shown === null ? run.stepRows : run.stepRows.slice(0, shown))} height={360} />
      {ENDED.includes(run.status) && run.stepRows.length > 1 && <Replay rows={run.stepRows} at={shown} onAt={setShown} />}
      <Card title={picked ? 'This step' : 'Steps'} action={picked && <Button size="small" color="inherit" onClick={() => setPicked(null)}>Show every step</Button>}>
        {rows.length === 0 ? <Typography variant="body2" color="text.secondary">Nothing has run here.</Typography> : rows.map((r) => <StepCard key={r.id} row={r} />)}
      </Card>
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 1.5, alignItems: 'start' }}>
        <Card title="What it started with">
          <Data label="Inputs" value={run.event ? { inputs: run.inputs, event: run.event } : run.inputs} />
        </Card>
        {run.output !== null && <Card title="Its result"><Data label="Result" value={run.output} /></Card>}
        {(run.parent || run.origin || run.undoneBy || run.children.length > 0) && (
          <Card title="Runs that belong to it">
            <Stack spacing={0.5} sx={{ '& a': { color: tokens.text } }}>
              {run.parent && toRun(run.parent.run, 'The run that started it')}
              {run.origin && toRun(run.origin, run.trigger === 'undo' ? 'The run it undoes' : 'The run it repeats')}
              {run.undoneBy && toRun(run.undoneBy, 'The run that undid it')}
              {run.children.map((c) => <span key={c.id}>{toRun(c.id, c.name)}{` · ${statusOf(c.status)[0]}`}</span>)}
            </Stack>
          </Card>
        )}
        {ENDED.includes(run.status) && <Stars key={`${run.rating}-${run.comment}`} run={run} org={org.slug} onSaved={reload} />}
      </Box>
    </Stack>
  );
}
