/**
 * Settings, one tab per area: how account deletions go and how long sign-ins are kept (owners and admins), the signed-in
 * person's own table API token. dashapp's platform team also gets what runs for everyone: rate limiting, how long
 * sign-in tokens last and the backup schedule; the server sends those sections to nobody else.
 */
import {
  type AnyForm, Card, Form, formatDateTime, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, SectionHeader, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import {
  revokeToken, rotateToken, saveSettings, settingsPath, tableUrl, tokenPath,
  type AuthSettings, type BackupSettings, type DeletionSettings, type ItSettings, type RateLimitSettings, type ReleaseSettings, type Settings as All, type SettingsAnswer, type SignInSettings, type StatusPageSettings, type TokenInfo,
} from './api.ts';
import { BuildForm } from './Builds.tsx';
import { Loading, message, Problem } from './common.tsx';
import { authSettingsSchema, backupSettingsSchema, deletionSettingsSchema, itSettingsSchema, rateLimitSettingsSchema, releaseSettingsSchema, signInSettingsSchema, statusPageSettingsSchema } from './schemas.ts';

const TABS = [['rate-limits', 'Rate limiting'], ['authentication', 'Authentication'], ['status-page', 'Status page'], ['deletions', 'Account deletions'], ['releases', 'Release notes'], ['builds', 'Build messages'], ['sign-ins', 'Sign-ins'], ['it', 'IT'], ['backups', 'Backups'], ['table-api', 'Table API']] as const;
type TabId = (typeof TABS)[number][0];

export function Settings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const data = useApi<SettingsAnswer>(settingsPath(org.slug));
  const [picked, setTab] = useState<TabId | null>(null);
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const { settings, canManage: manage } = data.data!;
  const tabs = TABS.filter(([id]) => id === 'table-api' || settings[id]);
  const tab = picked ?? tabs[0]![0];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How the organization's technical settings are set. Each tab saves on its own." />
      <Tabs value={tab} onChange={(_, v: TabId) => setTab(v)} variant="scrollable" allowScrollButtonsMobile>
        {tabs.map(([id, label]) => <Tab key={id} value={id} label={label} />)}
      </Tabs>
      {tab !== 'table-api' && !manage && <Alert severity="info">Only the organization&apos;s owners and admins change these settings.</Alert>}
      {tab === 'rate-limits' && <RateLimitForm initial={settings['rate-limits']!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'authentication' && <AuthForm initial={settings.authentication!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'status-page' && <StatusPageForm initial={settings['status-page']!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'deletions' && <DeletionForm initial={settings.deletions!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'releases' && <ReleaseForm initial={settings.releases!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'builds' && <BuildForm initial={settings.builds!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'sign-ins' && <SignInForm initial={settings['sign-ins']!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'it' && <ItForm initial={settings.it!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'backups' && <BackupForm initial={settings.backups!} disabled={!manage} onSaved={data.reload} />}
      {tab === 'table-api' && <TableApi />}
    </Stack>
  );
}

/** The form of one settings section, which saves by itself. `bodyOf` makes what is saved from what was checked. */
function useSection<V extends Record<string, unknown>>(section: keyof All, schema: Parameters<typeof useSchemaForm>[0], defaultValues: V, onSaved: () => void, bodyOf = (checked: object) => checked) {
  const { org } = usePortal();
  return useSchemaForm(schema, {
    defaultValues,
    onSubmit: async (checked) => {
      await saveSettings(org.slug, section, bodyOf(checked) as All[typeof section]);
      notifySuccess('Settings saved.');
      onSaved();
    },
  });
}

function Section({ title, form, disabled, children }: Readonly<{ title: string; form: AnyForm; disabled: boolean; children: ReactNode }>) {
  return (
    <Card title={title}>
      <Form form={form} spacing={1.5} sx={{ maxWidth: 560 }}>
        {children}
        <Box><FormSubmit disabled={disabled} /></Box>
      </Form>
    </Card>
  );
}

type SectionProps<T> = Readonly<{ initial: T; disabled: boolean; onSaved: () => void }>;

function RateLimitForm({ initial, disabled, onSaved }: SectionProps<RateLimitSettings>) {
  const form = useSection('rate-limits', rateLimitSettingsSchema, { ...initial, exemptRoles: initial.exemptRoles.join(', ') }, onSaved);
  return (
    <Section title="Rate limiting" form={form} disabled={disabled}>
      <FormSwitch name="enabled" label="Rate limiting on" disabled={disabled} />
      <FormSwitch name="monitorOnly" label="Monitor only: count, but block nobody" disabled={disabled} />
      <FormSwitch name="portals" label="These rules count for DashApp's own portals too" disabled={disabled} />
      {form.watch('portals') && <Alert severity="info">Every portal asks these rules before it answers a request. Try a new rule as &quot;Monitor only&quot; first. Platform admins are never stopped in this portal, so a wrong rule can always be undone here.</Alert>}
      <FormText name="exemptRoles" label="Exempt roles" hint="Roles no rule ever limits, separated by commas." disabled={disabled} />
      <FormText name="allowIps" label="Always allowed" hint="IP addresses or ranges, one per line." multiline minRows={2} disabled={disabled} />
      <FormText name="blockIps" label="Always blocked" hint="IP addresses or ranges, one per line." multiline minRows={2} disabled={disabled} />
      <FormText name="defaultMessage" label="Message" hint="What a blocked caller is told when the rule has no message of its own." disabled={disabled} />
      <FormSwitch name="headers" label="Tell callers how much is left (RateLimit headers)" disabled={disabled} />
      <FormSwitch name="logBlocks" label="Write down who is blocked" disabled={disabled} />
      <FormNumber name="logDays" label="Days a finished block is kept" hint="From 1 to 365." disabled={disabled} />
      <FormNumber name="alertAfter" label="Refusals in an hour before the team hears" hint="Only for rules that notify the team. The alert is an event that the alert rules in Logs can send on." disabled={disabled} />
    </Section>
  );
}

function StatusPageForm({ initial, disabled, onSaved }: SectionProps<StatusPageSettings>) {
  const form = useSection('status-page', statusPageSettingsSchema, initial, onSaved);
  return (
    <Section title="Status page" form={form} disabled={disabled}>
      <FormText name="title" label="Title" hint="The heading of the page your customers open." disabled={disabled} />
      <FormText name="intro" label="Introduction" hint="A line or two under the title. Leave it empty for none." multiline minRows={2} disabled={disabled} />
      <FormSwitch name="acceptReports" label="Visitors can report a problem" disabled={disabled} />
      <FormSwitch name="acceptSubscribers" label="Visitors can ask for emails about incidents and planned work" disabled={disabled} />
    </Section>
  );
}

const UNITS = [{ value: 'm', label: 'Minutes' }, { value: 'h', label: 'Hours' }, { value: 'd', label: 'Days' }];

/** "7d" as 7 days; anything unreadable as the default, a week. */
export function parseExpiry(raw: string | null): { value: number; unit: string } {
  const m = /^(\d+)\s*([mhd])$/i.exec((raw ?? '').trim());
  return m ? { value: Number(m[1]), unit: m[2]!.toLowerCase() } : { value: 7, unit: 'd' };
}

function AuthForm({ initial, disabled, onSaved }: SectionProps<AuthSettings>) {
  const form = useSection('authentication', authSettingsSchema, { jwtNoExpiry: initial.jwtNoExpiry, ...parseExpiry(initial.jwtExpiresIn) }, onSaved, (checked) => {
    const { jwtNoExpiry, value, unit } = checked as { jwtNoExpiry: boolean; value?: number; unit: string };
    return { jwtNoExpiry, jwtExpiresIn: jwtNoExpiry ? null : `${value}${unit}` };
  });
  const unused = disabled || form.watch('jwtNoExpiry');
  return (
    <Section title="Sign-in tokens" form={form} disabled={disabled}>
      <FormSwitch
        name="jwtNoExpiry" disabled={disabled}
        label={<Box><Typography variant="body2" sx={{ fontWeight: 600 }}>Tokens never expire</Typography><Typography variant="caption" color="text.secondary">Not recommended for production.</Typography></Box>}
      />
      <Stack direction="row" spacing={1}>
        <FormNumber name="value" label="Duration" disabled={unused} sx={{ maxWidth: 160 }} />
        <FormSelect name="unit" label="Unit" options={UNITS} disabled={unused} sx={{ maxWidth: 160 }} />
      </Stack>
      <Typography variant="caption" color="text.secondary">How long a sign-in lasts before the person signs in again, on every portal: 15 minutes to 400 days. It also counts for people who are signed in now. Until somebody saves it here, a sign-in lasts 30 days at most and ends after a day without use. The phone apps ask again after 12 hours at the latest.</Typography>
    </Section>
  );
}

function DeletionForm({ initial, disabled, onSaved }: SectionProps<DeletionSettings>) {
  const form = useSection('deletions', deletionSettingsSchema, { ...initial, places: initial.places.join('\n') }, onSaved);
  return (
    <Section title="Account deletions" form={form} disabled={disabled}>
      <FormNumber
        name="retentionDays" label="Days before an account is deleted" hint="From 1 to 365. Requests already waiting keep their date." disabled={disabled}
        slotProps={{ htmlInput: { min: 1, max: 365 } }}
      />
      <FormText
        name="places" label="Where customers are kept" multiline minRows={3} disabled={disabled}
        hint="One per line, such as the shop, the newsletter or the CRM. Each is ticked once the person is gone from it."
      />
      <FormSwitch name="autoComplete" label="Close a request by itself when its day has come and every place is ticked" disabled={disabled} />
      <FormText name="pageTitle" label="Title of the public page" hint="The page where customers ask themselves; Account deletions puts it online." disabled={disabled} />
      <FormText name="pageIntro" label="Introduction of the public page" hint="What is deleted and what you have to keep, and why. Leave it empty for none." multiline minRows={3} disabled={disabled} />
    </Section>
  );
}

function ItForm({ initial, disabled, onSaved }: SectionProps<ItSettings>) {
  const form = useSection('it', itSettingsSchema, { ...initial, tell: initial.tell.join('\n') }, onSaved);
  return (
    <Section title="IT reminders" form={form} disabled={disabled}>
      <FormNumber name="warnDays" label="Days before something ends" hint="From 1 to 180. A warranty, licence, domain, certificate or cloud resource shows on the IT desk from then on." disabled={disabled} />
      <FormText name="tell" label="Who gets the emails" hint="Email addresses, one per line: reminders and new requests. Empty: every owner and admin. The owner of a licence always gets its reminder." multiline minRows={3} disabled={disabled} />
    </Section>
  );
}

function ReleaseForm({ initial, disabled, onSaved }: SectionProps<ReleaseSettings>) {
  const form = useSection('releases', releaseSettingsSchema, { ...initial, recipients: initial.recipients.join('\n') }, onSaved);
  return (
    <Section title="Release notes" form={form} disabled={disabled}>
      <FormText name="recipients" label="Who gets the notes" hint="Email addresses, one per line. You can still change them for each release." multiline minRows={3} disabled={disabled} />
      <FormSwitch name="auto" label="Send the notes by themselves when the build server reports a release for production" disabled={disabled} />
    </Section>
  );
}

function SignInForm({ initial, disabled, onSaved }: SectionProps<SignInSettings>) {
  const form = useSection('sign-ins', signInSettingsSchema, initial, onSaved);
  return (
    <Section title="Sign-ins" form={form} disabled={disabled}>
      <FormNumber name="keepDays" label="Days a sign-in is kept" hint="From 7 to 730. Older ones are deleted every day." disabled={disabled} />
      <FormNumber name="logDays" label="Days the access log is kept" hint="From 30 to 1825: who opened the sign-in log, and when." disabled={disabled} />
      <FormNumber name="exceptionHours" label="Hours an exception counts" hint="From 1 to 720, from the moment it is approved." disabled={disabled} />
    </Section>
  );
}

const FREQUENCIES = [{ value: 'daily', label: 'Daily' }, { value: 'weekly', label: 'Weekly' }];
const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'].map((label, i) => ({ value: String(i), label }));

function BackupForm({ initial, disabled, onSaved }: SectionProps<BackupSettings>) {
  const form = useSection('backups', backupSettingsSchema, { ...initial, weekday: String(initial.weekday) }, onSaved);
  return (
    <Section title="Backup schedule" form={form} disabled={disabled}>
      <FormSwitch name="enabled" label="Scheduled backups on" disabled={disabled} />
      <Stack direction="row" spacing={1}>
        <FormSelect name="frequency" label="How often" options={FREQUENCIES} disabled={disabled} />
        {form.watch('frequency') === 'weekly' && <FormSelect name="weekday" label="Day" options={WEEKDAYS} disabled={disabled} />}
      </Stack>
      <FormText name="timeOfDay" label="Time" hint="24-hour time, such as 03:00." disabled={disabled} />
      <FormText name="utcOffset" label="UTC offset" hint="The organization’s offset, such as +05:30: 03:00 there is the time used." disabled={disabled} />
      <FormText name="keepLast" label="Keep" hint="How many scheduled backups to keep, from 1 to 90." disabled={disabled} />
    </Section>
  );
}

/** The signed-in person's own token for reading any table of this portal as JSON. */
export function TableApi() {
  const { org, definition } = usePortal();
  const info = useApi<TokenInfo>(tokenPath(org.slug));
  const [fresh, setFresh] = useState<string | null>(null);
  const [error, setError] = useState('');
  if (info.loading && !info.data) return <Loading />;
  if (info.error && !info.data) return <Problem error={info.error} retry={info.reload} />;
  const t = info.data!;
  const run = async (action: () => Promise<TokenInfo>) => {
    setError('');
    try {
      const r = await action();
      setFresh(r.token ?? null);
    } catch (e) {
      setError(message(e));
    }
    info.reload();
  };
  const sample = `${tableUrl(org.slug, definition.modules[0]?.id ?? 'issues')}?token=${fresh ?? '<your token>'}&page=1&pageSize=25`;
  return (
    <Card title="Table API">
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary">
          A personal token for reading this portal&apos;s tables as JSON. It acts as you, so it reads only what you can already see; rotating or revoking it retires every URL built from it at once.
        </Typography>
        <Alert severity="warning">Anyone with the token can read what you can. Keep it out of shared documents and public code.</Alert>
        {fresh && <Alert severity="success">Copy your token now: it is shown only this once.</Alert>}
        <Typography data-testid="table-api-token" variant="body2" sx={{ fontFamily: 'monospace', wordBreak: 'break-all', p: 1.5, borderRadius: 1, bgcolor: 'action.hover' }}>
          {fresh ?? (t.hasToken ? 'A token is active. It was shown once, when it was made.' : 'No token yet.')}
        </Typography>
        {t.createdAt && (
          <Typography variant="caption" color="text.secondary">
            Issued {formatDateTime(t.createdAt)} · {t.lastUsedAt ? `last used ${formatDateTime(t.lastUsedAt)}` : 'never used'}
          </Typography>
        )}
        <Typography variant="caption" sx={{ fontFamily: 'monospace', wordBreak: 'break-all' }}>{sample}</Typography>
        {error && <Alert severity="error">{error}</Alert>}
        <Stack direction="row" spacing={1}>
          <Button variant="contained" color="inherit" onClick={() => void run(() => rotateToken(org.slug))}>{t.hasToken ? 'Rotate token' : 'Generate token'}</Button>
          {fresh && <Button color="inherit" onClick={() => void navigator.clipboard?.writeText(fresh)}>Copy</Button>}
          <Button color="error" disabled={!t.hasToken} onClick={() => void run(() => revokeToken(org.slug))}>Revoke</Button>
        </Stack>
      </Stack>
    </Card>
  );
}
