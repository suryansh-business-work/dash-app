/** Commission: owners work a period's sheets out (drafts) and approve them; approved sheets go to Finance to be paid. */
import {
  act, Card, Form, FormDate, formatMoney, FormSubmit, notifySuccess, notifyWarning, Page, Rows, rules, send, Side, useDesk, useSchemaForm, y, type PortalRecord,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import type { CommissionRun } from './api.ts';
import { Choice, dayOf, useRecords } from './common.tsx';

export const periodSchema = y.object({
  from: rules.day().required('Choose the first day.'),
  until: rules.day().required('Choose the last day.').test('after', 'The last day cannot be before the first.', (until, { parent }) => !parent.from || until >= parent.from),
});

function Run({ onDone }: Readonly<{ onDone: () => void }>) {
  const { api } = useDesk('commissions');
  const day = dayOf(new Date());
  const form = useSchemaForm(periodSchema, {
    defaultValues: { from: `${day.slice(0, 8)}01`, until: day },
    onSubmit: async (v) => {
      const run = await send<CommissionRun>('POST', api('commissions/run'), v);
      if (run.skipped.length > 0) notifyWarning(`Left out, some of these days are approved already: ${run.skipped.join(', ')}.`);
      else notifySuccess(`Sheets worked out: ${run.total}.`);
      onDone();
    },
  });
  return (
    <Card title="Work commission out">
      <Form form={form} label="Work commission out">
        <Side><FormDate name="from" label="First day" required /><FormDate name="until" label="Last day" required /></Side>
        <FormSubmit busyLabel="Working out…">Work out</FormSubmit>
      </Form>
    </Card>
  );
}

export function Commissions({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk('commissions');
  const { items, reload } = useRecords('commissions');
  const approve = async (s: PortalRecord) => { if (await act(() => send('POST', api(`commissions/${s.id}/approve`)), 'Approved. Finance pays it.')) reload(); };
  const amount = (key: string) => (s: PortalRecord) => formatMoney(Number(s.values[key]));
  return (
    <Page title={title} description={boss ? 'Services done times the commission rules, plus tips.' : 'Only owners and admins work out and approve commission.'}>
      {boss && <Run onDone={reload} />}
      <Card title="Sheets">
        <Rows
          label="Commission sheets" empty="No sheets yet." rows={items} id={(s) => s.id}
          columns={[
            { label: 'Who', cell: (s) => <span title={String(s.values.breakdown)}>{String(s.values.name)}</span> }, { label: 'Days', cell: (s) => `${String(s.values.from)} to ${String(s.values.until)}` },
            { label: 'Services', cell: (s) => String(s.values.services), end: true }, { label: 'Sales', cell: amount('sales'), end: true }, { label: 'Commission', cell: amount('amount'), end: true },
            { label: 'Tips', cell: amount('tips'), end: true }, { label: 'To pay', cell: amount('net'), end: true }, { label: 'Status', cell: (s) => <Choice module="commissions" value={s.values.status} /> },
            { label: '', end: true, cell: (s) => (boss && s.values.status === 'draft' ? <Button size="small" variant="outlined" color="inherit" onClick={() => void approve(s)}>Approve</Button> : null) },
          ]}
        />
      </Card>
    </Page>
  );
}
