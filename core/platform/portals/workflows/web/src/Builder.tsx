import { Card, FormDialog, FormText, request, tokens, useApi, useConfirm, useSchemaForm, y } from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import AutoAwesome from '@mui/icons-material/AutoAwesome';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import ListSubheader from '@mui/material/ListSubheader';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type KeyboardEvent } from 'react';
import { at, flowAt, type Catalog, type Draft, type Drawing, type Edge, type Figures, type Flow, type Issue, type Step } from './api.ts';
import { Around } from './Around.tsx';
import { Canvas, type Mark } from './Canvas.tsx';
import { KindIcon, useAct } from './common.tsx';
import { added, changed, connected, copied, cut, exitsOf, moved, nameOf, opened, recorded, redone, removed, tidied, undone, whyNot } from './graph.ts';
import { offersFor } from './offers.ts';
import { StepForm } from './StepForm.tsx';
import { asksFirst, TrustSwitch } from './Trust.tsx';

const GROUPS = ['Portals', 'AI', 'Logic', 'Data', 'People'];

/** The steps one can add, by group. */
function AddStep({ catalog, onAdd }: Readonly<{ catalog: Catalog; onAdd: (kind: string) => void }>) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const items = GROUPS.flatMap((group) => [
    <ListSubheader key={group} disableSticky sx={{ lineHeight: '28px' }}>{group}</ListSubheader>,
    ...catalog.kinds.kinds.filter((k) => k.group === group).map((k) => (
      <MenuItem key={k.kind} dense title={k.description} onClick={() => { setAnchor(null); onAdd(k.kind); }} sx={{ gap: 1 }}><KindIcon kind={k.kind} />{k.label}</MenuItem>
    )),
  ]);
  return (
    <>
      <Button size="small" variant="contained" color="inherit" startIcon={<Add />} onClick={(e) => setAnchor(e.currentTarget)}>Add a step</Button>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={() => setAnchor(null)} slotProps={{ paper: { sx: { maxHeight: 460 } } }}>{items}</Menu>
    </>
  );
}

type LeadsProps = Readonly<{
  step: Step; drawing: Drawing; catalog: Catalog; disabled: boolean; onConnect: (edge: Edge) => void; onCut: (edge: Edge) => void;
}>;

/** Where a step leads, exit by exit: the same as drawing lines, for the keyboard. */
function Leads({ step, drawing, catalog, disabled, onConnect, onCut }: LeadsProps) {
  const exits = exitsOf(catalog, step);
  const lost = drawing.edges.filter((e) => e.from === step.id && !exits.some((x) => x.key === e.exit));
  const all = [...exits, ...lost.map((e) => ({ key: e.exit, label: `${e.exit} (gone)` }))];
  if (all.length === 0) return <Typography variant="body2" color="text.secondary">The run ends here.</Typography>;
  const named = (id: string) => drawing.nodes.filter((n) => n.id === id).map((n) => nameOf(catalog, n)).join();
  return (
    <Stack spacing={1}>
      {all.map((exit) => {
        const edges = drawing.edges.filter((e) => e.from === step.id && e.exit === exit.key);
        const targets = drawing.nodes.filter((n) => !whyNot(drawing, step.id, n.id) && !edges.some((e) => e.to === n.id));
        return (
          <Stack key={exit.key} direction="row" sx={{ alignItems: 'center', gap: 0.5, flexWrap: 'wrap' }}>
            <Typography variant="body2" sx={{ minWidth: 80 }}>{exit.label}</Typography>
            {edges.map((e) => <Chip key={e.to} size="small" label={named(e.to)} disabled={disabled} onDelete={() => onCut(e)} />)}
            {!disabled && targets.length > 0 && (
              <TextField
                select size="small" value="" label={`Lead "${exit.label}" to`} onChange={(e) => onConnect({ from: step.id, exit: exit.key, to: e.target.value })}
                sx={{ minWidth: 160 }}
              >
                {targets.map((n) => <MenuItem key={n.id} value={n.id}>{nameOf(catalog, n)}</MenuItem>)}
              </TextField>
            )}
          </Stack>
        );
      })}
    </Stack>
  );
}

/** What should change in the drawing, in plain words. */
function AskAi({ org, drawing, onDrawn, onClose }: Readonly<{ org: string; drawing: Drawing; onDrawn: (draft: Draft) => void; onClose: () => void }>) {
  const form = useSchemaForm(y.object({ request: y.string().trim().required('Say what should change.') }), {
    defaultValues: { request: '' },
    onSubmit: async (asked) => {
      onDrawn(await request<Draft>(at(org, 'flow-drafts'), { method: 'POST', body: { ...asked, drawing } }));
      onClose();
    },
  });
  return (
    <FormDialog title="Change it with AI" description="Say what should be different. You see the new drawing before you save it." submitLabel="Draw" busyLabel="Drawing…" onClose={onClose} form={form}>
      <FormText name="request" label="What should change" multiline minRows={4} placeholder="Also send the owner an email when the amount is above 50,000." />
    </FormDialog>
  );
}

type Props = Readonly<{ flow: Flow; catalog: Catalog; org: string; onSaved: (flow: Flow) => void; onDirty: (dirty: boolean) => void }>;

/** The drawing with its toolbar, and the settings of what is picked beside it. */
export function Builder({ flow, catalog, org, onSaved, onDirty }: Props) {
  const confirm = useConfirm();
  const { busy, act } = useAct();
  /** As it was last saved. */
  const [base, setBase] = useState(flow.drawing);
  const [history, setHistory] = useState(() => opened(flow.drawing));
  const [selected, setSelected] = useState<string | null>(null);
  const [edge, setEdge] = useState<Edge | null>(null);
  const [issues, setIssues] = useState<Issue[]>(flow.issues);
  const [problem, setProblem] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const [showFigures, setShowFigures] = useState(false);
  const [note, setNote] = useState('');
  const figures = useApi<Figures>(showFigures ? flowAt(org, flow.workflow.id, '/figures?days=30') : null);

  const drawing = history.now;
  const step = drawing.nodes.find((n) => n.id === selected && n.kind !== 'start');
  const may = flow.may.edit;
  const dirty = drawing !== base;

  useEffect(() => {
    onDirty(dirty);
    if (!dirty) return undefined;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty, onDirty]);

  const put = (next: Drawing, tag: string | null = null) => {
    setHistory((h) => recorded(h, next, tag));
    setProblem(null);
  };
  const pick = (id: string | null) => { setSelected(id); setEdge(null); };
  const connect = (e: Edge) => {
    const why = whyNot(drawing, e.from, e.to);
    if (why) setProblem(why);
    else put(connected(drawing, e));
  };
  const disconnect = (e: Edge) => { put(cut(drawing, e)); setEdge(null); };
  const drop = (s: Step) => { put(removed(drawing, s.id)); pick(null); };
  const place = (made: { drawing: Drawing; id: string }) => { put(made.drawing); pick(made.id); };
  const duplicate = (s: Step) => place(copied(drawing, s));
  const save = async () => {
    const answer = await act(() => request<Flow>(flowAt(org, flow.workflow.id, '/drawing'), { method: 'PUT', body: { base: flow.revision, drawing, note } }), 'Saved');
    if (!answer) return;
    setBase(drawing);
    setIssues(answer.issues);
    onSaved(answer);
  };
  const discard = async () => {
    if (await confirm({ title: 'Undo everything since you last saved?', confirmLabel: 'Undo everything', destructive: true })) {
      setHistory(opened(base));
      setIssues(flow.issues);
      pick(null);
    }
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const typing = (e.target as HTMLElement).closest('input, textarea, [role="combobox"], [role="dialog"], [role="menu"], [role="listbox"]');
    const key = e.key.toLowerCase();
    const commands: Record<string, (() => void) | undefined> = e.ctrlKey || e.metaKey
      ? { z: () => setHistory(e.shiftKey ? redone : undone), y: () => setHistory(redone), d: step && (() => duplicate(step)), s: () => void save() }
      : { delete: edge ? () => disconnect(edge) : step && (() => drop(step)) };
    const command = commands[key === 'backspace' ? 'delete' : key];
    if (!may || !command || (typing && key !== 's')) return;
    e.preventDefault();
    command();
  };

  const marks: Record<string, Mark> = {};
  if (showFigures && figures.data) {
    for (const [id, f] of Object.entries(figures.data.steps)) marks[id] = { tone: f.failed ? 'bad' : 'good', note: `${f.count} times, ${f.failed} failed` };
  }
  for (const i of issues) marks[i.node] = { tone: i.level === 'error' ? 'bad' : 'warn', note: i.message };
  const about = issues.filter((i) => i.node === (step?.id ?? ''));
  const others = issues.length - about.length;
  const tool = (label: string, onClick: () => void, off = false) => <Button size="small" color="inherit" variant="outlined" disabled={off} onClick={onClick}>{label}</Button>;

  return (
    <Box onKeyDown={onKeyDown} sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'minmax(0, 1fr) 360px' }, gap: 1.5, alignItems: 'start' }}>
      <Stack spacing={1} sx={{ minWidth: 0 }}>
        <Stack direction="row" role="toolbar" aria-label="Drawing tools" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
          {may && (
            <>
              <AddStep catalog={catalog} onAdd={(kind) => place(added(drawing, catalog, kind, selected, edge))} />
              {tool('Undo', () => setHistory(undone), history.past.length === 0)}
              {tool('Redo', () => setHistory(redone), history.future.length === 0)}
              {tool('Tidy up', () => put(tidied(drawing)))}
              <Button size="small" color="inherit" variant="outlined" startIcon={<AutoAwesome />} onClick={() => setAsking(true)}>Change with AI</Button>
            </>
          )}
          {tool(showFigures ? 'Hide figures' : 'Show figures', () => setShowFigures(!showFigures))}
          {dirty && (
            <>
              <TextField size="small" label="What changed (optional)" value={note} onChange={(e) => setNote(e.target.value)} sx={{ ml: 'auto', minWidth: 160 }} />
              {tool('Discard', () => void discard(), busy)}
              <Button size="small" variant="contained" color="inherit" disabled={busy} onClick={() => void save()}>Save</Button>
            </>
          )}
        </Stack>
        {problem && <Alert severity="warning" onClose={() => setProblem(null)}>{problem}</Alert>}
        <Canvas
          drawing={drawing} catalog={catalog} selected={selected} onSelect={pick} marks={marks}
          edit={may ? {
            edge,
            onEdge: (e) => { setSelected(null); setEdge(e); },
            onMove: (id, x, y) => put(moved(drawing, id, x, y), `move ${id}`),
            onConnect: connect,
            onCut: disconnect,
          } : undefined}
        />
        <Typography variant="caption" color="text.secondary">
          {may
            ? 'Drag from an exit to connect. Pick a line and add a step to put it in between. Ctrl+Z undoes, Delete removes, Ctrl+D copies, arrow keys move.'
            : 'Only its owner, or an owner or admin of the organization, can change it.'}
        </Typography>
      </Stack>
      <Stack spacing={1.5} component="section" aria-label="Settings of the drawing" sx={{ minWidth: 0 }}>
        {about.map((i) => <Alert key={i.message} severity={i.level}>{i.message}</Alert>)}
        {others > 0 && <Typography variant="caption" sx={{ color: tokens.warning }}>{`${others} more to look at elsewhere${dirty ? '. Save to check again' : ''}.`}</Typography>}
        {step ? (
          <>
            <Card
              title={nameOf(catalog, step)}
              action={may && <><Button size="small" color="inherit" onClick={() => duplicate(step)}>Copy step</Button><Button size="small" color="error" onClick={() => drop(step)}>Remove</Button></>}
            >
              <StepForm
                key={step.id} step={step} catalog={catalog} disabled={!may} offers={offersFor(drawing, catalog, step.id)}
                onChange={(patch, field) => put(changed(drawing, step.id, patch), `${step.id} ${field}`)}
              />
            </Card>
            {asksFirst(step, catalog) && (
              <Card title="Before it acts"><TrustSwitch key={`${flow.revision} ${step.id}`} org={org} flow={flow.workflow.id} step={step} dirty={dirty} /></Card>
            )}
            <Card title="Where it leads"><Leads step={step} drawing={drawing} catalog={catalog} disabled={!may} onConnect={connect} onCut={disconnect} /></Card>
          </>
        ) : <Around drawing={drawing} catalog={catalog} disabled={!may} onChange={(patch, field) => put({ ...drawing, ...patch }, field)} />}
      </Stack>
      {asking && (
        <AskAi
          org={org} drawing={drawing} onClose={() => setAsking(false)}
          onDrawn={(d) => { put(d.drawing); setIssues(d.issues); pick(null); }}
        />
      )}
    </Box>
  );
}
