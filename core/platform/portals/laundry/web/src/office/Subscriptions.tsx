/** Packages: give a customer a monthly package, see what is left of each, and (owners) cancel one. */
import {
  Card, Form, FormDate, FormRecordInput, FormSelect, FormSubmit, FormSwitch, notifySuccess, rules, useConfirm, useSchemaForm, y, type Field, type InferType, type PortalRecord,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { attempt, Choice, Page, refTitle, Rows, send, Side, useDesk, useOptions, useRecords } from '../common.tsx';

const CUSTOMER: Field = { key: 'customer', label: 'Customer', type: 'ref', module: 'customers', required: true, help: 'Type a name or a phone number.' };
const LIVE = ['active', 'used-up'];

export const subscribeSchema = y.object({
  customer: y.string().required('Find the customer.'),
  plan: y.string().required('Choose the package.'),
  start: rules.day(),
  autoRenew: y.boolean().required(),
});

function Give({ onDone }: Readonly<{ onDone: () => void }>) {
  const { api } = useDesk('subscriptions');
  const plans = useOptions('plans', { active: 'true' });
  const form = useSchemaForm(subscribeSchema, {
    defaultValues: { customer: '', plan: '', start: '', autoRenew: true },
    onSubmit: async (v: InferType<typeof subscribeSchema>) => {
      const made = await send<PortalRecord>('POST', api('subscriptions'), v);
      notifySuccess(`${String(made.values.label)} starts.`);
      form.reset();
      onDone();
    },
  });
  return (
    <Form form={form} label="Give a package">
      <FormRecordInput field={CUSTOMER} />
      <FormSelect name="plan" label="Package" required options={plans} />
      <FormDate name="start" label="First day" hint="Today when left empty. A package lasts a month." />
      <FormSwitch name="autoRenew" label="Renew every month" />
      <FormSubmit busyLabel="Saving…">Give the package</FormSubmit>
    </Form>
  );
}

export function Subscriptions({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk('subscriptions');
  const confirm = useConfirm();
  const subs = useRecords('subscriptions');
  const cancel = async (s: PortalRecord) => {
    const sure = await confirm({ title: 'Cancel this package?', message: String(s.values.label), confirmLabel: 'Cancel the package', destructive: true });
    if (sure && await attempt(() => send('POST', api(`subscriptions/${s.id}/cancel`)), 'The package is cancelled.')) subs.reload();
  };
  return (
    <Page title={title} description="Monthly packages: a number of pieces or kilos each month, paid in advance.">
      <Side>
        <Card title="Give a package"><Give onDone={subs.reload} /></Card>
        <Card title="Packages">
          <Rows
            label="Packages" empty="No packages yet." rows={subs.items} id={(s) => s.id}
            columns={[
              { label: 'Customer', cell: (s) => refTitle(s, 'customer') },
              { label: 'Package', cell: (s) => refTitle(s, 'plan') },
              { label: 'Days', cell: (s) => `${String(s.values.start)} to ${String(s.values.end)}` },
              { label: 'Left', cell: (s) => `${String(s.values.piecesLeft)} pieces, ${String(s.values.kgLeft)} kg` },
              { label: 'Status', cell: (s) => <Choice module="subscriptions" field="status" value={s.values.status} /> },
              {
                label: '', end: true,
                cell: (s) => (boss && LIVE.includes(String(s.values.status)) ? <Button size="small" color="error" onClick={() => void cancel(s)}>Cancel</Button> : null),
              },
            ]}
          />
        </Card>
      </Side>
    </Page>
  );
}
