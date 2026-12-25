/**
 * Email templates: the list on the left (with how much each was used), an editor on the right with a live preview
 * through the template's fragment, written in HTML or MJML or made of blocks, its variables with sample values, an AI writer, and a test send to one address.
 * Ready-made templates can be added, and put back as they were after a change.
 */
import {
  canManage, Card, CodeEditor, errorMessage, formatDateTime, FormCheckboxes, FormDialog, FormField, FormProblem, FormScope, FormSelect, FormSwitch, FormText, HtmlPreview,
  type InferType, notifySuccess, type PortalRecord, type RecordPage, rules, SectionHeader, useApi, useConfirm, useDebounced, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useEffectEvent, useRef, useState } from 'react';
import {
  createRecord, detectVariables, listPath, render, sendTest, str, updateRecord, usagePath, variablesOf,
  type Rendered, type RenderInput, type TemplateUsage, type TemplateVersion, type Variable,
} from './api.ts';
import { categoryLabel, Empty, Loading, Problem } from './common.tsx';
import { draftEmail, installStarters, libraryPath, removeRecord, resetToOriginal, type Library } from './deskApi.ts';
import { useRecords } from './records.ts';
import { designOf, firstDesign, firstMjml } from './design.ts';
import { EmailDesigner } from './EmailDesigner.tsx';
import { EmailVersions } from './EmailVersions.tsx';
import { editorSchema, templateSchema, testSchema } from './schemas.ts';

const CATEGORIES = ['transactional', 'authentication', 'marketing', 'service', 'notification', 'support', 'billing', 'legal', 'internal'];
const STARTER = '<p>Hello {{name}},</p>\n<p></p>';

/** One line about a template's use: "Sent 3 · Skipped 1 · Failed 0", and when it last went out. */
export function usageLine(u: TemplateUsage | undefined): string {
  if (!u || u.total === 0) return 'Never used';
  const counts = `Sent ${u.sent} · Skipped ${u.skipped} · Failed ${u.failed}`;
  if (u.last_sent_at) return `${counts} · Last sent ${formatDateTime(u.last_sent_at)}`;
  return `${counts} · Never sent, last attempt ${u.last_attempt_at ? formatDateTime(u.last_attempt_at) : '—'}`;
}

type Draft = InferType<typeof editorSchema>;

function draftOf({ values }: Readonly<{ values: PortalRecord['values'] }>): Draft {
  const vars = variablesOf(values.variables);
  return {
    subject: str(values.subject),
    body: str(values.body),
    design: designOf(str(values.design)) ? str(values.design) : '',
    mjml: str(values.mjml),
    footerNote: str(values.footerNote),
    fragment: str(values.fragment),
    active: values.active !== false,
    samples: Object.fromEntries(vars.map((v) => [v.key, v.sample ?? ''])),
  };
}

/** The variables the draft uses (the footer sentence is filled by the template itself), each with its sample. */
export function draftVariables(d: Draft): Variable[] {
  return detectVariables(`${d.subject}\n${d.design || d.mjml || d.body}\n${d.footerNote}`)
    .filter((k) => k !== 'footer_note')
    .map((key) => ({ key, sample: d.samples[key] ?? '' }));
}

/** A draft as it is saved: what counts as a change, and what autosave has already tried. */
const snapshot = (d: Draft) => JSON.stringify([d.subject.trim(), d.design || d.mjml || d.body.trim(), d.footerNote.trim(), d.fragment || '', d.active, draftVariables(d)]);

function CreateDialog({ org, onClose, onCreated }: Readonly<{ org: string; onClose: () => void; onCreated: (r: PortalRecord) => void }>) {
  const form = useSchemaForm(templateSchema, {
    defaultValues: { name: '', description: '', category: 'transactional', subject: '' },
    onSubmit: async (values) => onCreated(await createRecord(org, 'templates', {
      ...values,
      channel: 'email',
      body: STARTER,
      variables: JSON.stringify([{ key: 'name', sample: 'Asha' }]),
      // Email needs no provider approval; the status is for WhatsApp templates.
      status: 'approved',
      active: true,
    })),
  });
  return (
    <FormDialog title="New email template" submitLabel="Create" form={form} onClose={onClose}>
      <FormText name="name" label="Name" required hint="Used by code and automations, e.g. welcome_email." />
      <FormText name="description" label="Description" />
      <FormSelect name="category" label="Category" hint="Decides which preference lets a person switch it off." options={CATEGORIES.map((value) => ({ value, label: categoryLabel(value) }))} />
      <FormText name="subject" label="Subject" required />
    </FormDialog>
  );
}

function TestDialog({ org, template, vars, onClose }: Readonly<{ org: string; template: PortalRecord; vars: Record<string, string>; onClose: () => void }>) {
  const [done, setDone] = useState<string | null>(null);
  const form = useSchemaForm(testSchema, {
    defaultValues: { to: '' },
    onSubmit: async ({ to }) => {
      const res = await sendTest(org, template.id, { to, vars });
      setDone([res.message, ...res.warnings].join(' '));
    },
  });
  return (
    <FormDialog
      title="Send test email"
      description="Sends the saved template, with the sample values, to one address. It is logged like any other email."
      submitLabel="Send test"
      busyLabel="Sending…"
      form={form}
      onClose={onClose}
      disabled={!!done}
    >
      {done && <Alert severity="success">{done}</Alert>}
      <FormText name="to" label="To" type="email" required />
    </FormDialog>
  );
}

/** Asks the AI for a subject and body; nothing is saved until the person saves the template. */
function WriterDialog({ org, category, draft, onWritten, onClose }: Readonly<{ org: string; category: string; draft: Draft; onWritten: (subject: string, body: string, samples: Record<string, string>) => void; onClose: () => void }>) {
  const form = useSchemaForm(y.object({ instruction: rules.text(2000).required('Say what the email is for') }), {
    defaultValues: { instruction: '' },
    onSubmit: async ({ instruction }) => {
      const a = await draftEmail(org, { instruction, category, subject: draft.subject, body: draft.body });
      onWritten(a.subject, a.body, Object.fromEntries(a.variables.map((v) => [v.key, v.sample ?? ''])));
    },
  });
  return (
    <FormDialog title="Write with AI" description={`The AI sees this template as it is now. Read what it wrote before you save.${draft.design || draft.mjml ? ` It writes HTML, which takes the place of the ${draft.design ? 'blocks' : 'MJML'}.` : ''}`} submitLabel="Write" busyLabel="Writing…" form={form} onClose={onClose}>
      <FormText name="instruction" label="What should the email say?" required multiline minRows={3} hint="For example: shorter and friendlier, or: tell people their booking is confirmed, with the date and place." />
    </FormDialog>
  );
}

/** The ready-made templates: the ones not here yet can be added. */
function StarterDialog({ org, library, onAdded, onClose }: Readonly<{ org: string; library: Library; onAdded: () => void; onClose: () => void }>) {
  const isNew = (name: string) => library.items.some((i) => i.name === name && !i.id);
  // The ones that are here already stand ticked, and stay so.
  const form = useSchemaForm(y.object({ names: y.array(y.string().defined()).defined().test('new', 'Choose a template to add', (names) => names.some(isNew)) }), {
    defaultValues: { names: library.items.map((i) => i.name) },
    onSubmit: async ({ names }) => {
      const { added } = await installStarters(org, names.filter(isNew));
      notifySuccess(`${added.length} template${added.length === 1 ? '' : 's'} added.`);
      onAdded();
    },
  });
  const state = (i: Library['items'][number]) => (i.id ? (i.changed ? ' Added, changed since.' : ' Added.') : '');
  return (
    <FormDialog title="Ready-made templates" description="Common emails and WhatsApp messages to start from. Change them as you like; each can be put back as it was." submitLabel="Add" busyLabel="Adding…" form={form} onClose={onClose}>
      <FormCheckboxes name="names" label="Templates" row={false} options={library.items.map((i) => ({ value: i.name, disabled: !!i.id, label: `${i.name} (${i.channel === 'email' ? 'Email' : 'WhatsApp'}): ${i.description}${state(i)}` }))} />
    </FormDialog>
  );
}

/** What the preview shows: the blocks or the MJML when it has any, else the HTML. */
const inputOf = (d: Draft, vars: Record<string, string>): RenderInput => ({
  ...(d.design ? { design: designOf(d.design)!, body: '' } : d.mjml ? { mjml: d.mjml, body: '' } : { body: d.body }),
  subject: d.subject, fragment: d.fragment || null, footerNote: d.footerNote, vars,
});

type EditorProps = Readonly<{
  org: string; template: PortalRecord; fragments: PortalRecord[]; usage?: TemplateUsage; manager: boolean;
  /** It is a ready-made template that was changed. */
  resettable: boolean;
  autosave: boolean; onAutosave: (on: boolean) => void;
  onSaved: (r: PortalRecord) => void; onReset: (r: PortalRecord) => void; onDeleted: () => void;
}>;

function Editor({ org, template, fragments, usage, manager, resettable, autosave, onAutosave, onSaved, onReset, onDeleted }: EditorProps) {
  const confirm = useConfirm();
  const form = useSchemaForm(editorSchema, {
    defaultValues: draftOf(template),
    onSubmit: async (d) => onSaved(await updateRecord(org, 'templates', template, {
      subject: d.subject,
      // The server writes the body of one made of blocks or MJML.
      ...(d.design ? { design: d.design, mjml: null } : d.mjml ? { design: null, mjml: d.mjml } : { design: null, mjml: null, body: d.body }),
      footerNote: d.footerNote, fragment: d.fragment, active: d.active, variables: JSON.stringify(draftVariables(d)),
    })),
  });
  const draft = form.watch();
  const [preview, setPreview] = useState<Rendered | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [writing, setWriting] = useState(false);
  const [looking, setLooking] = useState(false);
  const now = snapshot(draft);
  const dirty = snapshot(draftOf(template)) !== now;
  const variables = draftVariables(draft);
  const vars = Object.fromEntries(variables.map((v) => [v.key, v.sample || `{{${v.key}}}`]));
  const settled = useDebounced(JSON.stringify({ draft, vars }), 400);

  useEffect(() => {
    const { draft: d, vars: v } = JSON.parse(settled) as { draft: Draft; vars: Record<string, string> };
    let live = true;
    render(org, inputOf(d, v))
      .then((r) => { if (live) { setPreview(r); setPreviewError(null); } })
      .catch((e: unknown) => { if (live) setPreviewError(errorMessage(e)); });
    return () => { live = false; };
  }, [org, settled]);

  // Saves once there is a pause in typing; a text that was refused is not tried again until it changes.
  const typed = useDebounced(now, 1200);
  const tried = useRef<string | null>(null);
  // A wrong text says so, but the cursor stays where it is.
  const save = useEffectEvent(() => void (editorSchema.isValidSync(draft) ? form.submit() : form.trigger()));
  useEffect(() => {
    if (!autosave || !dirty || form.busy || typed !== now || tried.current === now) return;
    tried.current = now;
    save();
  }, [autosave, dirty, form.busy, typed, now]);

  const name = str(template.values.name);
  const act = async (question: Parameters<typeof confirm>[0], work: () => Promise<void>) => {
    if (!(await confirm({ ...question, destructive: true }))) return;
    setProblem(null);
    try {
      await work();
    } catch (e) {
      setProblem(errorMessage(e));
    }
  };
  const reset = () => act({ title: `Put ${name} back as it was?`, message: 'What it says now stays under Earlier versions.', confirmLabel: 'Put back' }, async () => onReset(await resetToOriginal(org, 'templates', template.id)));
  const remove = () => act({ title: `Delete ${name}?`, message: 'What sends this template stops sending it. The email log stays.', confirmLabel: 'Delete' }, async () => {
    await removeRecord(org, 'templates', template);
    onDeleted();
  });

  const toBlocks = () => act({ title: 'Make it with blocks?', message: 'It starts with a heading and a text. The HTML it has now is replaced when you save.', confirmLabel: 'Use blocks' }, async () => {
    form.setValue('design', JSON.stringify(firstDesign(draft.subject)));
  });
  const toHtml = () => act({ title: 'Go on in HTML?', message: `You get the HTML of ${draft.mjml ? 'this MJML' : 'these blocks'} to change by hand. The ${draft.mjml ? 'MJML is' : 'blocks are'} gone when you save.`, confirmLabel: 'Use HTML' }, async () => {
    const { body } = await render(org, inputOf(draft, vars));
    form.setValue('body', body!);
    form.setValue('design', '');
    form.setValue('mjml', '');
  });
  const toMjml = () => act({ title: 'Write it in MJML?', message: 'It starts with a heading and a text. The HTML it has now is replaced when you save.', confirmLabel: 'Use MJML' }, async () => {
    form.setValue('mjml', firstMjml(draft.subject));
  });
  const design = designOf(draft.design);
  const ofVersion = (v: TemplateVersion) => ({ ...draftOf({ values: v }), active: draft.active });
  const lookOf = (v: TemplateVersion) => {
    const d = ofVersion(v);
    return inputOf(d, Object.fromEntries(draftVariables(d).map(({ key, sample }) => [key, sample || `{{${key}}}`])));
  };

  return (
    <FormScope value={form}>
      <Stack spacing={1.5}>
        <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
          <Typography variant="h2" component="h2" sx={{ flexGrow: 1 }}>{name}</Typography>
          <Typography variant="caption" color="text.secondary">{form.busy ? 'Saving…' : dirty ? 'Unsaved changes' : 'All changes saved'}</Typography>
          {manager && <Button color="error" onClick={() => void remove()}>Delete</Button>}
          {resettable && <Button onClick={() => void reset()}>Put back as it was</Button>}
          <Button onClick={() => setLooking(true)}>Earlier versions</Button>
          <Button onClick={() => setWriting(true)}>Write with AI</Button>
          <Button onClick={() => setTesting(true)} disabled={dirty}>Send test email</Button>
          <Button variant="contained" onClick={() => void form.submit()} disabled={!dirty || form.busy}>Save</Button>
        </Stack>
        <Typography variant="body2" color="text.secondary">{usageLine(usage)}</Typography>
        <FormProblem problem={problem ?? form.problem} />
        <FormSwitch name="active" label="Active" />
        <FormControlLabel control={<Switch checked={autosave} onChange={(e) => onAutosave(e.target.checked)} />} label="Save as I type" />
        {!draft.active && <Alert severity="warning">A switched-off template sends nothing, even when an automation asks for it. Every skipped send is logged.</Alert>}
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', lg: '1fr 1fr' }, gap: 1.5 }}>
          <Stack spacing={1.5}>
            <FormText name="subject" label="Subject" required />
            <FormSelect name="fragment" label="Header / footer" hint="The fragment the body is sent between." none="None" options={fragments.map((f) => ({ value: f.id, label: `${str(f.values.name)}${f.values.active === false ? ' (off)' : ''}` }))} />
            <FormText name="footerNote" label="Footer note" hint={'Fills {{footer_note}} in the fragment, e.g. "You get this because you joined {{company}}."'} />
            {design ? (
              <EmailDesigner design={design} onChange={(d) => form.setValue('design', JSON.stringify(d))} onHtml={() => void toHtml()} />
            ) : draft.mjml ? (
              <>
                <FormField<string> name="mjml">{({ value, onChange, error }) => <CodeEditor label="MJML" language="html" value={value} onChange={(v) => onChange(v || '\n')} height={360} error={!!error} helperText={error} />}</FormField>
                <Box><Button onClick={() => void toHtml()}>Go on in HTML</Button></Box>
              </>
            ) : (
              <>
                <FormField<string> name="body">{({ value, onChange, error }) => <CodeEditor label="Body (HTML)" language="html" value={value} onChange={onChange} height={360} error={!!error} helperText={error} />}</FormField>
                <Box><Button onClick={() => void toBlocks()}>Make it with blocks</Button><Button onClick={() => void toMjml()}>Write it in MJML</Button></Box>
              </>
            )}
            <Card title="Variables">
              {variables.length === 0 ? (
                <Empty>No {'{{variables}}'} in the subject, body or footer note.</Empty>
              ) : (
                <Stack spacing={1}>
                  <Typography variant="caption" color="text.secondary">Used for the live preview and Send test email.</Typography>
                  {variables.map((v) => <FormText key={v.key} name={`samples.${v.key}`} label={`{{${v.key}}}`} size="small" />)}
                </Stack>
              )}
            </Card>
          </Stack>
          <Stack spacing={1}>
            {previewError && <Alert severity="error">{previewError}</Alert>}
            {preview?.errors.map((e) => <Alert key={e} severity="error">{e}</Alert>)}
            {preview?.warnings.map((w) => <Alert key={w} severity="warning">{w}</Alert>)}
            {preview && <Typography variant="body2" sx={{ fontWeight: 600 }}>Subject: {preview.subject}</Typography>}
            {preview && <HtmlPreview html={preview.html} title="Email preview" height={480} />}
          </Stack>
        </Box>
        {looking && (
          <EmailVersions
            org={org} id={template.id} name={name} inputOf={lookOf} onClose={() => setLooking(false)}
            onUse={(v) => { form.reset(ofVersion(v)); setLooking(false); notifySuccess('This is the earlier version. Save to keep it.'); }}
          />
        )}
        {testing && <TestDialog org={org} template={template} vars={vars} onClose={() => setTesting(false)} />}
        {writing && (
          <WriterDialog
            org={org} category={str(template.values.category)} draft={draft} onClose={() => setWriting(false)}
            onWritten={(subject, body, samples) => { form.reset({ ...draft, subject, body, design: '', mjml: '', samples: { ...samples, ...draft.samples } }); setWriting(false); }}
          />
        )}
      </Stack>
    </FormScope>
  );
}

type Order = 'name' | 'used' | 'recent';
const ORDERS: Array<[Order, string]> = [['name', 'Name'], ['used', 'Most used'], ['recent', 'Changed last']];

export function EmailTemplates({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const templates = useApi<RecordPage>(listPath(org.slug, 'templates', { channel: 'email' }, 'name'));
  const fragments = useApi<RecordPage>(listPath(org.slug, 'fragments', {}, 'name'));
  const usage = useApi<{ items: TemplateUsage[] }>(usagePath(org.slug));
  const [chosen, setChosen] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [starting, setStarting] = useState(false);
  const [autosave, setAutosave] = useState(false);
  const [find, setFind] = useState('');
  const [order, setOrder] = useState<Order>('name');
  // A template put back as it was opens its editor anew; a save must not, or the cursor would jump.
  const [round, setRound] = useState(0);
  const library = useApi<Library>(libraryPath(org.slug));
  const { all, keep, drop } = useRecords(templates.data?.items);
  const selected = all.find((t) => t.id === chosen) ?? null;
  const usageOf = (t: PortalRecord) => usage.data?.items.find((u) => u.slug === str(t.values.name));
  const shown = all.filter((t) => [t.values.name, t.values.subject, t.values.description].some((v) => str(v).toLowerCase().includes(find.trim().toLowerCase())));
  if (order === 'used') shown.sort((a, b) => (usageOf(b)?.total ?? 0) - (usageOf(a)?.total ?? 0));
  if (order === 'recent') shown.sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  const saved = (r: PortalRecord) => { keep(r); library.reload(); };

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="HTML emails sent between a fragment's header and footer. Counts come from the email log, test sends included."
        actions={(
          <Stack direction="row" sx={{ gap: 1 }}>
            <Button onClick={() => setStarting(true)} disabled={!library.data}>Ready-made templates</Button>
            <Button variant="contained" onClick={() => setCreating(true)}>New email template</Button>
          </Stack>
        )}
      />
      {templates.error && <Problem error={templates.error} retry={templates.reload} />}
      {templates.loading && !templates.data && <Loading />}
      {templates.data && (
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '280px 1fr' }, gap: 2, alignItems: 'start' }}>
          <Paper variant="outlined">
            <Stack spacing={1} sx={{ p: 1 }}>
              <TextField size="small" label="Search" value={find} onChange={(e) => setFind(e.target.value)} />
              <TextField size="small" select label="Sort by" value={order} onChange={(e) => setOrder(e.target.value as Order)}>
                {ORDERS.map(([v, l]) => <MenuItem key={v} value={v}>{l}</MenuItem>)}
              </TextField>
            </Stack>
            {shown.length === 0 ? (
              <Box sx={{ px: 2 }}><Empty>{all.length ? 'No template matches.' : 'No templates yet.'}</Empty></Box>
            ) : (
              <List dense aria-label="Email templates">
                {shown.map((t) => (
                  <ListItem key={t.id} disablePadding>
                    <ListItemButton selected={t.id === chosen} onClick={() => setChosen(t.id)}>
                      <ListItemText
                        primary={`${str(t.values.name)}${t.values.active === false ? ' (off)' : ''}`}
                        secondary={`${categoryLabel(str(t.values.category))} · ${usageOf(t)?.total ?? 0} sends recorded`}
                      />
                    </ListItemButton>
                  </ListItem>
                ))}
              </List>
            )}
          </Paper>
          {selected ? (
            <Editor
              key={`${selected.id}/${round}`} org={org.slug} template={selected} fragments={fragments.data?.items ?? []} usage={usageOf(selected)}
              manager={canManage(session, org)} resettable={library.data?.items.some((i) => i.id === selected.id && i.changed) ?? false}
              autosave={autosave} onAutosave={setAutosave} onSaved={saved}
              onReset={(r) => { saved(r); setRound((n) => n + 1); }}
              onDeleted={() => { drop(selected.id); setChosen(null); library.reload(); }}
            />
          ) : (
            <Empty>Select a template from the left.</Empty>
          )}
        </Box>
      )}
      {starting && library.data && (
        <StarterDialog org={org.slug} library={library.data} onClose={() => setStarting(false)} onAdded={() => { setStarting(false); templates.reload(); fragments.reload(); library.reload(); }} />
      )}
      {creating && (
        <CreateDialog
          org={org.slug}
          onClose={() => setCreating(false)}
          onCreated={(r) => { keep(r); setChosen(r.id); setCreating(false); }}
        />
      )}
    </Stack>
  );
}
