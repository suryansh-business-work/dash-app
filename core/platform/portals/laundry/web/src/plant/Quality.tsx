/** Quality and claims: report a problem with a piece, and (owners) settle what was reported. */
import {
  Card, Form, FormDialog, FormMoney, FormSelect, FormSubmit, FormText, notifySuccess, rules, useSchemaForm, y, type InferType, type PortalRecord,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import type { Reported } from '../api.ts';
import { Choice, cleanTag, money, Page, Rows, send, Side, useDesk, useLabels, useRecords } from '../common.tsx';

const OPEN = ['open', 'rework', 'claim'];
const SEVERITY = [{ value: 'minor', label: 'Minor' }, { value: 'major', label: 'Major' }, { value: 'total', label: 'Ruined or lost' }];
const OUTCOMES = [{ value: 'settled', label: 'Settled with the customer' }, { value: 'found', label: 'The piece was found' }, { value: 'closed', label: 'Nothing owed' }];

export const reportSchema = y.object({
  tag: y.string().trim().required('Scan or type the tag.'),
  kind: y.string().required('Choose what is wrong.'),
  severity: y.string().required().oneOf(['minor', 'major', 'total']),
  notes: rules.text(2000),
});

function Report({ onDone }: Readonly<{ onDone: () => void }>) {
  const { api } = useDesk('quality');
  const kinds = useLabels('issues', 'kind').options;
  const named = useLabels('items', 'stage').label;
  const form = useSchemaForm(reportSchema, {
    defaultValues: { tag: '', kind: '', severity: 'minor', notes: '' },
    onSubmit: async (v: InferType<typeof reportSchema>) => {
      const done = await send<Reported>('POST', api('issues'), { ...v, tag: cleanTag(v.tag) });
      notifySuccess(`Reported. ${done.item.values.tag} is now ${named(done.item.values.stage)}.`);
      form.reset();
      onDone();
    },
  });
  return (
    <Form form={form} label="Report a problem">
      <FormText name="tag" label="Tag" required />
      <Side>
        <FormSelect name="kind" label="What is wrong" required options={kinds} />
        <FormSelect name="severity" label="How bad" required options={SEVERITY} />
      </Side>
      <FormText name="notes" label="Notes" multiline minRows={2} />
      <FormSubmit busyLabel="Reporting…">Report</FormSubmit>
    </Form>
  );
}

export const settleSchema = y.object({
  status: y.string().required('Choose the outcome.').oneOf(OUTCOMES.map((o) => o.value), 'Choose the outcome.'),
  compensation: rules.money().max(1_000_000),
  deduction: rules.money().max(1_000_000),
  notes: rules.text(2000),
});

function Settle({ issue, onClose, onDone }: Readonly<{ issue: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { api } = useDesk('quality');
  const missing = issue.values.kind === 'missing';
  const form = useSchemaForm(settleSchema, {
    defaultValues: { status: 'settled', compensation: '', deduction: '', notes: '' },
    onSubmit: async (v: InferType<typeof settleSchema>) => {
      await send('POST', api(`issues/${issue.id}/settle`), { ...v, compensation: v.compensation ?? 0, deduction: v.deduction ?? 0 });
      notifySuccess('Settled.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Settle ${String(issue.values.title)}`} submitLabel="Settle" onClose={onClose}>
      <FormSelect name="status" label="Outcome" required options={OUTCOMES.filter((o) => missing || o.value !== 'found')} />
      <Side>
        <FormMoney name="compensation" label="Paid to the customer" />
        <FormMoney name="deduction" label="Taken from the worker's wages" hint={issue.values.worker ? String(issue.values.worker) : 'Nobody is responsible.'} />
      </Side>
      <FormText name="notes" label="Notes" multiline minRows={2} />
    </FormDialog>
  );
}

export function Quality({ title }: Readonly<{ title: string }>) {
  const { boss } = useDesk('quality');
  const kind = useLabels('issues', 'kind').label;
  const issues = useRecords('issues');
  const [settling, setSettling] = useState<PortalRecord | null>(null);
  return (
    <Page title={title} description="Damage, stains left, missing pieces and other problems. Owners settle claims.">
      <Side>
        <Card title="Report a problem"><Report onDone={issues.reload} /></Card>
        <Card title="Problems">
          <Rows
            label="Problems" empty="No problem reported." rows={issues.items} id={(i) => i.id}
            columns={[
              { label: 'Piece', cell: (i) => String(i.values.title) },
              { label: 'What', cell: (i) => kind(String(i.values.kind)) },
              { label: 'Status', cell: (i) => <Choice module="issues" field="status" value={i.values.status} /> },
              { label: 'Paid', cell: (i) => money(i.values.compensation), end: true },
              {
                label: '', end: true,
                cell: (i) => (boss && OPEN.includes(String(i.values.status)) ? <Button size="small" variant="outlined" color="inherit" onClick={() => setSettling(i)}>Settle</Button> : null),
              },
            ]}
          />
        </Card>
      </Side>
      {settling && <Settle issue={settling} onClose={() => setSettling(null)} onDone={() => { setSettling(null); issues.reload(); }} />}
    </Page>
  );
}
