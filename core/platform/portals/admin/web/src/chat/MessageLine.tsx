/** One message of a conversation: who, when, its words and files, and what a person does with it. */
import { errorMessage, formatDateTime, notifyError, request, t, useConfirm, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Chip from '@mui/material/Chip';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { inShort, type Mark, type Message, messageApi, nameOf, type Person, post, REACTIONS } from './api.ts';
import { EmojiPicker } from './EmojiPicker.tsx';
import { MessageFiles } from './Files.tsx';
import { PlaceCard } from './Place.tsx';
import { copyWords } from './Selection.tsx';
import { Ticks } from './Ticks.tsx';
import { cardLink, LinkPreview, Words } from './Words.tsx';

/** What the conversation around a message does with it. */
export type LineActions = {
  reply: (m: Message) => void;
  edit: (m: Message) => void;
  edits: (m: Message) => void;
  forward: (m: Message) => void;
  /** Starts choosing messages with this one, or changes whether it is chosen. */
  choose: (m: Message) => void;
};

type Props = Readonly<{
  m: Message;
  me: string;
  manages: boolean;
  people: Person[];
  all: Message[];
  /** `null` while messages are not being chosen. */
  chosen: boolean | null;
  on: LineActions;
  /** Who else is in the conversation, and how far they are. */
  others: string[];
  marks: Mark[];
}>;

/** What is done less often, behind one button. */
function More({ m, me, manages, people, on, act }: Omit<Props, 'all' | 'chosen' | 'others' | 'marks'> & { act: (path: string) => void }) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [at, setAt] = useState<HTMLElement | null>(null);
  const takeBack = async () => {
    if (!(await confirm({ title: 'Take this message back?', confirmLabel: 'Take back', destructive: true }))) return;
    await request(messageApi(org.slug, m.id), { method: 'DELETE' }).catch((e: unknown) => notifyError(errorMessage(e)));
  };
  const item = (label: string, run: () => void, color?: string) => <MenuItem key={label} sx={{ color }} onClick={() => { setAt(null); run(); }}>{label}</MenuItem>;
  return (
    <>
      <Button size="small" aria-haspopup="menu" onClick={(e) => setAt(e.currentTarget)}>{t('More')}</Button>
      <Menu anchorEl={at} open={Boolean(at)} onClose={() => setAt(null)}>
        {item(t('Copy'), () => void copyWords([m], people))}
        {item(t('Forward'), () => on.forward(m))}
        {item(t('Select'), () => on.choose(m))}
        {item(m.pinnedAt ? t('Unpin') : t('Pin'), () => act('/pin'))}
        {m.from === me && item(t('Edit'), () => on.edit(m))}
        {(m.from === me || manages) && item(t('Take back'), () => void takeBack(), 'error.main')}
      </Menu>
    </>
  );
}

export function MessageLine({ m, me, manages, people, all, chosen, on, others, marks }: Props) {
  const { org } = usePortal();
  const [picking, setPicking] = useState(false);
  const [allAt, setAllAt] = useState<HTMLElement | null>(null);
  const act = (path: string, body: unknown = {}) => void post(messageApi(org.slug, m.id, path), body).catch((e: unknown) => notifyError(errorMessage(e)));
  const reactWith = (emoji: string) => { setPicking(false); setAllAt(null); act('/reactions', { emoji }); };
  const link = cardLink(m.text);
  const answered = m.replyTo ? all.find((x) => x.id === m.replyTo) : undefined;
  const counts = m.reactions.reduce<Record<string, string[]>>((acc, r) => ({ ...acc, [r.emoji]: [...(acc[r.emoji] ?? []), r.by] }), {});
  const who = nameOf(people, m.from);
  return (
    <Box component="li" sx={{ listStyle: 'none', py: 0.75, display: 'flex', gap: 0.5, alignItems: 'flex-start' }} aria-label={`Message of ${who}`}>
      {chosen !== null && !m.deletedAt && <Checkbox size="small" checked={chosen} onChange={() => on.choose(m)} slotProps={{ input: { 'aria-label': t('Choose the message of {{who}}: {{words}}', { who, words: inShort(m).slice(0, 40) }) } }} />}
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <Typography variant="caption" color="text.secondary">
          {who} · {formatDateTime(m.at)}{m.pinnedAt ? ' · pinned' : ''}
          {m.from === me && !m.deletedAt && <Ticks m={m} others={others} marks={marks} people={people} />}
        </Typography>
        {m.forwardedFrom && <Typography variant="caption" color="text.secondary" sx={{ display: 'block', fontStyle: 'italic' }}>{t('Forwarded, first written by {{who}}', { who: nameOf(people, m.forwardedFrom) })}</Typography>}
        {answered && <Typography variant="caption" sx={{ display: 'block', pl: 1, borderLeft: 2, borderColor: 'divider' }}>{nameOf(people, answered.from)}: {inShort(answered).slice(0, 80) || 'taken back'}</Typography>}
        {m.deletedAt ? <Typography variant="body2" color="text.secondary">This message was taken back.</Typography> : (
          <>
            <Typography component="div" variant="body2" className="chat-words" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', fontWeight: m.mentions.includes(me) ? 600 : 400 }}>
              <Words text={m.text} />
              {m.editedAt && <Button size="small" sx={{ ml: 0.5, minWidth: 0, p: 0 }} onClick={() => on.edits(m)}>(edited)</Button>}
            </Typography>
            {link && <LinkPreview url={link} />}
            {m.place && <PlaceCard place={m.place} />}
            <MessageFiles files={m.files} />
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5, alignItems: 'center' }}>
              {Object.entries(counts).map(([emoji, by]) => (
                <Chip key={emoji} size="small" label={`${emoji} ${by.length}`} color={by.includes(me) ? 'primary' : 'default'} onClick={() => act('/reactions', { emoji })} aria-label={`${emoji} from ${by.map((b) => nameOf(people, b)).join(', ')}`} />
              ))}
              {chosen === null && (
                <>
                  <Button size="small" onClick={() => setPicking(!picking)}>React</Button>
                  <Button size="small" onClick={() => on.reply(m)}>Reply</Button>
                  <More m={m} me={me} manages={manages} people={people} on={on} act={act} />
                </>
              )}
            </Stack>
            {picking && (
              <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }} aria-label="Reactions">
                {REACTIONS.map((emoji) => <Button key={emoji} size="small" sx={{ minWidth: 36 }} onClick={() => reactWith(emoji)}>{emoji}</Button>)}
                <Button size="small" aria-haspopup="dialog" onClick={(e) => setAllAt(e.currentTarget)}>{t('All emoji')}</Button>
                <EmojiPicker anchor={allAt} onPick={reactWith} onClose={() => setAllAt(null)} />
              </Stack>
            )}
          </>
        )}
      </Box>
    </Box>
  );
}
