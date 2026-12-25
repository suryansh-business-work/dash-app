/** Packages and memberships: sell one, see who has what, and (owners) cancel one. */
import { act, Card, Form, FormRadio, FormRecordInput, FormSelect, FormSubmit, Page, refTitle, Rows, send, Side, useConfirm, useDesk, useOptions, useRecords, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { CLIENT } from './BookForm.tsx';
import { Choice, METHODS } from './common.tsx';

const KINDS = [{ value: 'packages', label: 'Package of sessions' }, { value: 'memberships', label: 'Membership' }];
const LIVE = ['active', 'used-up'];

export const sellSchema = y.object({ kind: y.string().required(), client: y.string().required('Find the client.'), plan: y.string().required('Choose what they buy.'), method: y.string().required() });

function Sell({ onDone }: Readonly<{ onDone: () => void }>) {
  const { api } = useDesk('plans');
  const form = useSchemaForm(sellSchema, {
    defaultValues: { kind: 'packages', client: '', plan: '', method: 'cash' },
    onSubmit: async ({ kind, ...v }) => {
      if (!await act(() => send('POST', api(kind), v), 'Sold.')) return;
      form.reset();
      onDone();
    },
  });
  const plans = useOptions(String(form.watch('kind')), 'name', { active: 'true' });
  return (
    <Form form={form} label="Sell">
      <FormRadio name="kind" label="What" options={KINDS} row onChange={() => form.setValue('plan', '')} />
      <FormRecordInput field={CLIENT} />
      <FormSelect name="plan" label="Which one" required options={plans} />
      <FormSelect name="method" label="Paid by" required options={METHODS} />
      <FormSubmit busyLabel="Selling…">Sell</FormSubmit>
    </Form>
  );
}

function Sold({ title, kind, left }: Readonly<{ title: string; kind: 'packages' | 'memberships'; left: (p: PortalRecord) => string }>) {
  const { api, boss } = useDesk('plans');
  const confirm = useConfirm();
  const module = `client-${kind}`;
  const { items, reload } = useRecords(module);
  const cancel = async (p: PortalRecord) => {
    const sure = await confirm({ title: 'Cancel this?', message: `${String(p.values.label)}. Money is not given back by itself.`, confirmLabel: 'Yes', destructive: true });
    if (sure && await act(() => send('POST', api(`${kind}/${p.id}/cancel`)), 'Cancelled.')) reload();
  };
  return (
    <Card title={title}>
      <Rows
        label={title} empty="None yet." rows={items} id={(p) => p.id}
        columns={[
          { label: 'Client', cell: (p) => refTitle(p, 'client') }, { label: 'What', cell: (p) => refTitle(p, kind.slice(0, -1)) }, { label: 'Gives', cell: left }, { label: 'Until', cell: (p) => String(p.values.until) },
          { label: 'Status', cell: (p) => <Choice module={module} value={p.values.status} /> },
          { label: '', end: true, cell: (p) => (boss && LIVE.includes(String(p.values.status)) ? <Button size="small" color="error" onClick={() => void cancel(p)}>Cancel</Button> : null) },
        ]}
      />
    </Card>
  );
}

export function Plans({ title }: Readonly<{ title: string }>) {
  const { go, query } = useDesk('plans');
  const seen = query.get('sold') ?? '0';
  return (
    <Page title={title} description="A package is a number of sessions paid once. A membership takes a percentage off every visit.">
      <Card title="Sell"><Sell onDone={() => go(`?sold=${Number(seen) + 1}`)} /></Card>
      <Side key={seen}>
        <Sold title="Packages" kind="packages" left={(p) => `${String(p.values.left)} of ${String(p.values.sessions)} left`} />
        <Sold title="Members" kind="memberships" left={(p) => `${String(p.values.discountPercent)} % off`} />
      </Side>
    </Page>
  );
}
