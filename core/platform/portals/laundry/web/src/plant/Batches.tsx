/** Batches: start a load on a machine or a pack, and end it, which moves its pieces on and takes consumables from stock. */
import { Card, Form, FormRadio, FormSelect, FormSubmit, FormText, notifySuccess, rules, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import { useState } from 'react';
import type { Finished } from '../api.ts';
import { attempt, Choice, MACHINES, moment, Page, refTitle, Rows, send, Side, TagsField, useDesk, useLabels, useRecords } from '../common.tsx';

const KINDS = [{ value: 'load', label: 'A machine load' }, { value: 'pack', label: 'Packing' }];

export const batchSchema = y.object({
  kind: y.string().required().oneOf(['load', 'pack']),
  stage: y.string().required('Choose the stage.'),
  machine: y.string().default('').when('kind', { is: 'load', then: (s) => s.required('Choose the machine.') }),
  tags: y.array(y.string().required()).min(1, 'Scan at least one piece.').max(400, 'Scan at most 400 pieces.').required(),
  program: rules.text(200),
});

type Values = { kind: string; stage: string; machine: string; tags: string[]; program: string };
const START: Values = { kind: 'load', stage: 'washing', machine: '', tags: [], program: '' };

function StartBatch({ onStarted }: Readonly<{ onStarted: () => void }>) {
  const { api } = useDesk('batches');
  const named = useLabels('items', 'stage').label;
  const machines = useRecords('machines', { status: 'ready' }).items;
  const form = useSchemaForm(batchSchema, {
    defaultValues: START,
    onSubmit: async (v: InferType<typeof batchSchema>) => {
      const body = { ...v, machine: v.kind === 'load' ? v.machine : '' };
      const batch = await send<{ values: { number: string } }>('POST', api('batches'), body);
      notifySuccess(`Batch ${batch.values.number} started.`);
      form.reset(START);
      onStarted();
    },
  });
  const kind = form.watch('kind');
  const stage = form.watch('stage');
  const stages = kind === 'load' ? Object.keys(MACHINES) : ['packing'];
  const fit = machines.filter((m) => (MACHINES[stage] ?? []).includes(String(m.values.kind))).map((m) => ({ value: m.id, label: String(m.values.name) }));
  const pick = (next: string) => {
    form.setValue('stage', next === 'load' ? 'washing' : 'packing');
    form.setValue('machine', '');
  };
  return (
    <Form form={form} label="Start a batch">
      <FormRadio name="kind" label="What" options={KINDS} row onChange={pick} />
      <Side>
        <FormSelect name="stage" label="Stage" required options={stages.map((s) => ({ value: s, label: named(s) }))} onChange={() => form.setValue('machine', '')} />
        {kind === 'load' && <FormSelect name="machine" label="Machine" required options={fit} hint={fit.length ? undefined : 'No ready machine does this stage.'} />}
      </Side>
      <FormText name="program" label="Programme" hint="Such as Cotton 40 °C." />
      <TagsField label="Scan a piece" />
      <FormSubmit busyLabel="Starting…">Start</FormSubmit>
    </Form>
  );
}

export function Batches({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk('batches');
  const named = useLabels('items', 'stage').label;
  const running = useRecords('batches', { status: 'running' });
  const [result, setResult] = useState<Finished | null>(null);
  const finish = (id: string) => void attempt(async () => {
    setResult(await send<Finished>('POST', api(`batches/${id}/finish`)));
    running.reload();
  }, 'The batch is done.');
  return (
    <Page title={title} description="Put pieces of one stage into a machine or a pack, then end it when it is done.">
      {result && (
        <Alert severity="success" onClose={() => setResult(null)}>
          {result.moved} pieces moved on. {result.used.map((u) => `${u.name}: ${u.qty} ${u.unit} used, ${u.left} left.`).join(' ')}
        </Alert>
      )}
      <Side>
        <Card title="Start a batch"><StartBatch onStarted={running.reload} /></Card>
        <Card title="Running">
          <Rows
            label="Running batches" empty="Nothing is running." rows={running.items} id={(b) => b.id}
            columns={[
              { label: 'Batch', cell: (b) => String(b.values.number) },
              { label: 'Stage', cell: (b) => named(String(b.values.stage)) },
              { label: 'Machine', cell: (b) => refTitle(b, 'machine') },
              { label: 'Pieces', cell: (b) => `${b.values.pieces} (${b.values.weightKg} kg)` },
              { label: 'Started', cell: (b) => moment(b.values.startedAt) },
              { label: 'Status', cell: (b) => <Choice module="batches" field="status" value={b.values.status} /> },
              { label: '', cell: (b) => <Button size="small" variant="outlined" color="inherit" onClick={() => finish(b.id)}>Finish</Button>, end: true },
            ]}
          />
        </Card>
      </Side>
    </Page>
  );
}
