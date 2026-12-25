/**
 * The WhatsApp tab: the chat with one lead, what they wrote and what the team sent, oldest first, refreshed live. WhatsApp's
 * own rules show on the page: free text only within 24 hours of the lead's last message (the banner says until when),
 * otherwise an approved template with its values; a number that wrote STOP, or a lead who asked not to be contacted,
 * cannot be written to.
 */
import {
  Card, Empty, errorMessage, Form, FormFile, formatDateTime, FormSelect, FormSubmit, FormText, Loading, notifySuccess, Problem, StatusChip, useApi, useOrgStream, usePortal, useSchemaForm, type FileValue, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { whatsappSchema } from '../../schemas.ts';
import { AiWrite } from '../../shared/AiWrite.tsx';
import { sendWhatsapp, whatsappPath, type WaMessage, type WaNumber, type WaThread } from './api.ts';

const STATUS: Record<string, { label: string; tone: Tone }> = {
  queued: { label: 'Queued', tone: 'neutral' }, sent: { label: 'Sent', tone: 'info' }, delivered: { label: 'Delivered', tone: 'good' },
  read: { label: 'Read', tone: 'good' }, failed: { label: 'Failed', tone: 'bad' }, skipped: { label: 'Skipped', tone: 'warn' }, draft: { label: 'Draft', tone: 'neutral' },
};

/** A picture, a voice message or a video is seen here; anything else opens. The address of a file ends with its name. */
function Media({ url, type }: Readonly<{ url: string; type: string }>) {
  const name = url.replace(/[?#].*$/, '');
  const is = (kind: string, ends: RegExp) => type.startsWith(kind) || ends.test(name);
  if (is('audio', /\.(mp3|ogg|oga|m4a|aac|amr|wav)$/i)) return <Box component="audio" controls src={url} aria-label="Voice message" sx={{ display: 'block', maxWidth: '100%', my: 0.5 }} />;
  if (is('video', /\.(mp4|webm|3gp|mov)$/i)) return <Box component="video" controls src={url} aria-label="Video" sx={{ display: 'block', maxWidth: '100%', maxHeight: 280, borderRadius: 1, my: 0.5 }} />;
  const picture = is('image', /\.(png|jpe?g|webp|gif)$/i);
  return (
    <Link href={url} target="_blank" rel="noreferrer" color="inherit" variant="body2">
      {picture ? <Box component="img" src={url} alt="Open the picture" loading="lazy" sx={{ display: 'block', maxWidth: '100%', maxHeight: 280, borderRadius: 1, my: 0.5 }} /> : 'Open the file'}
    </Link>
  );
}

function Bubble({ m }: Readonly<{ m: WaMessage }>) {
  const mine = m.direction === 'OUT';
  const state = m.status ? (STATUS[m.status] ?? { label: m.status, tone: 'neutral' as Tone }) : null;
  return (
    <Box sx={{ alignSelf: mine ? 'flex-end' : 'flex-start', maxWidth: { xs: '92%', md: '70%' }, bgcolor: mine ? 'primary.main' : 'action.hover', color: mine ? 'primary.contrastText' : 'text.primary', borderRadius: 2, px: 1.5, py: 1 }}>
      {m.template && <Typography variant="caption" sx={{ display: 'block', opacity: 0.85 }}>Template {m.template}</Typography>}
      {m.text && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{m.text}</Typography>}
      {m.mediaUrl && <Media url={m.mediaUrl} type={m.mediaType ?? ''} />}
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', mt: 0.5 }}>
        <Typography variant="caption" sx={{ opacity: 0.85 }}>{mine ? `${m.by || 'Team'} · ` : ''}{formatDateTime(m.at)}</Typography>
        {state && <StatusChip label={state.label} tone={state.tone} />}
      </Stack>
      {m.error && <Typography variant="caption" sx={{ display: 'block' }}>{m.error}</Typography>}
    </Box>
  );
}

/** What the page says about writing to this number now. */
function Rule({ number, doNotContact }: Readonly<{ number: WaNumber | undefined; doNotContact: boolean }>) {
  if (doNotContact) return <Alert severity="error">This lead asked not to be contacted.</Alert>;
  if (!number) return <Alert severity="warning">This lead has no phone or WhatsApp number. Add one under Contacts.</Alert>;
  if (number.optedOut) return <Alert severity="error">This person wrote STOP. Nothing can be sent until they write START.</Alert>;
  if (number.windowOpen) return <Alert severity="info">You can write freely until {formatDateTime(number.closesAt ?? '')}. After that only an approved template can start the talk again.</Alert>;
  return <Alert severity="warning">This person has not written in the last 24 hours, so WhatsApp only takes an approved template.</Alert>;
}

function Composer({ lead, data, onSent }: Readonly<{ lead: string; data: WaThread; onSent: () => void }>) {
  const { org } = usePortal();
  const first = data.numbers[0];
  const form = useSchemaForm(whatsappSchema, {
    defaultValues: { to: first?.number ?? '', mode: first?.windowOpen ? 'text' : 'template', text: '', template: '', variables: '', mediaUrl: '', file: [] as FileValue[] },
    onSubmit: async (typed) => {
      const known = data.templates.find((t) => t.name === typed.template);
      const variables = typed.variables.split('\n').map((v) => v.trim()).filter(Boolean);
      await sendWhatsapp(org.slug, lead, { to: typed.to, mode: typed.mode as 'text' | 'template', text: typed.text, template: typed.template, language: known?.language ?? '', variables, mediaUrl: typed.mediaUrl, file: typed.file[0]?.id ?? '' });
      notifySuccess('The message is on its way.');
      form.reset({ ...form.getValues(), text: '', variables: '', mediaUrl: '', file: [] });
      onSent();
    },
  });
  const chosen = data.numbers.find((n) => n.number === form.watch('to'));
  const mode = form.watch('mode');
  const asked = data.templates.find((t) => t.name === form.watch('template'));
  const blocked = data.doNotContact || !chosen || chosen.optedOut;
  const approved = data.templates.filter((t) => t.status === 'approved');
  return (
    <Stack spacing={1.5}>
      <Rule number={chosen} doNotContact={data.doNotContact} />
      <Form form={form} label="Write a WhatsApp message" spacing={1.5}>
        <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } }}>
          <FormSelect name="to" label="To" options={data.numbers.map((n) => ({ value: n.number, label: `${n.name ? `${n.name}: ` : ''}${n.number}` }))} disabled={blocked && data.numbers.length < 2} />
          <FormSelect name="mode" label="Send" options={[{ value: 'text', label: 'Text' }, { value: 'template', label: 'Approved template' }]} />
        </Box>
        {mode === 'text'
          ? (
            <>
              <AiWrite lead={lead} channel="whatsapp" talking={data.messages.length > 0} disabled={blocked} onText={(text) => form.setValue('text', text.slice(0, 1000), { shouldValidate: true })} />
              <FormText name="text" label="Message" multiline minRows={3} disabled={blocked} hint={chosen?.windowOpen ? undefined : 'The 24-hour window is closed: use a template.'} />
            </>
          )
          : (
            <>
              {approved.length > 0
                ? <FormSelect name="template" label="Template" options={approved.map((t) => ({ value: t.name, label: `${t.name} (${t.language})` }))} disabled={blocked} />
                : <FormText name="template" label="Template name" hint="No templates were read from your WhatsApp connection yet. Type the approved name exactly." disabled={blocked} />}
              {asked && <Typography variant="body2" color="text.secondary" sx={{ whiteSpace: 'pre-wrap' }}>{asked.body}</Typography>}
              <FormText name="variables" label="Values" multiline minRows={2} disabled={blocked} hint={asked ? `${asked.variables} value${asked.variables === 1 ? '' : 's'}, one per line, in order.` : 'One value per line, in the order of the placeholders.'} />
            </>
          )}
        {!blocked && <FormFile name="file" label="File" maxSizeMb={7} hint="A picture or document that goes with the message." />}
        <FormText name="mediaUrl" label="Or a link to a file (optional)" hint="A picture, video or document: a full https:// link." disabled={blocked || form.watch('file').length > 0} />
        <Box><FormSubmit disabled={blocked}>Send on WhatsApp</FormSubmit></Box>
      </Form>
    </Stack>
  );
}

export function WhatsAppTab({ leadId }: Readonly<{ leadId: string }>) {
  const { org } = usePortal();
  const thread = useApi<WaThread>(whatsappPath(org.slug, leadId));
  const reload = thread.reload;
  useOrgStream({ 'crm.whatsapp': (d) => { if ((d as { lead?: string } | null)?.lead === leadId) reload(); } }, { onResync: reload });
  if (thread.loading && !thread.data) return <Loading />;
  if (thread.error && !thread.data) return <Problem error={thread.error} retry={thread.reload} />;
  const data = thread.data!;
  return (
    <Stack spacing={2}>
      <Card title="Chat" action={<Button size="small" color="inherit" onClick={reload}>Refresh</Button>}>
        {thread.error && <Alert severity="warning" sx={{ mb: 1 }}>{errorMessage(thread.error)}</Alert>}
        {data.messages.length === 0
          ? <Empty>No messages yet. When this person writes to your WhatsApp number, it shows here.</Empty>
          : <Stack spacing={1} sx={{ maxHeight: 480, overflowY: 'auto' }} role="log" aria-label="WhatsApp messages">{data.messages.map((m) => <Bubble key={m.id} m={m} />)}</Stack>}
      </Card>
      <Card title="Write a message"><Composer key={data.numbers.map((n) => n.tail).join()} lead={leadId} data={data} onSent={reload} /></Card>
    </Stack>
  );
}
