/**
 * The email compose window (Gmail style, not modal): To with its status badge, the connection, a subject that starts
 * as "Regarding <name>", and the body as a saved template (placeholders filled from the lead, rendered 500 ms after a
 * change, previewed in a sandboxed frame), simple text or rich text. Sending queues the email and logs it.
 */
import {
  EmailStatusBadge, errorMessage, FloatingWindow, Form, FormAutocomplete, FormField, FormFile, FormSelect, FormSubmit, FormText, HtmlPreview, Loading, notifySuccess, Problem, RichTextEditor,
  useApi, usePortal, useSchemaForm, type FileValue,
} from '@dashapp/platform-ui';
import AutoAwesomeOutlined from '@mui/icons-material/AutoAwesomeOutlined';
import EmailOutlined from '@mui/icons-material/EmailOutlined';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { composeSchema } from '../../schemas.ts';
import { ColdEmails } from './ColdEmails.tsx';
import { composePath, idsOf, renderEmail, seedValue, sendEmail, sendersPath, textToHtml, type ComposeOptions, type EmailMode, type EmailSenders, type Rendered } from './api.ts';

/** `subject` / `body` start the window as simple text with that draft (an Ask AI email proposal). */
export type ComposeTarget = { leadId: string; leadName: string; to: string; contactName?: string; subject?: string; body?: string };

export function ComposeWindow({ target, onClose, onSent }: Readonly<{ target: ComposeTarget; onClose: () => void; onSent: () => void }>) {
  const { org } = usePortal();
  const options = useApi<ComposeOptions>(composePath(org.slug, target.leadId));
  const senders = useApi<EmailSenders>(sendersPath(org.slug));
  const form = useSchemaForm(composeSchema, {
    defaultValues: {
      provider: 'default',
      to: target.to,
      cc: '',
      files: [] as FileValue[],
      subject: target.subject ?? `Regarding ${target.leadName}`,
      mode: (target.body === undefined ? 'template' : 'text') as EmailMode,
      template: '',
      values: {} as Record<string, string>,
      text: target.body ?? '',
      rich: '',
    },
    onSubmit: async ({ to, cc, files, provider, subject, mode, template: picked, values, text, rich }) => {
      const r = await sendEmail(org.slug, target.leadId, {
        to, cc, files: idsOf(files), contactName: target.contactName, mode, subject, provider, draft,
        ...(mode === 'template' ? { template: picked, values, body: '' } : { body: mode === 'text' ? text : rich }),
      });
      notifySuccess(r.message || 'Email queued.');
      onSent();
      onClose();
    },
  });
  const [rendered, setRendered] = useState<Rendered | null>(null);
  const [rendering, setRendering] = useState(false);
  const [writing, setWriting] = useState(false);
  const [draft, setDraft] = useState<string>();

  const opts = options.data;
  const others = (senders.data?.senders ?? []).filter((s) => !s.isDefault);
  const { to, mode, template: templateId, values, text } = form.watch();
  const typed = JSON.stringify(values);
  const template = opts?.templates.find((t) => t.id === templateId);

  const pickTemplate = (id: string) => {
    const o = opts!;
    const t = o.templates.find((x) => x.id === id)!;
    form.setValue('values', Object.fromEntries(t.placeholders.map((k) => [k, seedValue(k, o.variables, t.samples)])));
    setRendered(null);
  };

  useEffect(() => {
    if (mode !== 'template' || !templateId) return undefined;
    const c = new AbortController();
    const timer = setTimeout(() => {
      setRendering(true);
      renderEmail(org.slug, target.leadId, templateId, JSON.parse(typed) as Record<string, string>, c.signal)
        .then((r) => setRendered(r))
        .catch((e: unknown) => { if (!c.signal.aborted) setRendered({ subject: '', html: '', errors: [errorMessage(e)], attachments: [] }); })
        .finally(() => { if (!c.signal.aborted) setRendering(false); });
    }, 500);
    return () => { clearTimeout(timer); c.abort(); };
  }, [mode, templateId, typed, org.slug, target.leadId]);

  return (
    <FloatingWindow title={`Email · ${target.leadName}`} icon={<EmailOutlined fontSize="small" />} onClose={onClose} width={560} height={680}>
      {options.loading && !opts && <Loading />}
      {options.error && !opts && <Problem error={options.error} retry={options.reload} />}
      {opts && (
        <Form form={form} spacing={1.5} sx={{ p: 1.5 }}>
          <FormSelect
            name="provider"
            label="Send through"
            disabled={opts.providers.length === 0}
            hint={opts.providers.length === 0 ? 'No active providers' : undefined}
            options={[
              ...opts.providers.map((p) => ({ value: p.id, label: p.isDefault ? `${p.name} · default` : p.name })),
              ...others.map((s) => ({ value: s.id, label: s.account && s.account !== s.name ? `${s.name} (${s.account})` : s.name })),
            ]}
          />
          <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
            <FormAutocomplete name="to" label="To (email)" freeSolo options={opts.to.map((address) => ({ value: address, label: address }))} />
            <EmailStatusBadge email={to.trim() || null} />
          </Stack>
          <FormText name="cc" label="Copy to (optional)" />
          <FormText name="subject" label="Subject" />
          <Button size="small" color="inherit" startIcon={<AutoAwesomeOutlined fontSize="small" />} onClick={() => setWriting(true)} sx={{ alignSelf: 'flex-start' }}>Write versions with AI</Button>
          <ToggleButtonGroup exclusive size="small" value={mode} onChange={(_, v: EmailMode | null) => v && form.setValue('mode', v)} aria-label="Email content type">
            <ToggleButton value="template">Template</ToggleButton>
            <ToggleButton value="text">Simple Text</ToggleButton>
            <ToggleButton value="rich">Rich Text</ToggleButton>
          </ToggleButtonGroup>

          {mode === 'template' && (
            <Stack spacing={1.5}>
              {opts.templates.length === 0 ? (
                <Alert severity="info">No active templates — create one under Email Templates.</Alert>
              ) : (
                <FormSelect name="template" label="Template" onChange={pickTemplate} hint={templateId ? undefined : 'Pick a saved template.'} options={opts.templates.map((t) => ({ value: t.id, label: t.name || 'Untitled template' }))} />
              )}
              {template && template.placeholders.length > 0 && (
                <Stack spacing={1}>
                  <Typography variant="subtitle2">Variable values (auto-filled from this lead — edit if needed)</Typography>
                  <FormField<Record<string, string>> name="values">
                    {({ value, onChange }) => template.placeholders.map((k) => <TextField key={k} size="small" label={k} value={value[k]} onChange={(e) => onChange({ ...value, [k]: e.target.value })} />)}
                  </FormField>
                </Stack>
              )}
              {template && template.attachments > 0 && (
                <Typography variant="body2" color="text.secondary">{template.attachments} attachment{template.attachments === 1 ? '' : 's'} will be sent.</Typography>
              )}
              {templateId && (
                <HtmlPreview title="Preview" html={rendered?.html ?? ''} loading={rendering && !rendered} error={rendered && rendered.errors.length && !rendered.html ? rendered.errors.join(' ') : null} height={320} />
              )}
            </Stack>
          )}
          {mode === 'text' && (
            <FormText name="text" label="Message" multiline minRows={8} hint={text ? `Sent as: ${textToHtml(text).length} characters of HTML` : undefined} />
          )}
          {mode === 'rich' && (
            <FormField<string> name="rich">
              {({ value, onChange, error }) => <RichTextEditor label="Message" value={value} onChange={onChange} minHeight={200} error={Boolean(error)} helperText={error} />}
            </FormField>
          )}
          <FormFile name="files" label="Files" multiple maxSizeMb={7} />
          <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
            <Button onClick={onClose} disabled={form.busy}>Cancel</Button>
            <FormSubmit color="primary" busyLabel="Sending…">Send email</FormSubmit>
          </Stack>
        </Form>
      )}
      {writing && (
        <ColdEmails
          leadId={target.leadId} leadName={target.leadName} onClose={() => setWriting(false)}
          onUse={(version) => {
            form.setValue('mode', 'text');
            form.setValue('subject', version.subject);
            form.setValue('text', version.body);
            setDraft(version.id);
            setWriting(false);
          }}
        />
      )}
    </FloatingWindow>
  );
}
