/** Runs of automation flows: start one for real, choose who a flow may write to while it is tried, and follow the latest runs. */
import {
  ApiError, Card, CodeBlock, DetailDrawer, FormDialog, FormSwitch, FormText, KeyValues, type PortalRecord, type RecordPage, StatusChip, useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { cancelRun, getFlow, num, runFlow, runsPath, saveRecord, str, type TestStep } from './api.ts';
import { count, Loaded, Rows, RunChip, useAct, when } from './common.tsx';
import { lines } from './flowKinds.tsx';
import { runChatSchema, runSchema, testModeSchema } from './schemas.ts';

/** The steps a run took, in order, with what each one did. */
export function Steps({ steps, label }: Readonly<{ steps: TestStep[]; label: string }>) {
  return (
    <List dense disablePadding aria-label={label}>
      {steps.map((s, i) => (
        <ListItem key={`${s.node}-${i}`} disableGutters>
          <ListItemText
            primary={s.note || s.kind}
            secondary={`${i + 1}. ${s.node}${s.exit && s.exit !== 'next' ? ` → ${s.exit}` : ''}${s.at ? ` · ${when(s.at)}` : ''}`}
            slotProps={{ primary: { sx: { whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' } } }}
          />
        </ListItem>
      ))}
    </List>
  );
}

/** The steps kept with a run, or null when they were written some other way. */
function stepsOf(transcript: string): TestStep[] | null {
  try {
    const steps: unknown = JSON.parse(transcript);
    return Array.isArray(steps) ? steps as TestStep[] : null;
  } catch {
    return null;
  }
}

/** Start a flow for one contact: its emails and WhatsApp messages are sent and the model is asked. */
export function RunDialog({ flow, onDone, onStuck, onClose }: Readonly<{
  flow: PortalRecord;
  onDone: () => void;
  /** The flow has steps that cannot run for real: the answer lists them. */
  onStuck: (err: ApiError) => void;
  onClose: () => void;
}>) {
  const { org } = usePortal();
  const email = flow.values.channel === 'email';
  const form = useSchemaForm(email ? runSchema : runChatSchema, {
    defaultValues: { contactEmail: '', contactPhone: '', contactName: '', text: '' },
    onSubmit: async (body) => {
      try {
        await runFlow(org.slug, flow.id, body);
        onDone();
      } catch (err) {
        if (!(err instanceof ApiError) || !(err.body as { issues?: unknown } | null)?.issues) throw err;
        onStuck(err);
      }
    },
  });
  return (
    <FormDialog
      title={`Run ${str(flow.values.name)}`}
      description={`This is a real run: its ${email ? 'emails are' : 'messages are'} sent to the contact, and its AI steps ask the model and count against your own allowance.`}
      submitLabel="Run now"
      busyLabel="Starting…"
      onClose={onClose}
      form={form}
    >
      {email
        ? <FormText name="contactEmail" label="Contact email" type="email" required />
        : <FormText name="contactPhone" label="Contact WhatsApp number" hint="With the country code, for example 919800000000." required />}
      <FormText name="contactName" label="Contact name" />
      <FormText name="text" label="Message" hint="What the flow starts from. Steps use it as {{ message }}." multiline minRows={2} />
    </FormDialog>
  );
}

/** While test mode is on, the flow runs for real only for the contacts listed here. */
export function TestModeDialog({ flow, onDone, onClose }: Readonly<{ flow: PortalRecord; onDone: (flow: PortalRecord) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(testModeSchema, {
    defaultValues: { testMode: flow.values.testMode === true, testContacts: lines(flow.values.testContacts).join('\n') },
    // A run counts itself on the flow, so the flow is read again before it is changed.
    onSubmit: async (values) => onDone(await saveRecord(org.slug, 'flows', values, await getFlow(org.slug, flow.id))),
  });
  return (
    <FormDialog
      title="Test mode"
      description="While test mode is on, the flow runs for real only for the contacts you list. Everybody else is left alone."
      submitLabel="Save"
      onClose={onClose}
      form={form}
    >
      <FormSwitch name="testMode" label="Test mode" />
      <FormText name="testContacts" label="Test contacts" hint="Email addresses or phone numbers, one per line." multiline minRows={3} />
    </FormDialog>
  );
}

/** What a run did, step by step, and who it was with. A live run that has not ended can be cancelled. */
function RunDrawer({ run, onChanged, onClose }: Readonly<{ run: PortalRecord; onChanged: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const act = useAct();
  const confirm = useConfirm();
  const v = run.values;
  const steps = stepsOf(str(v.transcript));
  const going = v.mode === 'live' && !str(v.finishedAt);
  const cancel = async () => {
    const yes = await confirm({ title: 'Cancel this run?', message: 'Its next steps do not happen. Emails it has sent already stay sent.', confirmLabel: 'Cancel run', cancelLabel: 'Keep it', destructive: true });
    if (yes && await act(() => cancelRun(org.slug, run.id), 'The run is cancelled.')) onChanged();
  };
  return (
    <DetailDrawer open onClose={onClose} title={str(v.title)} subtitle={when(run.createdAt)}>
      <Stack spacing={2}>
        <Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}>
          <RunChip status={str(v.status)} />
          {v.mode === 'test' && <StatusChip label="Test" />}
          {going && <Button size="small" color="warning" onClick={() => void cancel()}>Cancel run</Button>}
        </Stack>
        {str(v.error) && <Alert severity={v.status === 'cancelled' ? 'info' : 'error'}>{str(v.error)}</Alert>}
        <KeyValues items={[['Contact', str(v.contactName)], ['Email', str(v.contactEmail)], ['Phone', str(v.contactPhone)], ['Steps', count(num(v.steps))], ['Ended', when(str(v.finishedAt) || null)], ['Message', str(v.message)]]} />
        {steps ? <Steps steps={steps} label="Step by step" /> : str(v.transcript) && <CodeBlock label="Step by step" text={str(v.transcript)} />}
      </Stack>
    </DetailDrawer>
  );
}

/** The latest runs of one flow, kept fresh while it is open. */
export function Runs({ flow }: Readonly<{ flow: string }>) {
  const { org } = usePortal();
  const [open, setOpen] = useState<string | null>(null);
  const drawer = (run: PortalRecord | undefined, reload: () => void) =>
    run && <RunDrawer run={run} onClose={() => setOpen(null)} onChanged={() => { setOpen(null); reload(); }} />;
  return (
    <Card title="Latest runs">
      <Loaded<RecordPage> path={runsPath(org.slug, flow)} everySeconds={20}>
        {({ items }, reload) => (
          <>
            <Rows
              label="Latest runs" rows={items} id={(r) => r.id} empty="This flow has not run yet." onOpen={(r) => setOpen(r.id)}
              cols={[
                { head: 'Started', cell: (r) => when(r.createdAt) },
                { head: 'Result', cell: (r) => <RunChip status={str(r.values.status)} /> },
                { head: 'Contact', cell: (r) => str(r.values.contactName) || str(r.values.contactEmail) || str(r.values.contactPhone) || '—' },
                { head: 'Kind', cell: (r) => (r.values.mode === 'test' ? 'Test' : 'Live') },
                { head: 'Steps', num: true, cell: (r) => count(num(r.values.steps)) },
              ]}
            />
            {drawer(items.find((r) => r.id === open), reload)}
          </>
        )}
      </Loaded>
    </Card>
  );
}
