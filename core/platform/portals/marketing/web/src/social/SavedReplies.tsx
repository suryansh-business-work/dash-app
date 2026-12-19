/** Answers the team wrote once, to pick from in a chat. */
import { FormDialog, FormText, useApi, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, Problem, useRun } from '../common.tsx';
import { Picture } from '../planner/Composer.tsx';
import { savedReplySchema } from '../schemas.ts';
import { removeFrom, saveReply, social, type Saved } from './api.ts';

export function SavedReplies() {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [, run] = useRun();
  const list = useApi<{ replies: Saved[] }>(social(org.slug, 'replies'));
  const [editing, setEditing] = useState<Saved | 'new' | null>(null);
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  const remove = async (r: Saved) => {
    if (await confirm({ title: `Remove “${r.title}”?`, confirmLabel: 'Remove', destructive: true })) await run(() => removeFrom(org.slug, 'replies', r.id), 'Reply removed.').then(list.reload);
  };
  return (
    <Stack spacing={2}>
      <div><Button variant="contained" onClick={() => setEditing('new')}>Add a reply</Button></div>
      {list.data.replies.length === 0 && <Empty>No saved replies yet. Write the answers you send often, like opening hours.</Empty>}
      {list.data.replies.map((r) => (
        <Paper key={r.id} variant="outlined" sx={{ p: 2, display: 'flex', gap: 2, flexWrap: 'wrap', alignItems: 'center' }}>
          <Box sx={{ flex: 1, minWidth: 200 }}>
            <Typography sx={{ fontWeight: 600 }}>{r.title}</Typography>
            <Typography variant="body2" color="text.secondary" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{[r.text, r.picture && 'With a picture'].filter(Boolean).join('\n')}</Typography>
          </Box>
          <Button onClick={() => setEditing(r)} aria-label={`Change ${r.title}`}>Change</Button>
          <Button color="error" onClick={() => remove(r)} aria-label={`Remove ${r.title}`}>Remove</Button>
        </Paper>
      ))}
      {editing && <ReplyForm reply={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); list.reload(); }} />}
    </Stack>
  );
}

function ReplyForm({ reply, onClose, onDone }: Readonly<{ reply: Saved | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(savedReplySchema, {
    defaultValues: { title: reply?.title ?? '', text: reply?.text ?? '', picture: reply?.picture ?? '' },
    onSubmit: async (v) => {
      await saveReply(org.slug, reply, v);
      onDone();
    },
  });
  return (
    <FormDialog title={reply ? 'Change the reply' : 'Add a reply'} submitLabel="Save" onClose={onClose} form={form}>
      <FormText name="title" label="Name" hint="Only your team sees it" />
      <FormText name="text" label="Answer" hint="{name}, {first_name}, {handle} and {business} are filled in." multiline minRows={4} />
      <Picture address={form.watch('picture')} field={<FormText name="picture" label="Picture (web address)" hint="Optional. A public address that starts with https://" />} onPicked={(address) => form.setValue('picture', address, { shouldValidate: true })} />
    </FormDialog>
  );
}
