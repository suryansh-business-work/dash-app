import {
  ApiError, Card, check, type DataColumn, DataTable, errorMessage, FlowEditor, type FlowGraph, type FlowIssue, FormDialog, FormSelect, FormText, type PortalRecord, type RecordPage,
  SectionHeader, StatusChip, type Tone, useApi, useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { deleteRecord, type FlowOptions, flowOptionsPath, listPath, num, saveGraph, saveRecord, setFlowStatus, str, testFlow, type TestInput, type TestRun } from './api.ts';
import { AdminsOnly, Loading, OpenName, Problem, RunChip, useAct, useIsAdmin } from './common.tsx';
import { exitsOf, Inspector, kindsFor, parseGraph, starter, summaryOf, TRIGGERS, type Channel } from './flowKinds.tsx';
import { RunDialog, Runs, Steps, TestModeDialog, TestTalk } from './flowRuns.tsx';
import { flowSchema, testSchema } from './schemas.ts';

const STATUS: Record<string, { label: string; tone: Tone }> = {
  draft: { label: 'Draft', tone: 'neutral' },
  active: { label: 'On', tone: 'good' },
  paused: { label: 'Paused', tone: 'warn' },
};
const CHANNEL: Record<Channel, string> = { whatsapp: 'WhatsApp', email: 'Email' };

function FlowStatus({ value }: Readonly<{ value: unknown }>) {
  const s = STATUS[str(value)] ?? STATUS.draft!;
  return <StatusChip label={s.label} tone={s.tone} />;
}

const channelOf = (flow: PortalRecord): Channel => (flow.values.channel === 'email' ? 'email' : 'whatsapp');

/** A new flow, or a new name and description for one. */
function FlowDialog({ flow, onDone, onClose }: Readonly<{ flow?: PortalRecord; onDone: (flow: PortalRecord) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(flowSchema, {
    defaultValues: { name: str(flow?.values.name), channel: flow ? channelOf(flow) : 'whatsapp', description: str(flow?.values.description) },
    onSubmit: async ({ channel, ...named }) => onDone(await saveRecord(org.slug, 'flows', flow ? named : {
      ...named,
      channel,
      status: 'draft',
      trigger: channel === 'email' ? 'inbound-email' : 'inbound-message',
      graph: JSON.stringify(starter()),
      testMode: true,
    }, flow)),
  });
  return (
    <FormDialog title={flow ? `Rename ${str(flow.values.name)}` : 'New flow'} submitLabel={flow ? 'Save' : 'Create'} onClose={onClose} form={form}>
      <FormText name="name" label="Name" required />
      {!flow && <FormSelect name="channel" label="Channel" options={Object.entries(CHANNEL).map(([value, label]) => ({ value, label }))} />}
      <FormText name="description" label="What it is for" multiline minRows={2} />
    </FormDialog>
  );
}

/** Try the flow on a sample message: nothing is sent and no model is called. */
function TestDialog({ flow, onDone, onClose }: Readonly<{ flow: PortalRecord; onDone: (run: TestRun, asked: TestInput) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const email = channelOf(flow) === 'email';
  const form = useSchemaForm(testSchema, {
    defaultValues: { contactName: '', contactEmail: '', contactPhone: '', subject: '', text: '', replies: '' },
    onSubmit: async (body) => onDone((await testFlow(org.slug, flow.id, body)).run, body),
  });
  return (
    <FormDialog
      title={`Test ${str(flow.values.name)}`}
      description="A test run walks the flow on this message. Nothing is sent and no model is called: AI steps write a marked placeholder."
      submitLabel="Run test"
      busyLabel="Running…"
      onClose={onClose}
      form={form}
    >
      <FormText name="contactName" label="Contact name" />
      {email ? <FormText name="contactEmail" label="Contact email" /> : <FormText name="contactPhone" label="Contact phone" />}
      {email && <FormText name="subject" label="Subject" />}
      <FormText name="text" label="Message" multiline minRows={2} required />
      {!email && <FormText name="replies" label="Replies" hint="Optional: what the contact answers when the flow waits, one per line." multiline minRows={2} />}
    </FormDialog>
  );
}

/** The browser asks before the page closes or reloads while `unsaved` is true. */
function useLeaveGuard(unsaved: boolean) {
  useEffect(() => {
    if (!unsaved) return undefined;
    const ask = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', ask);
    return () => window.removeEventListener('beforeunload', ask);
  }, [unsaved]);
}

/** Draw a flow, check it, switch it on, and test it. */
export function FlowBuilder({ flow: initial, onBack }: Readonly<{ flow: PortalRecord; onBack: () => void }>) {
  const { org } = usePortal();
  const [flow, setFlow] = useState(initial);
  const channel = channelOf(flow);
  const [graph, setGraph] = useState<FlowGraph>(() => parseGraph(flow.values.graph));
  const [trigger, setTrigger] = useState(str(flow.values.trigger) || TRIGGERS[channel][0]![0]);
  const [selected, setSelected] = useState<string | null>(null);
  const [issues, setIssues] = useState<FlowIssue[]>([]);
  const [dirty, setDirty] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState<'test' | 'run' | 'mode' | null>(null);
  const [run, setRun] = useState<{ said: TestRun; asked: TestInput } | null>(null);
  const [started, setStarted] = useState(0);
  const confirm = useConfirm();
  const { data: options } = useApi<FlowOptions>(flowOptionsPath(org.slug));
  useLeaveGuard(dirty);

  const change = (g: FlowGraph) => { setGraph(g); setDirty(true); };
  const save = async () => {
    const res = await saveGraph(org.slug, flow.id, graph, trigger);
    setFlow(res.flow);
    setIssues(res.issues);
    setDirty(false);
    return res;
  };
  /** Says what went wrong, and marks the steps the server names. */
  const fail = (err: unknown) => {
    if (err instanceof ApiError && typeof err.body === 'object' && err.body && Array.isArray((err.body as { issues?: unknown }).issues)) {
      setIssues((err.body as { issues: FlowIssue[] }).issues);
    }
    setMessage({ ok: false, text: errorMessage(err) });
  };
  const act = async (what: () => Promise<void>) => {
    setBusy(true);
    setMessage(null);
    try {
      await what();
    } catch (err) {
      fail(err);
    } finally {
      setBusy(false);
    }
  };
  const onSave = () => act(async () => {
    const res = await save();
    const n = res.issues.length;
    setMessage({ ok: n === 0, text: n === 0 ? 'Saved. The flow is ready to switch on.' : `Saved. Fix ${n} problem${n > 1 ? 's' : ''} before it can go on.` });
  });
  const onStatus = (status: 'active' | 'paused') => act(async () => {
    if (dirty) await save();
    setFlow(await setFlowStatus(org.slug, flow.id, status));
    setMessage({ ok: true, text: status === 'active' ? 'The flow is on.' : 'The flow is paused.' });
  });
  /** The test goes on with one more answer: the flow is walked again with everything said so far. */
  const reply = (text: string) => act(async () => {
    const asked = { ...run!.asked, replies: [...run!.asked.replies, text] };
    setRun({ said: (await testFlow(org.slug, flow.id, asked)).run, asked });
    setStarted(started + 1);
  });
  const on = flow.values.status === 'active';
  const testMode = flow.values.testMode === true;
  const leave = async () => {
    if (!dirty || await confirm({ title: 'Leave without saving?', message: 'The changes you made to this flow are lost.', confirmLabel: 'Leave', destructive: true })) onBack();
  };

  return (
    <Stack spacing={1.5}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Button size="small" color="inherit" onClick={() => void leave()}>All flows</Button>
        <Typography variant="h2" component="h2" sx={{ flexGrow: 1 }}>{`${str(flow.values.name)} · ${CHANNEL[channel]}`}</Typography>
        <FlowStatus value={flow.values.status} />
        <TextField select size="small" label="Starts when" value={trigger} onChange={(e) => { setTrigger(e.target.value); setDirty(true); }} sx={{ minWidth: 200 }}>
          {TRIGGERS[channel].map(([v, l]) => <MenuItem key={v} value={v}>{l}</MenuItem>)}
        </TextField>
        <Button size="small" variant="contained" disabled={busy || !dirty} onClick={() => void onSave()}>{dirty ? 'Save' : 'Saved'}</Button>
        <Button size="small" variant="outlined" color="inherit" disabled={busy} onClick={() => setDialog('test')}>Test</Button>
        <Button size="small" variant="outlined" color="inherit" disabled={busy} onClick={() => setDialog('mode')}>{`Test mode: ${testMode ? 'on' : 'off'}`}</Button>
        {on && <Button size="small" variant="outlined" color="inherit" disabled={busy || dirty} onClick={() => setDialog('run')}>Run now</Button>}
        <Button size="small" variant="outlined" color={on ? 'warning' : 'inherit'} disabled={busy} onClick={() => void onStatus(on ? 'paused' : 'active')}>{on ? 'Pause' : 'Switch on'}</Button>
      </Stack>
      {message && <Alert severity={message.ok ? 'success' : 'error'} onClose={() => setMessage(null)}>{message.text}</Alert>}
      {trigger !== 'manual' && (
        <Alert severity="info">
          {channel === 'email'
            ? 'While the flow is on, every email a person writes to the mailbox of its trigger starts it for the sender, at most 5 times a day. The mailbox has to be connected in the Integrations portal. Its AI steps count against the allowance of whoever switched it on.'
            : 'While the flow is on, every WhatsApp message a person sends to the number of its trigger starts it for the sender, at most 5 times a day. A flow that waits for a reply goes on when the person answers. STOP ends the run, and a handover pauses the flow for that person for a day. The number has to be connected in the Integrations portal.'}
        </Alert>
      )}
      <FlowEditor
        graph={graph}
        kinds={kindsFor(channel)}
        exitsOf={exitsOf}
        summaryOf={summaryOf}
        selected={selected}
        onSelect={setSelected}
        onChange={change}
        issues={issues}
        inspector={(node, update) => <Inspector node={node} trigger={trigger} options={options ?? null} update={update} />}
      />
      {run && (
        <Card title="Test run" action={<RunChip status={run.said.status} />}>
          {run.said.error && <Alert severity="error" sx={{ mb: 1 }}>{run.said.error}</Alert>}
          <TestTalk run={run.said} first={run.asked.text} onReply={reply} />
          <Steps steps={run.said.steps} label="Test run steps" />
        </Card>
      )}
      <Runs key={started} flow={flow.id} />
      {dialog === 'test' && (
        <TestDialog flow={flow} onClose={() => setDialog(null)} onDone={(said, asked) => { setDialog(null); setRun({ said, asked }); setStarted(started + 1); }} />
      )}
      {dialog === 'run' && (
        <RunDialog
          flow={flow}
          onClose={() => setDialog(null)}
          onStuck={(err) => { setDialog(null); fail(err); }}
          onDone={() => { setDialog(null); setStarted(started + 1); setMessage({ ok: true, text: 'The flow is running. Follow it under Latest runs.' }); }}
        />
      )}
      {dialog === 'mode' && <TestModeDialog flow={flow} onClose={() => setDialog(null)} onDone={(saved) => { setDialog(null); setFlow(saved); }} />}
    </Stack>
  );
}

const NO_FLOWS = 'No flows yet. Create one to have emails and WhatsApp messages written and sent step by step.';

/** Open, copy, rename or delete a flow. */
function FlowActions({ flow, onChanged, onRename }: Readonly<{ flow: PortalRecord; onChanged: () => void; onRename: () => void }>) {
  const { org } = usePortal();
  const act = useAct();
  const confirm = useConfirm();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const name = str(flow.values.name);
  const copy = async () => {
    const { description, channel, trigger, graph, issues, tags } = flow.values;
    const values = { name: `${name.slice(0, 110)} (copy)`, description, channel, trigger, graph, issues, tags, status: 'draft', testMode: true };
    if (await act(() => saveRecord(org.slug, 'flows', values), 'The flow is copied as a draft.')) onChanged();
  };
  const remove = async () => {
    const yes = await confirm({ title: `Delete ${name}?`, message: 'It stops answering messages. Its past runs stay in the run history.', confirmLabel: 'Delete', destructive: true });
    if (yes && await act(() => deleteRecord(org.slug, 'flows', flow.id), 'Flow deleted.')) onChanged();
  };
  const pick = (what: () => void) => () => { setAnchor(null); what(); };
  return (
    <>
      <Button color="inherit" aria-haspopup="menu" aria-expanded={!!anchor} aria-label={`Change ${name}`} onClick={(e) => setAnchor(e.currentTarget)}>Change</Button>
      <Menu anchorEl={anchor} open={!!anchor} onClose={() => setAnchor(null)}>
        <MenuItem onClick={pick(onRename)}>Rename</MenuItem>
        <MenuItem onClick={pick(() => void copy())}>Duplicate</MenuItem>
        <MenuItem onClick={pick(() => void remove())}>Delete</MenuItem>
      </Menu>
    </>
  );
}

/** Email and WhatsApp automation flows: the list, a new flow, and the builder. */
export function Flows({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const { data, error, reload } = useApi<RecordPage>(admin ? listPath(org.slug, 'flows') : null);
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [naming, setNaming] = useState<{ flow?: PortalRecord } | null>(null);
  const columns: DataColumn<PortalRecord>[] = [
    { field: 'values.name', header: 'Flow', hideable: false, render: (f) => <OpenName name={str(f.values.name)} hint={str(f.values.description)} onOpen={() => setOpen(f)} /> },
    { field: 'values.channel', header: 'Channel', type: 'enum', options: Object.entries(CHANNEL).map(([value, label]) => ({ value, label })), value: channelOf },
    { field: 'values.status', header: 'Status', type: 'enum', options: Object.entries(STATUS).map(([value, { label }]) => ({ value, label })), render: (f) => <FlowStatus value={f.values.status} /> },
    { field: 'values.issues', header: 'Problems', type: 'number', value: (f) => num(f.values.issues) ?? 0 },
    { field: 'values.runCount', header: 'Runs', type: 'number', value: (f) => num(f.values.runCount) ?? 0 },
    { field: 'values.lastRunAt', header: 'Last run', type: 'datetime' },
    { field: 'actions', header: '', type: 'actions', render: (f) => <FlowActions flow={f} onChanged={reload} onRename={() => setNaming({ flow: f })} /> },
  ];

  if (open) return <FlowBuilder key={open.id} flow={open} onBack={() => { setOpen(null); reload(); }} />;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Draw what happens step by step, test it on a sample message, then switch the flow on. Flows run for real, by hand or when an email or a WhatsApp message comes in."
        actions={admin && <Button variant="contained" onClick={() => setNaming({})}>New flow</Button>}
      />
      {!admin ? <AdminsOnly what="automation flows" /> : error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : (
        <DataTable<PortalRecord> tableId="ai.flows" ariaLabel="Flows" columns={columns} rows={data.items} getRowId={(f) => f.id} emptyText={NO_FLOWS} />
      )}
      {naming && (
        <FlowDialog
          flow={naming.flow}
          onClose={() => setNaming(null)}
          onDone={(flow) => {
            setNaming(null);
            if (naming.flow) reload();
            else setOpen(flow);
          }}
        />
      )}
    </Stack>
  );
}
