/** The organization's rules for selling: holds, lead ownership, discounts, cost sheets, demands, reminders, purchases,
 * letters, and the key property portals send leads with. */
import { Card, Form, FormNumber, FormSubmit, FormText, notifySuccess, rules, useApi, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Settings as Facts } from './api.ts';
import { act, Loaded, Page, send, Side, useDesk } from './common.tsx';

const whole = (min: number, max: number) => rules.whole(min, max);

export const settingsSchema = y.object({
  holdHours: whole(1, 720),
  holdsPerBuyer: whole(1, 20),
  leadDays: whole(1, 730),
  discountLimit: y.number().typeError('Enter a number').min(0, 'Use 0 to 50').max(50, 'Use 0 to 50').required('Enter a number'),
  quoteDays: whole(1, 90),
  demandDays: whole(1, 90),
  reminderDays: y.string().trim().required('Write the days, like -3, 0, 7, 15')
    .test('days', 'Write up to 8 whole days between -30 and 365, apart by commas.', (v) => {
      const days = String(v).split(',').map((d) => d.trim()).filter(Boolean);
      return days.length <= 8 && days.every((d) => /^-?\d+$/.test(d) && Number(d) >= -30 && Number(d) <= 365);
    }),
  poLimit: rules.money().typeError('Enter a number').required('Enter a number'),
  teamEmail: rules.email(),
  company: rules.text(120),
  address: rules.text(300),
  signatory: rules.text(120),
});

function Edit({ s, reload }: Readonly<{ s: Facts; reload: () => void }>) {
  const desk = useDesk('settings');
  const form = useSchemaForm(settingsSchema, {
    defaultValues: {
      holdHours: String(s.holdHours), holdsPerBuyer: String(s.holdsPerBuyer), leadDays: String(s.leadDays), discountLimit: String(s.discountLimit), quoteDays: String(s.quoteDays),
      demandDays: String(s.demandDays), reminderDays: s.reminderDays.join(', '), poLimit: String(s.poLimit), teamEmail: s.teamEmail, company: s.company, address: s.address, signatory: s.signatory,
    },
    onSubmit: async (v: InferType<typeof settingsSchema>) => {
      const reminderDays = v.reminderDays.split(',').map((d) => Number(d.trim())).filter((d) => !Number.isNaN(d));
      await send('PUT', desk.api('settings'), { ...v, reminderDays, version: s.version });
      notifySuccess('Saved.');
      reload();
    },
  });
  return (
    <Form form={form} label="Settings">
      <Card title="Selling">
        <Side columns={3}>
          <FormNumber name="holdHours" label="Hours a hold lasts" hint="Owners may hold longer" />
          <FormNumber name="holdsPerBuyer" label="Units one buyer may hold" />
          <FormNumber name="leadDays" label="Days a partner owns a buyer" />
          <FormNumber name="discountLimit" label="Discount without approval (%)" />
          <FormNumber name="quoteDays" label="Days a cost sheet is valid" />
        </Side>
      </Card>
      <Card title="Collections">
        <Side columns={3}>
          <FormNumber name="demandDays" label="Days to pay a demand" />
          <FormText name="reminderDays" label="Reminders, days from the due day" hint="Negative is before it" />
          <FormNumber name="poLimit" label="Orders above this need an owner" />
        </Side>
      </Card>
      <Card title="Letters">
        <Side>
          <FormText name="company" label="Company on letters" />
          <FormText name="signatory" label="Signed by" />
          <FormText name="teamEmail" label="Team email" hint="Gets approvals, holds that ended and brokerage due" />
          <FormText name="address" label="Address on letters" />
        </Side>
      </Card>
      <Box><FormSubmit disabled={!desk.boss} /></Box>
    </Form>
  );
}

function LeadKey({ set }: Readonly<{ set: boolean }>) {
  const desk = useDesk('settings');
  const [key, setKey] = useState('');
  const make = () => void act(async () => setKey((await send<{ key: string }>('POST', desk.api('settings/lead-key'))).key), 'A new key is made. The old one stops working.');
  const address = `${window.location.origin}/api/public/realstate/${desk.org}/leads`;
  return (
    <Card title="Leads from property portals">
      <Typography variant="body2">Portals and your website send leads to <code style={{ overflowWrap: 'anywhere' }}>{address}</code> with the key in the <code>x-realstate-key</code> header.</Typography>
      {key && <Alert severity="success" sx={{ my: 1 }}>Copy it now, it is shown once: <code style={{ overflowWrap: 'anywhere' }}>{key}</code></Alert>}
      <Button sx={{ mt: 1 }} disabled={!desk.boss} onClick={make}>{set ? 'Make a new key' : 'Make the key'}</Button>
    </Card>
  );
}

export function Settings({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('settings');
  const state = useApi<Facts>(desk.api('settings'));
  return (
    <Page title={title} description={desk.boss ? undefined : 'Only owners and admins change these.'}>
      <Loaded state={state}>{(s) => <><Edit key={s.version} s={s} reload={state.reload} /><LeadKey set={s.leadKeySet} /></>}</Loaded>
    </Page>
  );
}
