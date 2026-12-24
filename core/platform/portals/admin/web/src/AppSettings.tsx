/**
 * App settings: how dates, times and money read across the organization's apps, the youngest age that may sign up,
 * the targets of the members dashboard, and which portals appear in chat and in the apps menu. One record per organization, created on the first save.
 */
import { Card, Form, FormAutocomplete, FormCheckboxes, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, SectionHeader, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { appSettingsPath, bool, list, num, saveSettings, str, type SettingsAnswer } from './api.ts';
import { Loading, Problem, ReadOnly, useManager } from './common.tsx';
import { appSettingsSchema } from './schemas.ts';

const DATE_PRESETS = ['dd MMM yyyy', 'dd/MM/yyyy', 'MM/dd/yyyy', 'yyyy-MM-dd', 'EEE, dd MMM yyyy'];
const TIME_PRESETS = ['hh:mm a', 'HH:mm', 'h:mm a', 'HH:mm:ss'];
/** The usual ones first, then every time zone the browser knows. */
export const TIME_ZONES = [...new Set([
  'Asia/Kolkata', 'Asia/Dubai', 'Asia/Singapore', 'Europe/London', 'Europe/Berlin', 'America/New_York', 'America/Los_Angeles', 'Australia/Sydney', 'UTC', ...Intl.supportedValuesOf('timeZone'),
])];
/** With the one that is saved, also when the browser does not know it. */
const zones = (saved: string) => [...new Set([saved, ...TIME_ZONES])].filter(Boolean).map((zone) => ({ value: zone, label: zone }));
const WEEK = [{ value: 'monday', label: 'Monday' }, { value: 'sunday', label: 'Sunday' }, { value: 'saturday', label: 'Saturday' }];

/** A sample of a date format, enough to see what it means (EEE, dd, d, MMMM, MMM, MM, yyyy; hh, h, HH, mm, ss, a). */
export function sample(pattern: string, at = new Date(2026, 2, 7, 14, 5, 9)): string {
  const months = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
  const pad = (n: number) => String(n).padStart(2, '0');
  const h12 = at.getHours() % 12 || 12;
  const tokens: Record<string, string> = {
    EEE: ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'][at.getDay()]!, yyyy: String(at.getFullYear()), MMMM: months[at.getMonth()]!, MMM: months[at.getMonth()]!.slice(0, 3), MM: pad(at.getMonth() + 1),
    dd: pad(at.getDate()), d: String(at.getDate()), HH: pad(at.getHours()), hh: pad(h12), h: String(h12), mm: pad(at.getMinutes()),
    ss: pad(at.getSeconds()), a: at.getHours() < 12 ? 'AM' : 'PM',
  };
  return pattern.replace(/EEE|yyyy|MMMM|MMM|MM|dd|d|HH|hh|h|mm|ss|a/g, (t) => tokens[t]!);
}

export function AppSettings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const answer = useApi<SettingsAnswer>(appSettingsPath(org.slug));
  if (answer.loading && !answer.data) return <Loading />;
  if (answer.error && !answer.data) return <Problem error={answer.error} retry={answer.reload} />;
  return <Settings title={title} answer={answer.data ?? { record: null }} />;
}

function Settings({ title, answer }: Readonly<{ title: string; answer: SettingsAnswer }>) {
  const { org, session } = usePortal();
  const manager = useManager();
  const [record, setRecord] = useState(answer.record);
  const v = record?.values ?? {};
  const all = session.apps.map((a) => a.id);
  const form = useSchemaForm(appSettingsSchema, {
    defaultValues: {
      dateFormat: str(v.dateFormat) || 'dd MMM yyyy',
      timeFormat: str(v.timeFormat) || 'hh:mm a',
      timeZone: str(v.timeZone) || 'Asia/Kolkata',
      currency: str(v.currency) || 'INR',
      weekStart: str(v.weekStart) || 'monday',
      minSignupAge: String(num(v.minSignupAge) ?? answer.defaults?.minSignupAge ?? 18),
      openSignup: bool(v.openSignup),
      truecallerSignup: bool(v.truecallerSignup),
      chatPortals: record ? list(v.chatPortals) : all,
      appsPortals: record ? list(v.appsPortals) : all,
      targetMembers: num(v.targetMembers) ?? null,
      targetActive: num(v.targetActive) ?? null,
    },
    onSubmit: async (values) => {
      const out = await saveSettings(appSettingsPath(org.slug), { name: 'App settings', ...values }, record?.version ?? null);
      setRecord(out.record);
      form.reset(undefined, { keepValues: true });
      notifySuccess('Settings saved.');
    },
  });
  const formatField = (name: 'dateFormat' | 'timeFormat', label: string, presets: string[]) => (
    <>
      <FormText name={name} label={label} hint={`Reads as ${sample(form.watch(name))}`} disabled={!manager} slotProps={{ htmlInput: { list: `${name}-presets` } }} />
      <datalist id={`${name}-presets`}>{presets.map((p) => <option key={p} value={p} />)}</datalist>
    </>
  );
  const portals = session.apps.map((a) => ({ value: a.id, label: a.name }));
  const row = { direction: { xs: 'column', sm: 'row' }, spacing: { xs: 2.5, sm: 2 } } as const;

  return (
    <Form form={form} label={title}>
      <SectionHeader
        title={title}
        description="Formats and defaults every app of the organization uses."
        actions={manager && <FormSubmit>Save settings</FormSubmit>}
      />
      {!manager && <ReadOnly />}
      <Card title="Dates, times and money">
        <Stack spacing={2.5}>
          <Stack {...row}>
            {formatField('dateFormat', 'Date format', answer.presets?.date ?? DATE_PRESETS)}
            {formatField('timeFormat', 'Time format', answer.presets?.time ?? TIME_PRESETS)}
          </Stack>
          <Stack {...row}>
            <FormAutocomplete name="timeZone" label="Time zone" hint="Type a city to find it." disabled={!manager} options={zones(form.watch('timeZone'))} />
            <FormText name="currency" label="Currency" disabled={!manager} />
            <FormSelect name="weekStart" label="Week starts on" disabled={!manager} options={WEEK} />
          </Stack>
        </Stack>
      </Card>
      <Card title="Sign-up">
        <FormText name="minSignupAge" label="Youngest age to sign up" hint="For your own apps. The age the DashApp sign-up page checks is set in the main portal, under My organizations, Security." disabled={!manager} slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
        <Stack spacing={0.5} sx={{ mt: 2 }}>
          <FormSwitch name="openSignup" label="Anyone may sign up with a phone number" disabled={!manager} />
          <FormSwitch name="truecallerSignup" label="Offer sign-up with Truecaller" disabled={!manager} />
        </Stack>
      </Card>
      <Card title="Targets">
        <Stack {...row}>
          <FormText name="targetMembers" label="Members to reach" hint="The members dashboard compares with it. Empty: no target." disabled={!manager} slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
          <FormText name="targetActive" label="Active members, in percent" hint="The share who should use DashApp in the period shown." disabled={!manager} slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
        </Stack>
      </Card>
      <Card><FormCheckboxes name="chatPortals" label="Portals in chat" options={portals} disabled={!manager} /></Card>
      <Card><FormCheckboxes name="appsPortals" label="Portals in the apps menu" options={portals} disabled={!manager} /></Card>
    </Form>
  );
}
