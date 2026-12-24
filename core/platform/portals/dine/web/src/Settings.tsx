/** Rules: which orders need a yes, how prices are written, how long a table is kept, and what guests hear. */
import { act, Card, Form, FormNumber, FormSubmit, FormSwitch, Loaded, moment, Page, rules, send, Side, useApi, useDesk, useSchemaForm, y } from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';
import type { Settings as Rules } from './api.ts';

const whole = (least: number, most: number) => rules.whole(least, most, `Use ${least} to ${most}.`).required(`Use ${least} to ${most}.`);
const on = y.boolean().required();

export const settingsSchema = y.object({
  autoAccept: on, taxIncluded: on, payOnline: on, cashOnDelivery: on, notifyGuests: on, tableMinutes: whole(15, 600), mostGuests: whole(1, 100), remindHours: whole(0, 72),
});

function Edit({ s, reload }: Readonly<{ s: Rules; reload: () => void }>) {
  const { api, boss } = useDesk('settings');
  const { savedAt, savedBy, ...now } = s;
  const form = useSchemaForm(settingsSchema, {
    defaultValues: { ...now, tableMinutes: String(s.tableMinutes), mostGuests: String(s.mostGuests), remindHours: String(s.remindHours) },
    onSubmit: async (v) => { if (await act(() => send('PUT', api('settings'), v), 'Saved.')) reload(); },
  });
  return (
    <Card title="Orders, tables and messages">
      <Form form={form} label="Rules">
        <FormSwitch name="autoAccept" label="Orders from the app and the table QR codes go to the kitchen without a yes" />
        <FormSwitch name="taxIncluded" label="Prices on the menu have the tax in them" />
        <FormSwitch name="payOnline" label="Guests may pay online" hint="Connect a payment gateway in Integrations first." />
        <FormSwitch name="cashOnDelivery" label="Guests may pay the rider in cash" />
        <Side columns={3}>
          <FormNumber name="tableMinutes" label="Minutes a reservation keeps its table" required />
          <FormNumber name="mostGuests" label="Most guests in the app" required />
          <FormNumber name="remindHours" label="Remind this many hours before" required hint="0 never reminds." />
        </Side>
        <FormSwitch name="notifyGuests" label="Message guests about their orders and reservations" />
        <FormSubmit disabled={!boss} />
      </Form>
      {savedAt && <Typography variant="body2" color="text.secondary">Last saved {moment(savedAt)} by {savedBy}.</Typography>}
    </Card>
  );
}

export function SettingsPage({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk('settings');
  const state = useApi<Rules>(api('settings'));
  return <Page title={title} description={boss ? undefined : 'Only owners and admins change these.'}><Loaded state={state}>{(s) => <Edit key={s.savedAt} s={s} reload={state.reload} />}</Loaded></Page>;
}
