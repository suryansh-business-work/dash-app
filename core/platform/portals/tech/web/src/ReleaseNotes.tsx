/** The notes of one release: written from its commits by the AI or by their prefixes, and sent to chosen people. */
import { Card, Form, FormDialog, FormSubmit, FormSwitch, FormText, notifySuccess, PanelSection, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { draftNotes, list, notesPath, sendNotes, str, type NotesDraft, type ReleaseNotes as Notes } from './api.ts';
import { Loaded, Mails } from './common.tsx';
import { commitsSchema, notesSchema } from './schemas.ts';

const LIVE = ['releases'];

export function ReleaseNotes({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  return (
    <Loaded<Notes> path={notesPath(org.slug, id)} live={LIVE}>
      {(n, reload) => (
        <>
          <PanelSection title="What is new">
            {str(n.release.values.notes)
              ? <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(n.release.values.notes)}</Typography>
              : <Typography variant="body2" color="text.secondary">No notes yet.</Typography>}
          </PanelSection>
          {n.canManage ? <Writer id={id} notes={n} reload={reload} /> : <Alert severity="info" sx={{ my: 2 }}>An owner or an admin writes and sends the notes.</Alert>}
          {n.canManage && <PanelSection title="Emails"><Mails mails={n.mails} empty="The notes were not sent yet." /></PanelSection>}
        </>
      )}
    </Loaded>
  );
}

function Writer({ id, notes: n, reload }: Readonly<{ id: string; notes: Notes; reload: () => void }>) {
  const { org } = usePortal();
  const [drafting, setDrafting] = useState(false);
  const [why, setWhy] = useState('');
  const form = useSchemaForm(notesSchema, {
    defaultValues: { subject: '', notes: str(n.release.values.notes), to: n.recipients.join('\n') },
    onSubmit: async ({ to, ...words }) => {
      const { sent } = await sendNotes(org.slug, id, { ...words, to: list(to) });
      notifySuccess(sent === 1 ? 'One email is on its way.' : `${sent} emails are on their way.`);
      reload();
    },
  });
  const drafted = (d: NotesDraft) => {
    form.setValue('notes', d.notes, { shouldDirty: true });
    setWhy(d.why ?? '');
    setDrafting(false);
  };
  return (
    <Card title="Send the notes" action={<Button variant="outlined" color="inherit" onClick={() => setDrafting(true)}>Write from commits</Button>}>
      <Stack spacing={1.5}>
        {why && <Alert severity="warning">The AI did not write this: {why} The notes are sorted by how the commits begin.</Alert>}
        <Form form={form}>
          <FormText name="subject" label="Subject" hint={`Empty becomes "What is new in ${str(n.release.values.release)}".`} />
          <FormText name="notes" label="Notes" multiline minRows={6} />
          <FormText name="to" label="To" hint="One address per line. The people who always get them are set under Settings." multiline minRows={2} />
          <FormSubmit busyLabel="Sending…" sx={{ alignSelf: 'flex-start' }}>Send</FormSubmit>
        </Form>
      </Stack>
      {drafting && <DraftDialog id={id} onClose={() => setDrafting(false)} onDone={drafted} />}
    </Card>
  );
}

function DraftDialog({ id, onClose, onDone }: Readonly<{ id: string; onClose: () => void; onDone: (draft: NotesDraft) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(commitsSchema, { defaultValues: { commits: '', ai: true }, onSubmit: async (c) => onDone(await draftNotes(org.slug, id, c)) });
  return (
    <FormDialog form={form} title="Write from commits" submitLabel="Write" busyLabel="Writing…" maxWidth="md" onClose={onClose}>
      <FormText name="commits" label="Commits" hint={'One per line, such as the lines of "git log --oneline".'} multiline minRows={8} />
      <FormSwitch name="ai" label="Let the AI write them in plain words" hint="The commits go to the AI provider connected in Integrations. Read the text before you send it." />
    </FormDialog>
  );
}
