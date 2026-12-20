/**
 * WhatsApp templates: the list, an editor for each part WhatsApp knows (header, text, small footer line, buttons),
 * the sample values, the message as a phone shows it in light and dark, a test to one number, and sending it to
 * WhatsApp for approval. The status follows what WhatsApp decides.
 */
import {
  canManage, errorMessage, FormDialog, FormProblem, FormRows, FormScope, FormSelect, FormSubmit, FormText, type InferType, notifySuccess, notifyWarning, type PortalRecord,
  type RecordPage, rules, SectionHeader, StatusChip, type Tone, useApi, useConfirm, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { createRecord, detectVariables, listPath, str, updateRecord, variablesOf } from './api.ts';
import { categoryLabel, Empty, Loading, Problem } from './common.tsx';
import { onItsWay, removeRecord, sendTestMessage } from './deskApi.ts';
import { useRecords } from './records.ts';
import { whatsappTemplateSchema } from './schemas.ts';
import { type Account, accountsPath, submitTemplate } from './whatsappApi.ts';
import { buttonsOf, fillText, safeUrl, WhatsappBubble, type WaButton } from './WhatsappBubble.tsx';

const CATEGORIES = ['utility', 'marketing', 'authentication', 'service'];
const STATUS: Record<string, [string, Tone]> = { draft: ['Draft', 'neutral'], 'pending-approval': ['Waiting for approval', 'info'], approved: ['Approved', 'good'], rejected: ['Rejected', 'bad'] };
const HEADERS: Array<[string, string]> = [['none', 'None'], ['text', 'Text'], ['image', 'Image'], ['video', 'Video'], ['document', 'Document']];
const BUTTONS: Array<[WaButton['kind'], string, string]> = [['reply', 'Quick reply', ''], ['url', 'Open a website', 'Web address'], ['phone', 'Call a number', 'Phone number']];
const MEDIA = ['image', 'video', 'document'];

/** The `{{n}}` parts, in the order of their numbers. */
export const placeholders = (body: string) => detectVariables(body).sort((a, b) => Number(a) - Number(b));

/** What WhatsApp itself refuses, said before the provider does. */
const button = y.object({
  text: rules.text(25).required('Write what the button says'),
  kind: y.string<WaButton['kind']>().defined(),
  value: rules.text().when('kind', ([kind], s) => {
    if (kind === 'url') return s.test('url', 'Enter a web address that starts with https://', (v) => Boolean(safeUrl(v)));
    return kind === 'phone' ? s.matches(/^\+?[\d\s-]{8,20}$/, 'Enter the number with its country code') : s;
  }),
});
const schema = y.object({
  category: y.string().defined(), language: y.string().defined(), status: y.string().defined(),
  header: y.string().defined(),
  headerText: rules.text(60).when('header', { is: 'text', then: (s) => s.required('Write the header line') }),
  mediaUrl: y.string().trim().default('').when('header', ([header], s) => (MEDIA.includes(header) ? s.matches(/^https:\/\/\S+$/i, 'Enter the https address of the file') : s)),
  body: y.string().trim().default('').required('Write the message').max(1024, 'WhatsApp allows at most 1024 characters')
    .test('order', 'Number the parts in order: {{1}}, {{2}}, {{3}} …', (body) => placeholders(body).every((k, i) => k === String(i + 1))),
  footerNote: rules.text(60),
  buttons: y.array(button).defined().max(10),
  samples: y.mixed<Record<string, string>>().defined(),
});
type Draft = InferType<typeof schema>;
const draftOf = (t: PortalRecord): Draft => {
  const samples = Object.fromEntries(variablesOf(t.values.variables).map((v) => [v.key, v.sample ?? '']));
  return {
    category: str(t.values.category), language: str(t.values.language) || 'en', status: str(t.values.status) || 'draft',
    header: str(t.values.header) || 'none', headerText: str(t.values.headerText), mediaUrl: str(t.values.mediaUrl),
    body: str(t.values.body), footerNote: str(t.values.footerNote), buttons: buttonsOf(t.values.buttons),
    samples: samplesOf(str(t.values.body), samples),
  };
};
/** A sample for every part of the text ('' for a new one). */
const samplesOf = (body: string, samples: Record<string, string>) => Object.fromEntries(placeholders(body).map((k) => [k, samples[k] ?? '']));

function CreateDialog({ org, onClose, onCreated }: Readonly<{ org: string; onClose: () => void; onCreated: (r: PortalRecord) => void }>) {
  const form = useSchemaForm(whatsappTemplateSchema, {
    defaultValues: { name: '', category: 'utility', description: '' },
    onSubmit: async (values) => onCreated(await createRecord(org, 'templates', { ...values, channel: 'whatsapp', language: 'en', body: 'Hello {{1}}, ', variables: JSON.stringify([{ key: '1', sample: 'Asha' }]), status: 'draft', active: true })),
  });
  return (
    <FormDialog title="New WhatsApp template" submitLabel="Create" form={form} onClose={onClose}>
      <FormText name="name" label="Name" required hint="WhatsApp knows it by this name, e.g. order_update." />
      <FormSelect name="category" label="Category" options={CATEGORIES.map((value) => ({ value, label: categoryLabel(value) }))} />
      <FormText name="description" label="Description" hint="When it is sent." />
    </FormDialog>
  );
}

function TestDialog({ org, template, samples, onClose }: Readonly<{ org: string; template: PortalRecord; samples: Record<string, string>; onClose: () => void }>) {
  const form = useSchemaForm(y.object({ to: rules.text().required(), vars: y.mixed<Record<string, string>>().defined() }), {
    defaultValues: { to: '', vars: samples },
    onSubmit: async (values) => {
      const { record } = await sendTestMessage(org, template.id, values);
      const status = str(record.values.status);
      if (onItsWay(status)) notifySuccess('Test queued; see WhatsApp logs for what became of it.');
      else notifyWarning(`Not sent yet: ${str(record.values.error)}`);
      onClose();
    },
  });
  return (
    <FormDialog title="Send a test message" description="Sends the saved template to one number. WhatsApp delivers it only when the template is approved." submitLabel="Send test" busyLabel="Sending…" form={form} onClose={onClose}>
      <FormText name="to" label="WhatsApp number" type="tel" required hint="With the country code, e.g. +91 98765 43210." />
      {Object.keys(samples).map((k) => <FormText key={k} name={`vars.${k}`} label={`{{${k}}}`} />)}
    </FormDialog>
  );
}

/** Through which connection; the ones that cannot send a template say why. */
function ApprovalForm({ org, template, accounts, onClose, onSaved }: Readonly<{ org: string; template: PortalRecord; accounts: Account[]; onClose: () => void; onSaved: (r: PortalRecord) => void }>) {
  const able = accounts.filter((a) => !a.templates.writes);
  const form = useSchemaForm(y.object({ connection: y.string().defined().required('Choose a WhatsApp connection') }), {
    defaultValues: { connection: (able.find((a) => a.id === template.values.submittedTo) ?? able[0])?.id ?? '' },
    onSubmit: async ({ connection }) => {
      const sent = await submitTemplate(org, template.id, connection);
      const status = str(sent.values.status);
      if (status === 'rejected') notifyWarning('WhatsApp rejected it. The reason is written above the template.');
      else notifySuccess(status === 'approved' ? 'WhatsApp approved it.' : 'Sent for approval. The status changes here when WhatsApp decides.');
      onSaved(sent);
    },
  });
  return (
    <FormDialog
      title="Send for approval" submitLabel="Send for approval" busyLabel="Sending…" form={form} onClose={onClose} disabled={able.length === 0}
      description="WhatsApp reads the saved text with its sample values and decides, often within minutes. A text it has once cannot be changed here: another text needs another name."
    >
      {able.length ? <FormSelect name="connection" label="WhatsApp connection" options={able.map((a) => ({ value: a.id, label: `${a.name} (${a.provider})` }))} />
        : <Alert severity="info">No connection can send templates for approval.</Alert>}
      {accounts.filter((a) => a.templates.writes).map((a) => <Typography key={a.id} variant="body2" color="text.secondary">{a.name}: {a.templates.writes}</Typography>)}
    </FormDialog>
  );
}

function ApprovalDialog({ onClose, ...props }: Readonly<{ org: string; template: PortalRecord; onClose: () => void; onSaved: (r: PortalRecord) => void }>) {
  const { data, error, reload } = useApi<{ items: Account[] }>(accountsPath(props.org));
  if (error) return <Problem error={error} retry={reload} />;
  return data ? <ApprovalForm {...props} accounts={data.items} onClose={onClose} /> : <Loading />;
}

function Preview({ draft }: Readonly<{ draft: Draft }>) {
  const [mode, setMode] = useState<'light' | 'dark'>('light');
  return (
    <Stack spacing={1}>
      <Stack direction="row" sx={{ alignItems: 'center' }}>
        <Typography variant="subtitle2" sx={{ flexGrow: 1 }}>On the phone</Typography>
        <ToggleButtonGroup size="small" exclusive value={mode} onChange={(_, v: 'light' | 'dark' | null) => v && setMode(v)} aria-label="Phone colours">
          <ToggleButton value="light">Light</ToggleButton>
          <ToggleButton value="dark">Dark</ToggleButton>
        </ToggleButtonGroup>
      </Stack>
      <WhatsappBubble mode={mode} body={fillText(draft.body, draft.samples)} header={{ kind: draft.header, text: draft.headerText, url: draft.mediaUrl }} footer={draft.footerNote} buttons={draft.buttons} />
    </Stack>
  );
}

function Editor({ org, template, languages, manager, onSaved, onDeleted }: Readonly<{ org: string; template: PortalRecord; languages: Array<{ value: string; label: string }>; manager: boolean; onSaved: (r: PortalRecord) => void; onDeleted: () => void }>) {
  const confirm = useConfirm();
  const saved = draftOf(template);
  const form = useSchemaForm(schema, {
    defaultValues: saved,
    onSubmit: async ({ samples, buttons, ...v }) => onSaved(await updateRecord(org, 'templates', template, {
      ...v,
      headerText: v.header === 'image' || v.header === 'video' ? '' : v.headerText, mediaUrl: MEDIA.includes(v.header) ? v.mediaUrl : '',
      buttons: buttons.length ? JSON.stringify(buttons) : '',
      variables: JSON.stringify(Object.entries(samplesOf(v.body, samples)).map(([key, sample]) => ({ key, sample }))),
    })),
  });
  const draft = form.watch();
  const samples = samplesOf(draft.body, draft.samples);
  const [problem, setProblem] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [approving, setApproving] = useState(false);
  const note = str(template.values.approvalNote);
  const remove = async () => {
    if (!(await confirm({ title: `Delete ${str(template.values.name)}?`, message: 'It is deleted here, not at your WhatsApp provider. Provider templates deletes it there.', destructive: true, confirmLabel: 'Delete' }))) return;
    setProblem(null);
    try {
      await removeRecord(org, 'templates', template);
      onDeleted();
    } catch (e) {
      setProblem(errorMessage(e));
    }
  };
  const pick = (name: string, label: string, options: Array<[string, string]>) => <FormSelect name={name} label={label} options={options.map(([value, l]) => ({ value, label: l }))} />;
  const approved = saved.status === 'approved' && (saved.body !== draft.body || saved.footerNote !== draft.footerNote || saved.header !== draft.header);
  return (
    <FormScope value={form}>
      <Stack spacing={1.5}>
        <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
          <Typography variant="h2" component="h2" sx={{ flexGrow: 1 }}>{str(template.values.name)}</Typography>
          <Typography variant="caption" color="text.secondary">{form.changed ? 'Unsaved changes' : 'All changes saved'}</Typography>
          {manager && <Button color="error" onClick={() => void remove()} disabled={form.busy}>Delete</Button>}
          <Button onClick={() => setTesting(true)} disabled={form.changed}>Send test</Button>
          {manager && saved.status !== 'approved' && <Button onClick={() => setApproving(true)} disabled={form.changed}>Send for approval</Button>}
          <FormSubmit color="primary" type="button" onClick={() => void form.submit()} disabled={!form.changed} />
        </Stack>
        <FormProblem problem={problem ?? form.problem} />
        {note && <Alert severity={saved.status === 'rejected' ? 'error' : 'info'}>{note}</Alert>}
        {approved && <Alert severity="warning">This template is approved, and WhatsApp keeps sending the text it approved. For another text write a template with another name.</Alert>}
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', lg: '1fr 360px' }, gap: 2 }}>
          <Stack spacing={1.5}>
            <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: 1 }}>
              {pick('category', 'Category', [...new Set([...CATEGORIES, saved.category])].map((c) => [c, categoryLabel(c)]))}
              {pick('language', 'Language', languages.map((l) => [l.value, l.label]))}
              {pick('status', 'Status', Object.entries(STATUS).map(([v, [l]]) => [v, l]))}
            </Box>
            {pick('header', 'Header', HEADERS)}
            {(draft.header === 'text' || draft.header === 'document') && <FormText name="headerText" label={draft.header === 'text' ? 'Header text' : 'File name'} />}
            {MEDIA.includes(draft.header) && <FormText name="mediaUrl" label="Address of the file" hint="A public https address; WhatsApp fetches the file from there." />}
            <FormText name="body" label="Message" hint="Use {{1}}, {{2}} for what changes; *bold*, _italic_ and ~struck~ as in WhatsApp." multiline minRows={5} required />
            {Object.keys(samples).map((k) => <FormText key={k} name={`samples.${k}`} label={`Sample for {{${k}}}`} size="small" />)}
            <FormText name="footerNote" label="Footer" hint="The small line under the message." />
            <FormRows<WaButton> name="buttons" label="Buttons" max={10} addLabel="Add a button" newRow={() => ({ text: '', kind: 'reply', value: '' })}>
              {(nameOf, index) => {
                const kind = draft.buttons[index]?.kind;
                return (
                  <Stack spacing={1}>
                    <FormText name={nameOf('text')} label="Button text" size="small" />
                    <FormSelect name={nameOf('kind')} label="What it does" size="small" onChange={() => form.setValue(`buttons.${index}.value`, '')} options={BUTTONS.map(([value, label]) => ({ value, label }))} />
                    {kind && kind !== 'reply' && <FormText name={nameOf('value')} label={BUTTONS.find(([v]) => v === kind)![2]} size="small" />}
                  </Stack>
                );
              }}
            </FormRows>
          </Stack>
          <Preview draft={draft} />
        </Box>
        {testing && <TestDialog org={org} template={template} samples={samples} onClose={() => setTesting(false)} />}
        {approving && <ApprovalDialog org={org} template={template} onClose={() => setApproving(false)} onSaved={onSaved} />}
      </Stack>
    </FormScope>
  );
}

export function WhatsappTemplates({ title }: Readonly<{ title: string }>) {
  const { org, session, definition } = usePortal();
  const { data, error, reload } = useApi<RecordPage>(listPath(org.slug, 'templates', { channel: 'whatsapp' }, 'name'));
  const [chosen, setChosen] = useState<string | null>(null);
  const [find, setFind] = useState('');
  const [creating, setCreating] = useState(false);
  const languages = definition.modules.find((m) => m.id === 'templates')!.fields.find((f) => f.key === 'language')!.options!;
  const { all, keep, drop } = useRecords(data?.items);
  const shown = all.filter((t) => `${str(t.values.name)} ${str(t.values.description)} ${str(t.values.body)}`.toLowerCase().includes(find.trim().toLowerCase()));
  const selected = all.find((t) => t.id === chosen);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Messages WhatsApp has to approve before a business may send them first." actions={<Button variant="contained" onClick={() => setCreating(true)}>New template</Button>} />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && (
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '280px 1fr' }, gap: 2, alignItems: 'start' }}>
          <Paper variant="outlined" sx={{ p: 1 }}>
            <TextField size="small" fullWidth label="Search" value={find} onChange={(e) => setFind(e.target.value)} />
            {shown.length === 0 ? <Empty>{all.length ? 'No template matches.' : 'No WhatsApp templates yet.'}</Empty> : (
              <List dense aria-label="WhatsApp templates">
                {shown.map((t) => {
                  const [label, tone] = STATUS[str(t.values.status)] ?? STATUS.draft!;
                  return (
                    <ListItem key={t.id} disablePadding>
                      <ListItemButton selected={t.id === chosen} onClick={() => setChosen(t.id)}>
                        <ListItemText primary={str(t.values.name)} secondary={categoryLabel(str(t.values.category))} />
                        <StatusChip label={label} tone={tone} />
                      </ListItemButton>
                    </ListItem>
                  );
                })}
              </List>
            )}
          </Paper>
          {selected ? (
            <Editor
              key={`${selected.id}/${selected.version}`} org={org.slug} template={selected} languages={languages} manager={canManage(session, org)} onSaved={keep}
              onDeleted={() => { drop(selected.id); setChosen(null); }}
            />
          ) : <Empty>Select a template from the left.</Empty>}
        </Box>
      )}
      {creating && <CreateDialog org={org.slug} onClose={() => setCreating(false)} onCreated={(r) => { keep(r); setChosen(r.id); setCreating(false); }} />}
    </Stack>
  );
}
