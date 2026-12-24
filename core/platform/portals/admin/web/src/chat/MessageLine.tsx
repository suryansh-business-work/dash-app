/** One message of a conversation: who, when, its words and files, and what a person does with it. */
import { errorMessage, formatDateTime, notifyError, request, useConfirm, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { inShort, type Message, messageApi, nameOf, type Person, post, REACTIONS } from './api.ts';
import { MessageFiles } from './Files.tsx';

export function MessageLine({ m, me, manages, people, all, onReply, onEdit, onEdits }: Readonly<{
  m: Message; me: string; manages: boolean; people: Person[]; all: Message[]; onReply: () => void; onEdit: () => void; onEdits: () => void;
}>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [picking, setPicking] = useState(false);
  const act = (path: string, body: unknown = {}) => post(messageApi(org.slug, m.id, path), body).catch((e: unknown) => notifyError(errorMessage(e)));
  const takeBack = async () => {
    if (!(await confirm({ title: 'Take this message back?', confirmLabel: 'Take back', destructive: true }))) return;
    await request(messageApi(org.slug, m.id), { method: 'DELETE' }).catch((e: unknown) => notifyError(errorMessage(e)));
  };
  const answered = m.replyTo ? all.find((x) => x.id === m.replyTo) : undefined;
  const counts = m.reactions.reduce<Record<string, string[]>>((acc, r) => ({ ...acc, [r.emoji]: [...(acc[r.emoji] ?? []), r.by] }), {});
  return (
    <Box component="li" sx={{ listStyle: 'none', py: 0.75 }} aria-label={`Message of ${nameOf(people, m.from)}`}>
      <Typography variant="caption" color="text.secondary">
        {nameOf(people, m.from)} · {formatDateTime(m.at)}{m.pinnedAt ? ' · pinned' : ''}
      </Typography>
      {answered && <Typography variant="caption" sx={{ display: 'block', pl: 1, borderLeft: 2, borderColor: 'divider' }}>{nameOf(people, answered.from)}: {inShort(answered).slice(0, 80) || 'taken back'}</Typography>}
      {m.deletedAt ? <Typography variant="body2" color="text.secondary">This message was taken back.</Typography> : (
        <>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', fontWeight: m.mentions.includes(me) ? 600 : 400 }}>
            {m.text}
            {m.editedAt && <Button size="small" sx={{ ml: 0.5, minWidth: 0, p: 0 }} onClick={onEdits}>(edited)</Button>}
          </Typography>
          <MessageFiles files={m.files} />
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5, alignItems: 'center' }}>
            {Object.entries(counts).map(([emoji, by]) => (
              <Chip key={emoji} size="small" label={`${emoji} ${by.length}`} color={by.includes(me) ? 'primary' : 'default'} onClick={() => void act('/reactions', { emoji })} aria-label={`${emoji} from ${by.map((b) => nameOf(people, b)).join(', ')}`} />
            ))}
            <Button size="small" onClick={() => setPicking(!picking)}>React</Button>
            <Button size="small" onClick={onReply}>Reply</Button>
            <Button size="small" onClick={() => void act('/pin')}>{m.pinnedAt ? 'Unpin' : 'Pin'}</Button>
            {m.from === me && <Button size="small" onClick={onEdit}>Edit</Button>}
            {(m.from === me || manages) && <Button size="small" color="error" onClick={() => void takeBack()}>Take back</Button>}
          </Stack>
          {picking && (
            <Stack direction="row" sx={{ gap: 0.5 }} aria-label="Reactions">
              {REACTIONS.map((emoji) => <Button key={emoji} size="small" sx={{ minWidth: 36 }} onClick={() => { setPicking(false); void act('/reactions', { emoji }); }}>{emoji}</Button>)}
            </Stack>
          )}
        </>
      )}
    </Box>
  );
}
