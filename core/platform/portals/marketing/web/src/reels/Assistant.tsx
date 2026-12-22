/** Ask AI to change the reel in words. It answers with a list of changes to read; nothing happens until you accept. */
import { Form, FormSubmit, FormText, useSchemaForm, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num } from '../api.ts';
import { useRun } from '../common.tsx';
import { acceptChat, askChat, type Proposal, type Reel, type Saved } from './api.ts';
import { AiReelDialog } from './ReelDialogs.tsx';
import { chatSchema } from './schemas.ts';

const KIND = { add: 'Add', change: 'Change', remove: 'Remove' } as const;

export function Assistant({ reel, locked, onSaved, onPlanned }: Readonly<{ reel: Reel; locked: boolean; onSaved: (s: Saved) => void; onPlanned: () => void }>) {
  const { org } = usePortal();
  const [proposal, setProposal] = useState<Proposal | null>(null);
  const [again, setAgain] = useState(false);
  const [busy, run] = useRun();
  const form = useSchemaForm(chatSchema, {
    defaultValues: { message: '' },
    onSubmit: async (v) => setProposal(await askChat(org.slug, reel.id, v.message)),
  });
  const accept = (p: Proposal) => run(async () => {
    onSaved(await acceptChat(org.slug, reel.id, p.ops, p.rev));
    setProposal(null);
    form.reset();
  }, 'Changes saved as a new version.');
  return (
    <Stack spacing={2}>
      {locked && <Alert severity="warning">Save the timeline first: AI works on the saved version of version {num(reel.values.revision) ?? 0}.</Alert>}
      <Form form={form} label="Ask AI to edit">
        <FormText name="message" label="What should change?" multiline minRows={2} hint="Like: make the first clip shorter and add a title at the start." />
        <div><FormSubmit disabled={locked} busyLabel="Thinking…">Ask AI</FormSubmit></div>
      </Form>
      {proposal && (
        <Paper variant="outlined" sx={{ p: 2 }}>
          <Stack spacing={1}>
            <Typography variant="subtitle1">{proposal.summary || 'The changes AI suggests'}</Typography>
            {proposal.changes.length === 0 ? (
              <Typography variant="body2" color="text.secondary">AI suggests no change.</Typography>
            ) : (
              <Stack component="ul" spacing={0.5} sx={{ m: 0, pl: 3 }} aria-label="Changes">
                {proposal.changes.map((c, i) => <li key={`${c.kind}-${i}`}><Typography variant="body2">{KIND[c.kind]}: {c.what}</Typography></li>)}
              </Stack>
            )}
            <Stack direction="row" spacing={1}>
              <Button variant="contained" disabled={busy || proposal.changes.length === 0} onClick={() => void accept(proposal)}>Accept the changes</Button>
              <Button onClick={() => setProposal(null)}>Discard</Button>
            </Stack>
          </Stack>
        </Paper>
      )}
      <div><Button onClick={() => setAgain(true)} disabled={locked}>Plan the whole reel again</Button></div>
      {again && <AiReelDialog reel={reel} aspect={String(reel.values.aspect ?? '9:16')} platform={String(reel.values.platform ?? '')} onClose={() => setAgain(false)} onDone={() => { setAgain(false); onPlanned(); }} />}
    </Stack>
  );
}
