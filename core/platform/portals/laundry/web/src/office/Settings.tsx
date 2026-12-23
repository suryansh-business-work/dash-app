/** Rules and wages: what a worker earns per piece at each stage, express pay, rider stops, re-work, points, alerts and customer messages. */
import { Card, Form, FormMoney, FormNumber, FormSubmit, FormSwitch, FormText, notifySuccess, rules, useApi, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import type { Settings as Rules } from '../api.ts';
import { Loaded, moment, Page, send, Side, useDesk, useLabels } from '../common.tsx';

/** Stages a worker is paid for, piece by piece (`settings.rs`). */
export const PAID = ['sorting', 'stain', 'washing', 'dry-cleaning', 'drying', 'ironing', 'quality', 'packing'];

const amount = (most: number) => rules.money().typeError('Enter a number').required('Enter an amount.').max(most, `Use at most ${most}.`);

export const settingsSchema = y.object({
  stageRates: y.object(Object.fromEntries(PAID.map((s) => [s, amount(10_000)]))),
  expressFactor: y.number().typeError('Enter a number').required('Enter a number.').min(1, 'Use 1 to 3.').max(3, 'Use 1 to 3.'),
  stopRate: amount(10_000),
  reworkPenalty: amount(10_000),
  pointsPer100: y.number().typeError('Enter a number').required('Enter a number.').min(0, 'Use 0 to 10000.').max(10_000, 'Use 0 to 10000.'),
  alertEmail: rules.email(),
  notifyCustomers: y.boolean().required(),
  trackingUrl: rules.url().test('https', 'Use an https:// address.', (v) => !v || v.startsWith('https://')),
});

function Edit({ s, reload }: Readonly<{ s: Rules; reload: () => void }>) {
  const { api, boss } = useDesk('settings');
  const stage = useLabels('items', 'stage').label;
  const form = useSchemaForm(settingsSchema, {
    defaultValues: {
      stageRates: Object.fromEntries(PAID.map((p) => [p, String(s.stageRates[p] ?? 0)])), expressFactor: String(s.expressFactor), stopRate: String(s.stopRate),
      reworkPenalty: String(s.reworkPenalty), pointsPer100: String(s.pointsPer100), alertEmail: s.alertEmail, notifyCustomers: s.notifyCustomers, trackingUrl: s.trackingUrl,
    },
    onSubmit: async (v: InferType<typeof settingsSchema>) => {
      await send('PUT', api('settings'), v);
      notifySuccess('Saved.');
      reload();
    },
  });
  return (
    <Form form={form} label="Rules and wages">
      <Card title="Pay per piece at each stage">
        <Side columns={4}>{PAID.map((p) => <FormMoney key={p} name={`stageRates.${p}`} label={stage(p)} />)}</Side>
      </Card>
      <Card title="Other pay">
        <Side columns={3}>
          <FormNumber name="expressFactor" label="Express pays this many times" hint="1 to 3, such as 1.5" />
          <FormMoney name="stopRate" label="Rider pay per stop" />
          <FormMoney name="reworkPenalty" label="Taken for each piece sent back" />
        </Side>
      </Card>
      <Card title="Customers and alerts">
        <Side>
          <FormNumber name="pointsPer100" label="Loyalty points per 100 spent" />
          <FormText name="alertEmail" label="Alert email" hint="Low stock, broken machines and claims are mailed here." />
          <FormText name="trackingUrl" label="Tracking page" hint="Leave empty to use this portal's own page." />
          <FormSwitch name="notifyCustomers" label="Message customers when their order moves" />
        </Side>
      </Card>
      <Box><FormSubmit disabled={!boss} /></Box>
    </Form>
  );
}

export function SettingsPage({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk('settings');
  const state = useApi<Rules>(api('settings'));
  return (
    <Page title={title} description={boss ? undefined : 'Only owners and admins change these.'}>
      <Loaded state={state}>
        {(s) => (
          <>
            {s.savedAt && <Box sx={{ color: 'text.secondary', typography: 'body2' }}>Last saved {moment(s.savedAt)} by {s.savedBy}.</Box>}
            <Edit key={s.savedAt} s={s} reload={state.reload} />
          </>
        )}
      </Loaded>
    </Page>
  );
}
