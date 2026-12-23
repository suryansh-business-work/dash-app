/**
 * How Legal runs: the ways people may sign, how long they have, reminders, who is alerted, and which pages and forms
 * anyone can open without signing in. Owners and admins change it; the team reads it.
 */
import { Card, Form, FormCheckboxes, FormNumber, FormSubmit, FormSwitch, FormText, notifySuccess, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { ApiKeys } from './ApiKeys.tsx';
import { api, type LegalSettings, type SettingsAnswer } from './api.ts';
import { Loading, Problem, Row, useManager, useOptions } from './common.tsx';
import { settingsSchema } from './schemas.ts';

type Flag = { [K in keyof LegalSettings]: LegalSettings[K] extends boolean ? K : never }[keyof LegalSettings];

const SIGNING: Array<[Flag, string]> = [
  ['allowDraw', 'Draw a signature'],
  ['allowType', 'Type a signature'],
  ['allowUpload', 'Upload a picture of a signature'],
];
const PUBLIC: Array<[Flag, string, string]> = [
  ['publicPages', 'Published policies and the grievance officer', 'Consent forms are never listed.'],
  ['publicGrievances', 'A form to raise a grievance', 'The person gets its number and the officer by email.'],
  ['publicAppeals', 'A form to appeal a decision', 'One appeal at a time about the same thing.'],
  ['publicRequests', 'A form to ask legal for something', 'It lands in Requests to legal.'],
  ['publicReports', 'A form to report content', 'It lands in Reported content.'],
];

export function Settings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const loaded = useApi<SettingsAnswer>(api.settings(org.slug));
  const manager = useManager();
  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      {loaded.error && <Problem error={loaded.error} retry={loaded.reload} />}
      {!loaded.data && !loaded.error && <Loading />}
      {loaded.data && <SettingsForm loaded={loaded.data} />}
      {loaded.data && manager && <ApiKeys />}
    </Stack>
  );
}

function SettingsForm({ loaded }: Readonly<{ loaded: SettingsAnswer }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [saved, setSaved] = useState(loaded);
  const s = loaded.settings;
  const form = useSchemaForm(settingsSchema, {
    defaultValues: { ...s, alertEmails: s.alertEmails.join('\n'), blockedWords: s.blockedWords.join('\n'), allowedDomains: s.allowedDomains.join('\n') },
    onSubmit: async (settings) => {
      setSaved(await api.saveSettings(org.slug, settings, saved.version));
      notifySuccess('Settings saved.');
    },
  });
  const days = (name: 'expiryDays' | 'reminderDays' | 'renewalDays', label: string, hint: string) => <FormNumber name={name} label={label} hint={hint} disabled={!manager} />;
  const reasons = useOptions('reports', 'reason').filter((o) => o.value !== 'other');
  const open = PUBLIC.some(([key]) => saved.settings[key]);

  return (
    <Form form={form} sx={{ maxWidth: 840 }}>
      {!manager && <Alert severity="info">Only owners and admins can change these.</Alert>}
      <Card title="Signing">
        <Stack spacing={2}>
          <Stack component="fieldset" sx={{ border: 0, m: 0, p: 0 }}>
            <Typography component="legend" variant="body2" color="text.secondary">People may sign in these ways</Typography>
            {SIGNING.map(([key, label]) => <FormSwitch key={key} name={key} label={label} disabled={!manager} />)}
          </Stack>
          <Row>
            {days('expiryDays', 'Days to answer', 'How long a link to sign or accept works.')}
            {days('reminderDays', 'Remind every (days)', 'At most five times. 0 never reminds.')}
          </Row>
        </Stack>
      </Card>
      <Card title="Emails">
        <Stack spacing={2}>
          <FormText
            name="alertEmails" label="Alert addresses" multiline minRows={3} disabled={!manager}
            hint="Told about new grievances, appeals, requests and reports, and about what is due with nobody named. One on each line."
          />
          {days('renewalDays', 'Warn before a contract ends (days)', 'Its reminder address is emailed, else the alert addresses.')}
          <FormSwitch name="receipts" label="Email people what they accepted" disabled={!manager} />
        </Stack>
      </Card>
      <Card title="Open to everyone">
        <Stack spacing={1}>
          <Typography variant="body2" color="text.secondary">Anyone with the address can use what is switched on here, without an account.</Typography>
          {PUBLIC.map(([key, label, hint]) => <FormSwitch key={key} name={key} label={label} hint={hint} disabled={!manager} />)}
          {open && <Typography variant="body2">Your public page: <Link href={saved.publicUrl} target="_blank" rel="noreferrer" sx={{ overflowWrap: 'anywhere' }}>{saved.publicUrl}</Link></Typography>}
        </Stack>
      </Card>
      <Card title="Reports of content">
        <FormCheckboxes name="detailsReasons" label="Reasons people must explain, besides “something else”" options={reasons} disabled={!manager} />
      </Card>
      <Card title="Checking listings">
        <Stack spacing={2}>
          <Typography variant="body2" color="text.secondary">
            Your apps ask Legal to check the text of a listing before it is published. It finds phone numbers, email addresses, links, ways to pay outside the platform and bad words.
          </Typography>
          <FormText name="blockedWords" label="Words a listing may not hold" multiline minRows={3} disabled={!manager} hint="Besides the ones every check knows. One word or phrase on each line." />
          <FormText name="allowedDomains" label="Sites a listing may link to" multiline minRows={2} disabled={!manager} hint="A link to one of these, or to anything under it, passes. One on each line, such as shop.example.com." />
          <FormSwitch name="checkWithAi" label="Let the AI read listings too" hint="A second look for what the rules cannot see. It uses the AI connection of the organization." disabled={!manager} />
        </Stack>
      </Card>
      {manager && <FormSubmit sx={{ alignSelf: 'flex-start' }}>Save settings</FormSubmit>}
    </Form>
  );
}
