/** The booking page: whether it is open, how it looks, what people accept, and how payments, reminders and repeating events work. */
import {
  Card, Form, FormCheckboxes, FormColor, FormNumber, FormPhone, FormRadio, FormSelect, FormSubmit, FormSwitch, FormText, msg, notifyError, notifySuccess, rules, useApi, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { SettingsPage as Facts } from '../api.ts';
import { Loaded, Page, send, Side, useDesk } from '../common.tsx';

const BEFORE = [['1', '1 hour'], ['2', '2 hours'], ['3', '3 hours'], ['6', '6 hours'], ['12', '12 hours'], ['24', '1 day'], ['48', '2 days'], ['72', '3 days'], ['168', '1 week']].map(([value, label]) => ({ value: value!, label: label! }));
const LOOKS = [{ value: 'auto', label: 'As the visitor\'s device' }, { value: 'light', label: 'Light' }, { value: 'dark', label: 'Dark' }];
const SHAPES = [{ value: 'round', label: 'Round corners' }, { value: 'square', label: 'Square corners' }];
const zones = (): Array<{ value: string; label: string }> => Intl.supportedValuesOf('timeZone').map((z) => ({ value: z, label: z.replaceAll('_', ' ') }));

export const settingsSchema = y.object({
  page: y.boolean().required(),
  name: rules.text(120), headline: rules.text(160), about: rules.text(4000),
  colour: y.string().required().matches(/^#[0-9a-f]{6}$/i, msg('Use a colour like #1d4ed8.')),
  look: y.string().required(), shape: y.string().required(),
  email: rules.email(), phone: rules.phone(), website: rules.url(),
  terms: rules.text(8000), privacyUrl: rules.url(), timeZone: y.string().default(''),
  payNote: rules.text(1000), payLink: rules.url(), payOnline: y.boolean().required(), holdMinutes: rules.whole(5, 10_080),
  offerHours: rules.whole(1, 168), reminders: y.array(y.string().required()).max(4, msg('Use at most 4 reminders.')).required(),
  whatsapp: y.boolean().required(), teamEmail: rules.email(), partnerApi: y.boolean().required(), seriesDays: rules.whole(7, 365),
});

function Address({ address, open }: Readonly<{ address: string; open: boolean }>) {
  const copy = () => navigator.clipboard.writeText(address).then(() => notifySuccess('The address is copied.'), () => notifyError('It could not be copied. Select the address instead.'));
  return (
    <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
      {open ? <Link href={address} target="_blank" rel="noopener noreferrer" sx={{ overflowWrap: 'anywhere' }}>{address}</Link> : <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{address}</Typography>}
      <Button color="inherit" variant="outlined" onClick={() => void copy()}>Copy the address</Button>
    </Stack>
  );
}

function Fields({ facts, onSaved }: Readonly<{ facts: Facts; onSaved: () => void }>) {
  const { api } = useDesk('settings');
  const { usedName, usedZone, address, canEdit, version, ...known } = facts;
  const form = useSchemaForm(settingsSchema, {
    defaultValues: { ...known, holdMinutes: String(known.holdMinutes), offerHours: String(known.offerHours), seriesDays: String(known.seriesDays), reminders: known.reminders.map(String) },
    onSubmit: async (v) => {
      await send('PUT', api('settings'), { ...v, reminders: v.reminders.map(Number), version });
      notifySuccess('The settings are saved.');
      onSaved();
    },
  });
  const off = { disabled: !canEdit };
  // A reminder set by a tool may be at another hour.
  const before = [...BEFORE, ...known.reminders.map(String).filter((h) => !BEFORE.some((b) => b.value === h)).map((h) => ({ value: h, label: `${h} hours` }))];
  return (
    <Form form={form} label="Booking page and rules">
      {!canEdit && <Alert severity="info">Only owners and admins can change these.</Alert>}
      <Card title="Booking page">
        <Stack spacing={2}>
          <FormSwitch name="page" label="Anybody can open the booking page" {...off} />
          <Address address={address} open={known.page} />
          <Side>
            <FormText name="name" label="Name" hint={`Empty: ${usedName}`} {...off} /><FormText name="headline" label="Headline" {...off} />
          </Side>
          <FormText name="about" label="About you" multiline minRows={3} {...off} />
          <Side columns={3}>
            <FormText name="email" label="Email for questions" type="email" {...off} /><FormPhone name="phone" label="Phone" {...off} /><FormText name="website" label="Website" type="url" {...off} />
          </Side>
        </Stack>
      </Card>
      <Card title="Look">
        <Side columns={3}>
          <FormColor name="colour" label="Your colour" {...off} /><FormRadio name="look" label="Background" options={LOOKS} {...off} /><FormRadio name="shape" label="Shape" options={SHAPES} {...off} />
        </Side>
      </Card>
      <Card title="What people accept">
        <Stack spacing={2}>
          <FormText name="terms" label="Your terms" multiline minRows={3} hint="People accept them together with the cancellation rules." {...off} />
          <FormText name="privacyUrl" label="Link to your privacy notice" type="url" {...off} />
        </Stack>
      </Card>
      <Card title="Payment">
        <Stack spacing={2}>
          <FormSwitch name="payOnline" label="Pay online, through the payment gateway connected in Integrations" {...off} />
          <FormText name="payNote" label="How people pay" multiline minRows={2} hint="Such as your bank details, or that you take cards at the desk." {...off} />
          <Side>
            <FormText name="payLink" label="Link to pay" type="url" hint="Used when online payment is off or does not open. {number} and {amount} are filled in." {...off} />
            <FormNumber name="holdMinutes" label="Minutes a place is kept for who still has to pay" required {...off} />
          </Side>
        </Stack>
      </Card>
      <Card title="Messages and dates">
        <Stack spacing={2}>
          <FormCheckboxes name="reminders" label="Remind people before it starts" options={before} {...off} />
          <FormSwitch name="whatsapp" label="Also on WhatsApp, when they gave a phone number" {...off} />
          <Side>
            <FormText name="teamEmail" label="Email that hears of every booking" type="email" {...off} />
            <FormSelect name="timeZone" label="Time zone" none={`As the organization: ${usedZone}`} options={zones()} {...off} />
            <FormNumber name="offerHours" label="Hours a free place is offered to who waits" required {...off} /><FormNumber name="seriesDays" label="Days ahead repeating events are added" required {...off} />
          </Side>
        </Stack>
      </Card>
      <Card title="Other systems">
        <Stack spacing={2}>
          <FormSwitch name="partnerApi" label="Other systems may book with an API key" {...off} />
          <Typography variant="body2" color="text.secondary">Keys are made in the Developers portal, with the scopes Read and Send events. A key sees the services on the booking page, their free times and the bookings it made itself, never those of others.</Typography>
        </Stack>
      </Card>
      {canEdit && <div><FormSubmit>Save settings</FormSubmit></div>}
    </Form>
  );
}

export function SettingsSection({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk('settings');
  const state = useApi<Facts>(api('settings'));
  return <Page title={title}><Loaded state={state}>{(facts) => <Fields key={facts.version} facts={facts} onSaved={state.reload} />}</Loaded></Page>;
}
