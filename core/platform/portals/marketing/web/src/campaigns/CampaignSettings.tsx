/** The sending rules every campaign follows: quiet hours, speed, how much one person gets, test addresses, what counts as a result, the usual media of WhatsApp templates, own contact fields and the look of emails. */
import {
  canManage, Card, Form, FormCheckboxes, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { Loading, Problem } from '../common.tsx';
import { sendingSchema } from '../schemas.ts';
import { DefaultMedia } from '../WhatsApp.tsx';
import { EmailLook, OwnFields } from './EmailLook.tsx';
import { addresses, saveSettings, settingsPath, type Settings } from './api.ts';

const HOURS = Array.from({ length: 24 }, (_, h) => ({ value: String(h), label: `${h}:00` }));
/** The clocks in use, as minutes ahead of UTC. */
const CLOCKS = [...Array.from({ length: 27 }, (_, i) => (i - 12) * 60), -570, -210, 210, 270, 330, 345, 390, 570, 630].sort((a, b) => a - b);
export const clock = (m: number): string => {
  const a = Math.abs(m);
  return `UTC${m < 0 ? '-' : '+'}${Math.floor(a / 60)}:${String(a % 60).padStart(2, '0')}`;
};
/** What can count as a result of a campaign. */
export const SOURCES: Record<string, string> = { orders: 'Orders', payments: 'Payments', leads: 'Converted leads' };
const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } };

/** From when until when nothing goes out, and by which clock. */
export function QuietHours({ offset, locked, off }: Readonly<{ offset: number; locked: boolean; off: boolean }>) {
  const night = { disabled: locked || off };
  const clocks = CLOCKS.includes(offset) ? CLOCKS : [...CLOCKS, offset];
  return (
    <Box sx={{ ...two, gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' } }}>
      <FormSelect name="quietFrom" label="From" options={HOURS} {...night} />
      <FormSelect name="quietTo" label="Until" options={HOURS} {...night} />
      <FormSelect name="offset" label="Clock" options={clocks.map((m) => ({ value: String(m), label: clock(m) }))} disabled={locked} />
    </Box>
  );
}

export function CampaignSettings() {
  const { org } = usePortal();
  const settings = useApi<Settings>(settingsPath(org.slug));
  if (settings.error) return <Problem error={settings.error} retry={settings.reload} />;
  if (!settings.data) return <Loading />;
  return (
    <Stack spacing={2} sx={{ maxWidth: 1080 }}>
      <Rules key={settings.data.version} settings={settings.data} reload={settings.reload} />
      <DefaultMedia />
      <OwnFields />
      <EmailLook />
    </Stack>
  );
}

function Rules({ settings: s, reload }: Readonly<{ settings: Settings; reload: () => void }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const form = useSchemaForm(sendingSchema, {
    defaultValues: {
      ...s, quietFrom: String(s.quietFrom), quietTo: String(s.quietTo), offset: String(s.offset), emailPerMinute: String(s.emailPerMinute), whatsappPerMinute: String(s.whatsappPerMinute),
      cap: String(s.cap), capDays: String(s.capDays), attributionDays: String(s.attributionDays), testAddresses: s.testAddresses.join('\n'),
    },
    onSubmit: async (v) => {
      await saveSettings(org.slug, { ...(v as unknown as Settings), testAddresses: addresses(v.testAddresses), version: s.version });
      notifySuccess('Sending rules saved.');
      reload();
    },
  });
  const locked = { disabled: !manager };

  return (
    <Form form={form} label="Sending rules">
      {!manager && <Alert severity="info">Only managers change these rules.</Alert>}
      <Card title="Quiet hours">
        <Stack spacing={2}>
          <FormSwitch name="quietOn" label="Hold campaign messages at night; they go out in the morning" {...locked} />
          <QuietHours offset={s.offset} locked={!manager} off={!form.watch('quietOn')} />
        </Stack>
      </Card>
      <Card title="Limits">
        <Box sx={two}>
          <FormNumber name="emailPerMinute" label="Emails a minute" hint="Slower sending looks less like spam." {...locked} />
          <FormNumber name="whatsappPerMinute" label="WhatsApp messages a minute" {...locked} />
          <FormNumber name="cap" label="Campaign messages one person may get" hint="0 for no limit." {...locked} />
          <FormNumber name="capDays" label="In this many days" {...locked} />
        </Box>
      </Card>
      <Card title="Results">
        <Stack spacing={2}>
          <FormCheckboxes name="conversionSources" label="What counts as a result" options={Object.entries(SOURCES).map(([value, label]) => ({ value, label }))} hint="Pick orders or payments, not both: most orders are paid for too." {...locked} />
          <FormNumber name="attributionDays" label="Days it counts after a click" hint="1 to 90. A WhatsApp message counts from when it was read. A change counts from now on." {...locked} />
        </Stack>
      </Card>
      <Card title="Tests and links">
        <Stack spacing={2}>
          <FormText name="testAddresses" label="Test emails go to" hint="One address a line, at most 10." multiline minRows={2} {...locked} />
          <FormSwitch name="utm" label="Add the campaign's name to links, so website analytics knows where a visit came from" {...locked} />
        </Stack>
      </Card>
      {manager && <div><FormSubmit>Save rules</FormSubmit></div>}
    </Form>
  );
}
