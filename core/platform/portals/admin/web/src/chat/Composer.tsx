/** Where a message is written: its words, the files that go with it, and which message it answers. */
import { Form, FormSubmit, FormText, t, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { type KeyboardEvent, useRef, useState } from 'react';
import { inShort, type Message, post, type Thread, threadApi } from './api.ts';
import { EmojiPicker } from './EmojiPicker.tsx';
import { AddFiles } from './Files.tsx';
import { PlaceDialog } from './Place.tsx';
import { type Added, messageSchema } from './schema.ts';

export function Composer({ thread, replyTo, enterSends, onSent, onCancelReply }: Readonly<{ thread: Thread; replyTo: Message | null; enterSends: boolean; onSent: () => void; onCancelReply: () => void }>) {
  const { org } = usePortal();
  const typed = useRef(0);
  const [placing, setPlacing] = useState(false);
  const [emojiAt, setEmojiAt] = useState<HTMLButtonElement | null>(null);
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
  /** Puts an emoji where the cursor was. */
  const add = (emoji: string) => {
    const words = emojiAt!.form!.elements.namedItem('text') as HTMLTextAreaElement;
    form.setValue('text', words.value.slice(0, words.selectionStart) + emoji + words.value.slice(words.selectionEnd), { shouldDirty: true, shouldValidate: true });
    setEmojiAt(null);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    // While letters are still being put together (Hindi, Japanese), Enter chooses one of them.
    if (!enterSends || e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing) return;
    e.preventDefault();
    if (!form.busy) (e.target as HTMLTextAreaElement).form!.requestSubmit();
  };
  if (thread.archived) return <Typography variant="body2" color="text.secondary">This channel is archived.</Typography>;
  return (
    <>
      <Form form={form} spacing={1} label="Write a message">
        {replyTo && (
          <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
            <Typography variant="caption" sx={{ flex: 1 }}>Answering: {inShort(replyTo).slice(0, 80)}</Typography>
            <Button size="small" onClick={onCancelReply}>Cancel</Button>
          </Stack>
        )}
        <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start', flexWrap: { xs: 'wrap', sm: 'nowrap' } }}>
          <FormText name="text" label="Message" hint={enterSends ? t('Enter sends; Shift and Enter make a new line. Name someone with @ and their email.') : t('Name someone with @ and their email. Write code between ``` and ```.')} multiline maxRows={6} onChange={typing} onKeyDown={onKeyDown} />
          <Button color="inherit" aria-haspopup="dialog" sx={{ minHeight: 40 }} onClick={() => setPlacing(true)}>{t('Place')}</Button>
          <Button color="inherit" aria-haspopup="dialog" sx={{ minHeight: 40 }} onClick={(e) => setEmojiAt(e.currentTarget)}>{t('Emoji')}</Button>
          <FormSubmit busyLabel="Sending…">Send</FormSubmit>
        </Stack>
        <EmojiPicker anchor={emojiAt} onPick={add} onClose={() => setEmojiAt(null)} />
        <AddFiles thread={thread.id} />
      </Form>
      {placing && <PlaceDialog thread={thread} replyTo={replyTo} onSent={onSent} onClose={() => setPlacing(false)} />}
    </>
  );
}
