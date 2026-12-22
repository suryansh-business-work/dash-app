/** Machines: each one's state, and saying it is ready, broken down (a repair job is added) or in service. */
import { FormDialog, FormRadio, FormText, notifySuccess, rules, useSchemaForm, y, type InferType, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Choice, Page, refTitle, Rows, send, useDesk, useLabels, useRecords, WithList } from '../common.tsx';

const STATES = [{ value: 'ready', label: 'Ready' }, { value: 'down', label: 'Broken down' }, { value: 'service', label: 'In service' }];

export const statusSchema = y.object({
  status: y.string().required('Choose the state.').oneOf(STATES.map((s) => s.value), 'Choose the state.'),
  note: rules.text(500).when('status', { is: 'down', then: (s) => s.required('Say what is wrong.') }),
});

function Status({ machine, onClose, onDone }: Readonly<{ machine: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { api } = useDesk('machines');
  const now = String(machine.values.status);
  const form = useSchemaForm(statusSchema, {
    defaultValues: { status: now === 'running' ? 'ready' : now, note: '' },
    onSubmit: async (v: InferType<typeof statusSchema>) => {
      await send('POST', api(`machines/${machine.id}/status`), v);
      notifySuccess(`${String(machine.values.name)} is saved.`);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={String(machine.values.name)} description="A machine reported down gets a repair job." onClose={onClose}>
      <FormRadio name="status" label="State" options={STATES} row />
      <FormText name="note" label="Note" multiline minRows={2} />
    </FormDialog>
  );
}

export function Machines({ title }: Readonly<{ title: string }>) {
  const kind = useLabels('machines', 'kind').label;
  const machines = useRecords('machines');
  const [open, setOpen] = useState<PortalRecord | null>(null);
  return (
    <Page title={title} description="Washers, dryers, presses and the rest, and whether they can take a load.">
      <WithList module="machines" work="State" list="All machines">
        <Rows
          label="Machines" empty="No machines yet. Add them under All machines." rows={machines.items} id={(m) => m.id}
          columns={[
            { label: 'Name', cell: (m) => String(m.values.name) },
            { label: 'Kind', cell: (m) => kind(String(m.values.kind)) },
            { label: 'Branch', cell: (m) => refTitle(m, 'branch') },
            { label: 'State', cell: (m) => <Choice module="machines" field="status" value={m.values.status} /> },
            { label: 'Cycles', cell: (m) => Number(m.values.cycles ?? 0), end: true },
            { label: 'Next service', cell: (m) => String(m.values.nextService ?? '') },
            { label: '', cell: (m) => <Button size="small" variant="outlined" color="inherit" onClick={() => setOpen(m)}>Change state</Button>, end: true },
          ]}
        />
      </WithList>
      {open && <Status machine={open} onClose={() => setOpen(null)} onDone={() => { setOpen(null); machines.reload(); }} />}
    </Page>
  );
}
