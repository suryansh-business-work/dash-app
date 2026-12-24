/** Where a message is written: its words, the files that go with it, and which message it answers. */
import { Form, FormSubmit, FormText, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef } from 'react';
import { inShort, type Message, post, type Thread, threadApi } from './api.ts';
import { AddFiles } from './Files.tsx';
import { type Added, messageSchema } from './schema.ts';

export function Composer({ thread, replyTo, onSent, onCancelReply }: Readonly<{ thread: Thread; replyTo: Message | null; onSent: () => void; onCancelReply: () => void }>) {
  const { org } = usePortal();
  const typed = useRef(0);
  const form = useSchemaForm(messageSchema, {
    defaultValues: { text: '', files: [] as Added[] },
    onSubmit: async ({ text, files }) => {
      await post(threadApi(org.slug, thread.id, '/messages'), { text, replyTo: replyTo?.id ?? null, files: files.map((f) => f.key) });
      form.reset();
      onSent();
    },
  });
  const typing = () => {
    if (Date.now() - typed.current < 3000) return;
    typed.current = Date.now();
    void post(threadApi(org.slug, thread.id, '/typing')).catch(Boolean);
  };
  if (thread.archived) return <Typography variant="body2" color="text.secondary">This channel is archived.</Typography>;
  return (
    <Form form={form} spacing={1} label="Write a message">
      {replyTo && (
        <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
          <Typography variant="caption" sx={{ flex: 1 }}>Answering: {inShort(replyTo).slice(0, 80)}</Typography>
          <Button size="small" onClick={onCancelReply}>Cancel</Button>
        </Stack>
      )}
      <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
        <FormText name="text" label="Message" hint="Name someone with @ and their email." multiline maxRows={6} onChange={typing} />
        <FormSubmit busyLabel="Sending…">Send</FormSubmit>
      </Stack>
      <AddFiles thread={thread.id} />
    </Form>
  );
}
