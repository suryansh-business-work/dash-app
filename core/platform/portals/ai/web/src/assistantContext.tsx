/** What the assistant is told with a question: which sources, the notes of the admins, and a look at the whole text. */
import {
  Card, CodeBlock, Form, FormDateTime, FormDialog, FormSelect, FormSubmit, FormSwitch, FormText, StatusChip, useConfirm, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { assistantPath, deleteNote, previewPrompt, saveNote, type Note, type Preview } from './assistantApi.ts';
import { AUDIENCE_HELP, audienceText, choices, SEVERAL, toLocal, useAudiences } from './assistantParts.tsx';
import { noteSchema, previewSchema } from './assistantSchemas.ts';
import { SettingsCard, type PartProps, type SettingField } from './assistantSettingsForm.tsx';
import { count, Loaded, Rows, useAct, when, type Col, DECIMAL } from './common.tsx';

const CONTEXT: SettingField[] = [
  ['context.person', 'Tell it who asks: name, role and portals'],
  ['context.guide', 'Tell it which pages there are'],
  ['context.notes', 'Send the notes below along'],
  ['context.passages', 'Passages of articles sent along', '0 to 10. With 0 it has to search for them.'],
  ['context.maxChars', 'Most characters in all', '2000 to 40000. What does not fit is left out, the least important first.'],
];

const EMPTY = { title: '', body: '', enabled: true, priority: 50, audience: [] as string[], startsAt: null, endsAt: null };

function NoteDialog({ note, onDone, onClose }: Readonly<{ note: Note | null; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const audiences = useAudiences();
  const start = note ?? EMPTY;
  const form = useSchemaForm(noteSchema, {
    defaultValues: { ...start, startsAt: toLocal(start.startsAt), endsAt: toLocal(start.endsAt) },
    onSubmit: async (body) => {
      await saveNote(org.slug, note && note.id, body);
      onDone();
    },
  });
  return (
    <FormDialog title={note ? 'Change the note' : 'New note'} maxWidth="md" onClose={onClose} form={form}>
      <FormText name="title" label="Title" />
      <FormText name="body" label="What the assistant should know or do" multiline minRows={5} />
      <MoreFields title={t('Dates')} defaultExpanded={Boolean(start.startsAt || start.endsAt)}>
        <Stack spacing={2.5}>
          <FormDateTime name="startsAt" label="From" />
          <FormDateTime name="endsAt" label="Until" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormSelect name="audience" label="For questions of" options={choices(audiences)} hint={AUDIENCE_HELP} slotProps={SEVERAL} />
          <FormText name="priority" label="Priority" hint="0 to 100. The highest stays when there is too much to send." slotProps={DECIMAL} />
          <FormSwitch name="enabled" label="In use" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Notes({ notes, reload }: Readonly<{ notes: Note[]; reload: () => void }>) {
  const { org } = usePortal();
  const act = useAct();
  const confirm = useConfirm();
  const [editing, setEditing] = useState<{ note: Note | null } | null>(null);
  const remove = async (n: Note) => {
    const yes = await confirm({ title: `Delete ${n.title}?`, message: 'The assistant no longer gets this note.', confirmLabel: 'Delete', destructive: true });
    if (yes && await act(() => deleteNote(org.slug, n.id), 'Deleted.')) reload();
  };
  const cols: Col<Note>[] = [
    {
      head: 'Note', maxWidth: 320,
      cell: (n) => <><Typography variant="body2" sx={{ fontWeight: 600 }}>{n.title}</Typography><Typography variant="caption" color="text.secondary">{n.body.slice(0, 120)}</Typography></>,
    },
    { head: 'For', cell: (n) => audienceText(n.audience) },
    { head: 'When', cell: (n) => [n.startsAt && `From ${when(n.startsAt)}`, n.endsAt && `until ${when(n.endsAt)}`].filter(Boolean).join(' ') || 'Always' },
    { head: 'Priority', num: true, cell: (n) => n.priority },
    { head: 'Sent', num: true, cell: (n) => count(n.used) },
    { head: 'In use', cell: (n) => <StatusChip label={n.enabled ? 'In use' : 'Off'} tone={n.enabled ? 'good' : 'neutral'} /> },
    {
      head: '',
      cell: (n) => (
        <Stack direction="row">
          <Button size="small" color="inherit" aria-label={`Change ${n.title}`} onClick={() => setEditing({ note: n })}>Change</Button>
          <Button size="small" color="error" aria-label={`Delete ${n.title}`} onClick={() => void remove(n)}>Delete</Button>
        </Stack>
      ),
    },
  ];
  return (
    <Card title="Notes for the assistant" action={<Button size="small" variant="outlined" color="inherit" onClick={() => setEditing({ note: null })}>New note</Button>}>
      <Rows label="Notes for the assistant" rows={notes} cols={cols} id={(n) => n.id} empty="No notes. Use them for what changes: opening hours in a holiday week, a delay, a new price." />
      {editing && <NoteDialog note={editing.note} onClose={() => setEditing(null)} onDone={() => { setEditing(null); reload(); }} />}
    </Card>
  );
}

export function Context({ view, reload }: PartProps) {
  const { org } = usePortal();
  return (
    <Stack spacing={1.5}>
      <SettingsCard title="What it is told with every question" view={view} fields={CONTEXT} onSaved={reload} />
      <Loaded<{ items: Note[] }> path={assistantPath(org.slug, 'notes')}>{(n, again) => <Notes notes={n.items} reload={again} />}</Loaded>
    </Stack>
  );
}

/** Exactly what would be sent for a question, part by part. */
export function PromptPreview() {
  const { org } = usePortal();
  const [shown, setShown] = useState<Preview | null>(null);
  const form = useSchemaForm(previewSchema, {
    defaultValues: { role: 'member', question: 'How do I ask for leave?', portals: [] as string[] },
    onSubmit: async (body) => setShown(await previewPrompt(org.slug, body)),
  });
  return (
    <Stack spacing={1.5}>
      <Card title="For whom, and what is asked">
        <Form form={form} spacing={1.5}>
          <FormSelect name="role" label="Role" options={choices([['member', 'A member'], ['manager', 'An owner or admin']])} />
          <FormSelect name="portals" label="Portals they use" options={choices(org.portals.map((p) => [p, p]))} slotProps={SEVERAL} />
          <FormText name="question" label="Question" multiline minRows={2} />
          <Typography variant="caption" color="text.secondary">No model is called and nothing is kept. What it remembers about a real person is never shown here.</Typography>
          <FormSubmit color="primary" busyLabel="Asking…" sx={{ alignSelf: 'flex-start' }}>Show what is sent</FormSubmit>
        </Form>
      </Card>
      {shown && (
        <>
          <Typography variant="body2" role="status">{`${count(shown.chars)} characters, about ${count(shown.tokens)} tokens`}</Typography>
          {shown.parts.map((p) => (p.leftOut
            ? <Alert key={p.key} severity="info">{`${p.label}: ${p.leftOut}`}</Alert>
            : <CodeBlock key={p.key} label={`${p.label} (${count(p.chars)} characters)`} text={p.text} />))}
        </>
      )}
    </Stack>
  );
}
