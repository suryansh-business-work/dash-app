/** Piece wages: owners work out a period's sheets (drafts) and approve them; approved sheets go to Finance to be paid. */
import { Card, Form, FormDate, FormSubmit, notifySuccess, rules, useSchemaForm, y, type InferType, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Tooltip from '@mui/material/Tooltip';
import type { WageRun } from '../api.ts';
import { attempt, Choice, money, Page, Rows, send, Side, today, useDesk, useRecords } from '../common.tsx';

export const runSchema = y.object({
  from: rules.day().required('Choose the first day.'),
  until: rules.day().required('Choose the last day.').test('after', 'The last day cannot be before the first.', (until, { parent }) => !parent.from || until >= parent.from),
});

function Run({ onDone }: Readonly<{ onDone: () => void }>) {
  const { api } = useDesk('wages');
  const day = today();
  const form = useSchemaForm(runSchema, {
    defaultValues: { from: `${day.slice(0, 8)}01`, until: day },
    onSubmit: async (v: InferType<typeof runSchema>) => {
      const run = await send<WageRun>('POST', api('wages/run'), v);
      notifySuccess(run.total === 1 ? '1 sheet worked out.' : `${run.total} sheets worked out.`);
      onDone();
    },
  });
  return (
    <Form form={form} label="Work out wages">
      <Side>
        <FormDate name="from" label="First day" required />
        <FormDate name="until" label="Last day" required />
      </Side>
      <FormSubmit busyLabel="Working out…">Work out</FormSubmit>
    </Form>
  );
}

export function Wages({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk('wages');
  const sheets = useRecords('wages');
  const approve = (w: PortalRecord) => void attempt(() => send('POST', api(`wages/${w.id}/approve`)), `${String(w.values.name)}'s wages are approved.`).then((ok) => ok && sheets.reload());
  return (
    <Page title={title} description={boss ? 'Pieces done per stage times the rates in Rules and wages, plus rider stops, minus re-work and claims.' : 'Only owners and admins work out and approve wages.'}>
      <Side>
        {boss && <Card title="Work out wages"><Run onDone={sheets.reload} /></Card>}
        <Card title="Sheets">
          <Rows
            label="Wage sheets" empty="No wage sheets yet." rows={sheets.items} id={(w) => w.id}
            columns={[
              { label: 'Who', cell: (w) => <Tooltip title={String(w.values.breakdown)}><span>{String(w.values.name)}</span></Tooltip> },
              { label: 'Days', cell: (w) => `${String(w.values.from)} to ${String(w.values.until)}` },
              { label: 'Pieces', cell: (w) => String(w.values.pieces), end: true },
              { label: 'Net', cell: (w) => money(w.values.net), end: true },
              { label: 'Status', cell: (w) => <Choice module="wages" field="status" value={w.values.status} /> },
              { label: '', cell: (w) => (boss && w.values.status === 'draft' ? <Button size="small" variant="outlined" color="inherit" onClick={() => approve(w)}>Approve</Button> : null), end: true },
            ]}
          />
        </Card>
      </Side>
    </Page>
  );
}
