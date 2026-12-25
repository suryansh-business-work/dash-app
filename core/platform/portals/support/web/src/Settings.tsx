/**
 * Support settings: first-reply and resolve times by priority, the reopen window and the time zone it is counted in, what
 * customers get (WhatsApp updates, the public help page, the AI check of callback reasons), the Report a Problem form (categories, prompt, minimum length, screenshots) and the rules for learnings. Everyone
 * sees them; owners and admins change them.
 */
import {
  Card, check, CodeBlock, Form, FormAutocomplete, FormCheckboxes, FormField, FormNumber, FormSubmit, FormSwitch, FormText, SectionHeader, StaffPicker, useApi, useFormField, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormHelperText from '@mui/material/FormHelperText';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { saveSettings, settingsPath, type ChatDay, type SupportSettings } from './api.ts';
import { Loading, PRIORITIES, Problem } from './common.tsx';
import { settingsSchema, VIDEO_FORMATS } from './schemas.ts';

type Row = { key?: string; label: string; active: boolean };

const CUSTOMER_SWITCHES: Array<[string, string, string]> = [
  ['customerWhatsapp', 'Also tell customers by WhatsApp', 'Ticket updates go to their phone number as well as their email. WhatsApp is connected in Integrations.'],
  ['publicHelp', 'Public help page', 'Anyone can read the FAQs and published articles, ask a question, report a problem or ask for a call.'],
  ['callbackAiCheck', 'AI checks callback reasons', 'When a reason on the help page is unclear, the customer is asked to say more.'],
];
/** What the help page can also offer. */
const EXTRAS: Array<[string, string, string]> = [
  ['chat', 'Live chat', 'Visitors chat with the team on the help page, and on your own website with the chat button.'],
  ['tickets', 'My tickets', 'Customers get a personal link to read and answer their tickets. Emails about a ticket carry one too.'],
  ['sos', 'Urgent help', 'Someone in trouble sends an alert with their place. It rings on every open Support page until a colleague takes it.'],
  ['learnings', 'Learning videos', 'Published videos for everyone or for customers can be watched on the help page. Your partners get a link to them too.'],
  ['sum', 'A small sum on the forms', 'Against robots: "How much is 3 plus 4?" is asked before a question, a problem report or a call request is sent.'],
];
const SWITCHES: Array<[string, string]> = [
  ['learningThumbnail', 'A thumbnail is required'],
  ['learningDescription', 'A description is required'],
  ['learningVertical', 'Videos must be vertical'],
  ['learningComments', 'Comments'],
  ['learningShare', 'Sharing'],
  ['learningDownload', 'Downloads'],
  ['learningSave', 'Saving'],
  ['learningRating', 'Helpful / not helpful'],
  ['learningInsights', 'Insights'],
];

/** The settings as the form holds them. */
export function valuesOf({ learning: l, problem: p, ...s }: SupportSettings) {
  return {
    slaUrgentHours: String(s.sla.urgent),
    slaHighHours: String(s.sla.high),
    slaMediumHours: String(s.sla.medium),
    slaLowHours: String(s.sla.low),
    resolveUrgentHours: String(s.promises.urgent),
    resolveHighHours: String(s.promises.high),
    resolveMediumHours: String(s.promises.medium),
    resolveLowHours: String(s.promises.low),
    slaOff: s.promises.off,
    slaWarnings: s.promises.warnings,
    slaEscalate: s.promises.escalate,
    reopenDays: String(s.reopenDays),
    utcOffsetMinutes: String(s.utcOffsetMinutes),
    customerWhatsapp: s.customerWhatsapp,
    publicHelp: s.publicHelp,
    callbackAiCheck: s.callbackAiCheck,
    helpExtras: s.helpExtras,
    chatWelcome: s.chatWelcome,
    chatAi: s.chatAi,
    chatAgents: s.chatAgents,
    chatAiAfter: String(s.chatAiAfter),
    chatIdleMinutes: String(s.chatIdleMinutes),
    chatTranscript: s.chatTranscript,
    chatHoursOn: s.chatHours.on,
    chatZone: s.chatHours.zone,
    chatDays: s.chatHours.days,
    chatOffline: s.chatHours.offline,
    problemCategories: p.categories.map(({ key, label, active }): Row => ({ key, label, active })),
    problemQuestion: p.question,
    problemHint: p.hint,
    problemMinLength: String(p.minLength),
    problemScreenshots: p.screenshots,
    problemMaxScreenshots: String(p.maxScreenshots),
    learningMaxVideoMb: String(l.maxVideoMb),
    learningFormats: l.formats,
    learningMinSeconds: String(l.minSeconds),
    learningMaxSeconds: String(l.maxSeconds),
    learningThumbnail: l.thumbnail,
    learningDescription: l.description,
    learningVertical: l.vertical,
    learningComments: l.comments,
    learningShare: l.share,
    learningDownload: l.download,
    learningSave: l.save,
    learningRating: l.rating,
    learningInsights: l.insights,
  };
}

/** The line an organization puts on its own website to get the chat button (web/public/chat.js). */
export const chatTag = (origin: string, org: string) => `<script defer src="${origin}/chat.js" data-org="${org}"></script>`;

const inOrder = (order: readonly string[], picked: readonly string[]) => order.filter((one) => picked.includes(one));

/** The problem form's categories: their words, and which ones people can pick. */
function Categories({ disabled }: Readonly<{ disabled: boolean }>) {
  const { value: rows, onChange, error } = useFormField<Row[]>('problemCategories');
  const set = (at: number, part: Partial<Row>) => onChange(rows.map((row, i) => (i === at ? { ...row, ...part } : row)));
  return (
    <>
      <Typography variant="subtitle2">Categories</Typography>
      {rows.map((c, i) => (
        <Stack key={c.key ?? `new-${i}`} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <TextField label={`Category ${i + 1}`} size="small" value={c.label} onChange={(e) => set(i, { label: e.target.value })} disabled={disabled} sx={{ flex: 1 }} />
          <FormControlLabel control={<Switch checked={c.active} onChange={(e) => set(i, { active: e.target.checked })} disabled={disabled} />} label="Shown" />
          {!disabled && <Button size="small" color="inherit" onClick={() => onChange(rows.filter((_, j) => j !== i))}>Remove</Button>}
        </Stack>
      ))}
      {error && <FormHelperText error>{error}</FormHelperText>}
      {!disabled && <Box><Button size="small" onClick={() => onChange([...rows, { label: '', active: true }])}>Add category</Button></Box>}
    </>
  );
}

/** The usual ones first, then every time zone the browser knows. */
const ZONES = ['Asia/Kolkata', 'Asia/Dubai', 'Asia/Singapore', 'Europe/London', 'America/New_York', 'UTC', ...Intl.supportedValuesOf('timeZone')];
const zones = (saved: string) => [...new Set([saved, ...ZONES])].map((zone) => ({ value: zone, label: zone }));
const WEEK = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];

/** The colleagues new chats go to. */
function ChatAgents({ disabled }: Readonly<{ disabled: boolean }>) {
  const { value: emails, onChange, error } = useFormField<string[]>('chatAgents');
  return (
    <Stack spacing={1}>
      <Typography variant="subtitle2">Who takes chats</Typography>
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', rowGap: 1 }}>
        {emails.map((email) => <Chip key={email} label={email} size="small" onDelete={disabled ? undefined : () => onChange(emails.filter((one) => one !== email))} />)}
      </Stack>
      <StaffPicker
        label="Add a colleague"
        value={null}
        disabled={disabled}
        onChange={(member) => member && !emails.includes(member.email) && onChange([...emails, member.email])}
        error={Boolean(error)}
        helperText={error ?? 'A new chat goes to one with Support open first, then to the one with the fewest chats. With nobody here, a chat waits for anyone.'}
      />
    </Stack>
  );
}

/** The week of live chat: which days are open, from when to when. */
function ChatDays({ disabled }: Readonly<{ disabled: boolean }>) {
  const { value: days, onChange, error } = useFormField<ChatDay[]>('chatDays');
  const set = (at: number, part: Partial<ChatDay>) => onChange(days.map((day, i) => (i === at ? { ...day, ...part } : day)));
  return (
    <Stack spacing={1}>
      {days.map((day, i) => (
        <Stack key={WEEK[i]} direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
          <FormControlLabel sx={{ width: 140 }} label={WEEK[i]} control={<Checkbox checked={day.open} disabled={disabled} onChange={(e) => set(i, { open: e.target.checked })} />} />
          {(['from', 'to'] as const).map((end) => (
            <TextField key={end} type="time" size="small" label={`${WEEK[i]} ${end}`} value={day[end]} disabled={disabled || !day.open} onChange={(e) => set(i, { [end]: e.target.value })} slotProps={{ inputLabel: { shrink: true } }} />
          ))}
        </Stack>
      ))}
      <FormHelperText error={Boolean(error)}>{error ?? 'An end before the start is on the next day. The same start and end is all day.'}</FormHelperText>
    </Stack>
  );
}

export function Settings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const loaded = useApi<SupportSettings>(settingsPath(org.slug));
  if (!loaded.data) return loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />;
  return <SettingsForm title={title} settings={loaded.data} />;
}

function SettingsForm({ title, settings }: Readonly<{ title: string; settings: SupportSettings }>) {
  const { org } = usePortal();
  const [saved, setSaved] = useState(false);
  const form = useSchemaForm(settingsSchema, {
    defaultValues: valuesOf(settings),
    onSubmit: async ({ problemCategories, helpExtras, learningFormats, ...values }) => {
      form.reset(valuesOf(await saveSettings(org.slug, {
        ...values,
        helpExtras: inOrder(EXTRAS.map(([key]) => key), helpExtras),
        learningFormats: inOrder(VIDEO_FORMATS, learningFormats),
        problemCategories: problemCategories.map((category, sortOrder) => ({ ...category, sortOrder })),
      })));
      setSaved(true);
    },
  });
  const readOnly = !settings.canEdit;
  const [publicHelp, helpExtras, hoursOn] = form.watch(['publicHelp', 'helpExtras', 'chatHoursOn']);
  const num = (name: string, label: string, hint?: string) => <FormNumber name={name} label={label} hint={hint} size="small" disabled={readOnly} />;

  return (
    <Form form={form}>
      <SectionHeader
        title={title}
        description="Response times, the reopen window, the Report a Problem form and the rules for learnings."
        actions={!readOnly && <FormSubmit>Save settings</FormSubmit>}
      />
      {readOnly && <Alert severity="info">Only owners and admins change these settings.</Alert>}
      {saved && !form.changed && <Alert severity="success">Settings saved.</Alert>}
      <Card title="First-reply time by priority (hours)">
        <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
          {num('slaUrgentHours', 'Urgent')}
          {num('slaHighHours', 'High')}
          {num('slaMediumHours', 'Medium')}
          {num('slaLowHours', 'Low')}
        </Box>
      </Card>
      <Card title="Time to resolve by priority (hours)">
        <Stack spacing={1.5}>
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
            {num('resolveUrgentHours', 'Resolve urgent')}
            {num('resolveHighHours', 'Resolve high')}
            {num('resolveMediumHours', 'Resolve medium')}
            {num('resolveLowHours', 'Resolve low')}
          </Box>
          <FormCheckboxes name="slaOff" label="No promise for" hint="These tickets have no time to reply and no time to resolve." options={PRIORITIES.map((p) => ({ value: p.value, label: `${p.label} tickets` }))} disabled={readOnly} />
          <FormSwitch name="slaWarnings" label="Tell the team before and after a time is missed" hint="An email at most once a day: to whoever has the ticket, or to everyone in Support when nobody has it." disabled={readOnly} />
          <FormSwitch name="slaEscalate" label="Escalate a late ticket once by itself" hint="Its priority goes one step up and whoever has it is told." disabled={readOnly} />
        </Stack>
      </Card>
      <Card title="Reopening">
        <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } }}>
          {num('reopenDays', 'Days a resolved ticket or closed chat can be reopened', 'Whole calendar days after the day it was resolved.')}
          {num('utcOffsetMinutes', 'Time zone (minutes from UTC)', 'India is 330.')}
        </Box>
      </Card>
      <Card title="Customers">
        <Stack spacing={1}>
          {CUSTOMER_SWITCHES.map(([key, label, help]) => <FormSwitch key={key} name={key} label={label} hint={help} disabled={readOnly} />)}
          {publicHelp && (
            <>
              <Typography variant="subtitle2">The help page also offers</Typography>
              <FormField<string[]> name="helpExtras">
                {({ value, onChange }) => EXTRAS.map(([key, label, help]) => (
                  <Box key={key}>
                    <FormControlLabel
                      label={label}
                      control={<Checkbox checked={value.includes(key)} disabled={readOnly} onChange={(e) => onChange(e.target.checked ? [...value, key] : value.filter((one) => one !== key))} />}
                    />
                    <FormHelperText sx={{ mt: 0 }}>{help}</FormHelperText>
                  </Box>
                ))}
              </FormField>
              <Link href={`/help/${org.slug}`} target="_blank" rel="noreferrer" variant="body2">Open the help page</Link>
            </>
          )}
        </Stack>
      </Card>
      {publicHelp && helpExtras.includes('chat') && (
        <Card title="Live chat with visitors">
          <Stack spacing={1.5}>
            <FormText name="chatWelcome" label="First line of the chat" size="small" disabled={readOnly} />
            <FormSwitch
              name="chatAi"
              label="AI answers chats first"
              hint="It answers from the FAQs and published articles, and gives the chat to the team when it cannot help or the visitor asks for a person."
              disabled={readOnly}
            />
            <ChatAgents disabled={readOnly} />
            <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } }}>
              {num('chatAiAfter', 'AI answers when nobody does (seconds)', '0 for never. It answers once, until a person is needed.')}
              {num('chatIdleMinutes', 'Close a quiet chat (minutes)', '0 for never. A visitor who waits for an answer is not closed.')}
            </Box>
            <FormSwitch name="chatTranscript" label="Email a closed chat to its visitor" hint="When they gave an email address." disabled={readOnly} />
            <FormSwitch name="chatHoursOn" label="Opening hours" hint="Outside them visitors read the offline message, and AI answers instead of people." disabled={readOnly} />
            {hoursOn && (
              <>
                <FormAutocomplete name="chatZone" label="Time zone of the hours" options={zones(settings.chatHours.zone)} disabled={readOnly} />
                <ChatDays disabled={readOnly} />
                <FormText name="chatOffline" label="Offline message" size="small" multiline minRows={2} disabled={readOnly} />
              </>
            )}
            <Box>
              <Typography variant="subtitle2">Chat button for your website</Typography>
              <Typography variant="body2" color="text.secondary">Put this line at the end of every page.</Typography>
              <CodeBlock label="Chat button code" text={chatTag(window.location.origin, org.slug)} />
            </Box>
          </Stack>
        </Card>
      )}
      <Card title="Report a Problem form">
        <Stack spacing={1.5}>
          <Categories disabled={readOnly} />
          <FormText name="problemQuestion" label="Question" size="small" disabled={readOnly} />
          <FormText name="problemHint" label="Hint under the message box" size="small" disabled={readOnly} />
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr 1fr' }, alignItems: 'center' }}>
            {num('problemMinLength', 'Fewest characters')}
            <FormSwitch name="problemScreenshots" label="Allow screenshots" disabled={readOnly} />
            {num('problemMaxScreenshots', 'Most screenshots')}
          </Box>
        </Stack>
      </Card>
      <Card title="Learnings">
        <Stack spacing={1.5}>
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', md: 'repeat(3, 1fr)' } }}>
            {num('learningMaxVideoMb', 'Largest video (MB)')}
            {num('learningMinSeconds', 'Shortest video (seconds)')}
            {num('learningMaxSeconds', 'Longest video (seconds)')}
          </Box>
          <FormCheckboxes name="learningFormats" label="Video formats" options={VIDEO_FORMATS.map((f) => ({ value: f, label: f }))} disabled={readOnly} />
          <Stack>
            {SWITCHES.map(([key, label]) => <FormSwitch key={key} name={key} label={label} disabled={readOnly} />)}
          </Stack>
        </Stack>
      </Card>
    </Form>
  );
}
