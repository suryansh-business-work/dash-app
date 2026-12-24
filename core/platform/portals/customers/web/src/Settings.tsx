/** Rules: what earns points, how long they last, and what customers hear. */
import {
  act, Card, Form, FormCheckboxes, FormNumber, FormSubmit, FormSwitch, Loaded, moment, Page, rules, send, Side, useApi, useDesk, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';
import type { Settings as Rules } from './api.ts';

const EARNERS = [
  { value: 'pos', label: 'Point of Sale' }, { value: 'salon', label: 'Salon' }, { value: 'bookings', label: 'Bookings' }, { value: 'dine', label: 'Dine' }, { value: 'realstate', label: 'Real Estate' },
];
const spend = 'Use 0.01 to 1000000.';
const whole = (most: number) => rules.whole(0, most, `Use 0 to ${most}.`).required(`Use 0 to ${most}.`);

export const settingsSchema = y.object({
  loyaltyOn: y.boolean().required(), spendPerPoint: y.number().typeError(spend).min(0.01, spend).max(1_000_000, spend).required(spend), earnIn: y.array(y.string().required()).required(),
  expireDays: whole(3650), welcomePoints: whole(100_000), birthdayPoints: whole(100_000), notifyCustomers: y.boolean().required(),
});

function Edit({ s, reload }: Readonly<{ s: Rules; reload: () => void }>) {
  const { api, boss } = useDesk('settings');
  const { savedAt, savedBy, ...now } = s;
  const form = useSchemaForm(settingsSchema, {
    defaultValues: { ...now, spendPerPoint: String(s.spendPerPoint), expireDays: String(s.expireDays), welcomePoints: String(s.welcomePoints), birthdayPoints: String(s.birthdayPoints) },
    onSubmit: async (v) => { if (await act(() => send('PUT', api('settings'), v), 'Saved.')) reload(); },
  });
  return (
    <Card title="Points and messages">
      <Form form={form} label="Rules">
        <FormSwitch name="loyaltyOn" label="Customers earn points for what they buy" />
        <FormCheckboxes name="earnIn" label="Points are earned in" options={EARNERS} hint="The shop and the laundry keep points of their own." />
        <Side>
          <FormNumber name="spendPerPoint" label="Spend for one point" />
          <FormNumber name="expireDays" label="Points last this many days" hint="0 keeps them for good." />
          <FormNumber name="welcomePoints" label="Points for signing up in an app" />
          <FormNumber name="birthdayPoints" label="Points on a birthday" />
        </Side>
        <FormSwitch name="notifyCustomers" label="Message customers about points, vouchers and answers" />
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
