/** One chat: its messages, what is on its way, whose it is, and the box to answer in. */
import {
  Form, FormDialog, FormSubmit, FormSwitch, FormText, request, StaffPicker, StatusChip, useApi, usePolling, usePortal, useSchemaForm, withQuery,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Link from '@mui/material/Link';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useRef, useState } from 'react';
import { Loading, networkName, Problem, useRun } from '../common.tsx';
import { Picture } from '../planner/Composer.tsx';
import { messageSchema, placeSchema } from '../schemas.ts';
import { PersonPanel } from './PersonPanel.tsx';
import { Emojis } from './Emojis.tsx';
import {
  changeChat, chatPath, decideAction, draftReplies, LANGUAGES, personName, sendMessage, social, when, type Action, type ChatChange, type Drafts, type Message, type Saved, type Thread,
} from './api.ts';

const LEADS: Record<string, string> = { hot: 'Hot', warm: 'Warm', cold: 'Cold' };

export function ChatThread({ id, onBack, onChange }: Readonly<{ id: string; onBack: () => void; onChange: () => void }>) {
  const { org } = usePortal();
  const path = chatPath(org.slug, id);
  const thread = useApi<Thread>(path);
  const [older, setOlder] = useState<{ messages: Message[]; more: boolean } | null>(null);
  const [busy, run] = useRun();
  const [person, setPerson] = useState(false);
  const end = useRef<HTMLDivElement | null>(null);
  const t = thread.data;
  const reload = () => {
    thread.reload();
    onChange();
  };
  usePolling(thread.reload, { intervalMs: 6000 });

  const unread = t?.chat.unread ?? 0;
  const last = t?.messages.at(-1)?.id;
  useEffect(() => {
    end.current?.scrollIntoView?.({ block: 'nearest' });
  }, [last]);
  const seen = useRef(reload);
  seen.current = reload;
  useEffect(() => {
    // Who looks at it has read it; when that cannot be written down, it only stays unread.
    if (unread > 0) changeChat(org.slug, id, { read: true }).then(() => seen.current(), () => undefined);
  }, [org.slug, id, unread]);

  if (!t) return thread.error ? <Problem error={thread.error} retry={thread.reload} /> : <Loading />;
  const change = (body: ChatChange, done: string) => run(() => changeChat(org.slug, id, body), done).then(reload);
  // What was read further back stays, also when new messages push the oldest ones out of the thread's answer.
  const messages = [...new Map([...(older?.messages ?? []), ...t.messages].map((m) => [m.id, m])).values()];
  const earlier = () => run(async () => {
    const back = await request<Thread>(withQuery(path, `before=${messages[0]!.at}`));
    setOlder({ messages: [...back.messages, ...messages], more: back.more });
  });
  return (
    <Paper variant="outlined" component="section" aria-label={`Chat with ${personName(t.chat)}`} sx={{ p: { xs: 1.5, sm: 2 } }}>
      <Stack spacing={2}>
        <Head thread={t} busy={busy} onBack={onBack} onPerson={() => setPerson(true)} change={change} />
        <Box role="log" aria-label="Messages" tabIndex={0} sx={{ maxHeight: { xs: '55vh', md: '52vh' }, overflowY: 'auto', px: 0.5 }}>
          <Stack spacing={1}>
            {(older ?? t).more && <Button onClick={earlier} disabled={busy}>Show earlier messages</Button>}
            {messages.map((m) => <Bubble key={m.id} message={m} />)}
            {t.pending.map((a) => <OnItsWay key={a.id} action={a} onDone={reload} />)}
            <div ref={end} />
          </Stack>
        </Box>
        <Window thread={t} />
        {t.ready && t.window !== 'closed' && <Composer thread={t} onSent={reload} />}
        {person && <PersonPanel id={id} onClose={() => setPerson(false)} onChange={reload} />}
      </Stack>
    </Paper>
  );
}

function Head({ thread: { chat, account }, busy, onBack, onPerson, change }: Readonly<{ thread: Thread; busy: boolean; onBack: () => void; onPerson: () => void; change: (body: ChatChange, done: string) => void }>) {
  const done = chat.status === 'done';
  return (
    <Stack spacing={1.5}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', rowGap: 1 }}>
        <Button onClick={onBack} sx={{ display: { md: 'none' } }}>All chats</Button>
        <Box sx={{ flex: 1, minWidth: 160 }}>
          <Typography variant="h6" component="h2">{personName(chat)}</Typography>
          <Typography variant="body2" color="text.secondary">{[chat.handle && `@${chat.handle.replace(/^@/, '')}`, networkName(chat.network), account].filter(Boolean).join(' · ')}</Typography>
        </Box>
        {done && <StatusChip label="Done" tone="good" />}
        <Button onClick={onPerson}>Person{chat.judged ? ` (${chat.judged.score})` : ''}</Button>
        <Button variant="outlined" disabled={busy} onClick={() => change({ status: done ? 'open' : 'done' }, done ? 'Chat opened again.' : 'Chat marked as done.')}>{done ? 'Open again' : 'Mark done'}</Button>
      </Stack>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', sm: '1.4fr 1fr' }, alignItems: 'start' }}>
        <StaffPicker label="Who takes care of it" value={chat.assignee} onChange={(m) => change({ assignee: m?.email ?? '' }, m ? 'Chat given to them.' : 'Nobody has this chat now.')} />
        <TextField select label="Lead" value={chat.lead ?? ''} onChange={(e) => change({ lead: e.target.value }, 'Lead saved.')} helperText={chat.leadReason || undefined} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          <MenuItem value="">Not judged</MenuItem>
          {Object.entries(LEADS).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
      </Box>
      {chat.paused
        ? <Alert severity="info" action={<Button color="inherit" size="small" disabled={busy} onClick={() => change({ ai: true }, 'AI may answer here again.')}>Let AI answer again</Button>}>AI is paused in this chat. {chat.paused}</Alert>
        : <div><Button size="small" disabled={busy} onClick={() => change({ ai: false }, 'AI is paused in this chat.')}>Pause AI in this chat</Button></div>}
      <FormControlLabel control={<Switch checked={chat.stopped} disabled={busy} onChange={(_, stopped) => change({ stopped }, stopped ? 'This person gets no automatic messages.' : 'Automatic messages are allowed again.')} />} label="No automatic messages to this person" />
    </Stack>
  );
}

const bubble = (out: boolean) => ({
  alignSelf: out ? 'flex-end' : 'flex-start', maxWidth: '85%', px: 1.5, py: 1, borderRadius: 2, overflowWrap: 'anywhere', whiteSpace: 'pre-wrap',
  bgcolor: out ? 'action.selected' : 'background.default', border: 1, borderColor: 'divider',
});

function Bubble({ message: m }: Readonly<{ message: Message }>) {
  const by = m.auto ? 'sent by itself' : m.sender;
  return (
    <Box sx={bubble(m.out)}>
      {m.files.map((f) => (f.kind === 'image'
        ? <Link key={f.url} href={f.url} target="_blank" rel="noopener noreferrer"><Box component="img" src={f.url} alt="Picture in the chat" loading="lazy" referrerPolicy="no-referrer" sx={{ display: 'block', maxWidth: '100%', maxHeight: 260, borderRadius: 1, mb: 0.5 }} /></Link>
        : <Link key={f.url} href={f.url} target="_blank" rel="noopener noreferrer" sx={{ display: 'block' }}>Open the {f.kind || 'file'}</Link>))}
      {m.text && <Typography variant="body1">{m.text}</Typography>}
      <Typography variant="caption" color="text.secondary">{[m.out ? 'You' : 'They', by, when(m.at)].filter(Boolean).join(' · ')}</Typography>
    </Box>
  );
}

const STATES: Record<string, string> = { asking: 'Waits for the yes of an owner or admin', rejected: 'Not approved', sending: 'Being sent', failed: 'Not sent', waiting: 'Waits for your yes', scheduled: 'Goes out by itself soon' };

/** A message that is not in the chat yet; an automatic one can be sent or dropped here. */
function OnItsWay({ action: a, onDone }: Readonly<{ action: Action; onDone: () => void }>) {
  const { org } = usePortal();
  const [busy, run] = useRun();
  const decide = (yes: boolean) => run(() => decideAction(org.slug, a.id, yes), yes ? 'Sent on its way.' : 'Dropped.').then(onDone);
  return (
    <Box sx={{ ...bubble(true), borderStyle: 'dashed' }}>
      {a.text && <Typography variant="body1">{a.text}</Typography>}
      <Typography variant="caption" color={a.state === 'failed' || a.state === 'rejected' ? 'error' : 'text.secondary'}>{STATES[a.state]}{a.error && `: ${a.error}`}</Typography>
      {(a.state === 'waiting' || a.state === 'scheduled') && (
        <Stack direction="row" spacing={1}>
          <Button size="small" disabled={busy} onClick={() => decide(true)}>Send now</Button>
          <Button size="small" color="inherit" disabled={busy} onClick={() => decide(false)}>Drop</Button>
        </Stack>
      )}
    </Box>
  );
}

function Window({ thread: t }: Readonly<{ thread: Thread }>) {
  if (!t.ready) return <Alert severity="warning">This account cannot send direct messages now. Look at its connection in the Integrations portal.</Alert>;
  if (t.window === 'closed') return <Alert severity="info">The network takes an answer only within 24 hours of the person’s last message. They have to write again first.</Alert>;
  if (t.window === 'late') return <Alert severity="info">More than 24 hours have passed. Only a person may answer now, up to 7 days after their last message.</Alert>;
  return null;
}

export const mapLink = (place: string): string => `https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(place)}`;

function Composer({ thread: { chat, limit }, onSent }: Readonly<{ thread: Thread; onSent: () => void }>) {
  const { org } = usePortal();
  const saved = useApi<{ replies: Saved[] }>(social(org.slug, 'replies'));
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  const [language, setLanguage] = useState('');
  const [placing, setPlacing] = useState(false);
  const [drafts, setDrafts] = useState<Drafts | null>(null);
  const [busy, run] = useRun();
  const form = useSchemaForm(useMemo(() => messageSchema(limit), [limit]), {
    defaultValues: { text: '', picture: '', track: false },
    onSubmit: async (v) => {
      await sendMessage(org.slug, chat.id, v);
      form.reset({ text: '', picture: '', track: v.track });
      setDrafts(null);
      onSent();
    },
  });
  const text = form.watch('text');
  const put = (v: string) => form.setValue('text', v, { shouldDirty: true, shouldValidate: true });
  const box = useRef<HTMLDivElement>(null);
  /** Puts an emoji where the cursor is. */
  const insert = (emoji: string) => {
    const at = box.current!.querySelector('textarea')!.selectionStart;
    put(text.slice(0, at) + emoji + text.slice(at));
  };
  const suggest = () => run(async () => {
    setDrafts(await draftReplies(org.slug, chat.id, text.trim(), language));
    onSent();
  });
  const replies = saved.data?.replies ?? [];
  return (
    <Form form={form} label="Answer">
      {drafts && (
        <Stack spacing={1} role="group" aria-label="Suggested replies">
          {drafts.replies.map((r) => (
            <Button key={r} variant="outlined" onClick={() => put(r)} sx={{ justifyContent: 'flex-start', textAlign: 'left', textTransform: 'none' }}>{r}</Button>
          ))}
        </Stack>
      )}
      <Box ref={box}><FormText name="text" label="Your message" hint={`${text.trim().length} / ${limit}. {name}, {first_name}, {handle} and {business} are filled in.`} multiline minRows={2} /></Box>
      <Picture address={form.watch('picture')} field={<FormText name="picture" label="Picture (web address)" hint="Optional. A public address that starts with https://" />} onPicked={(address) => form.setValue('picture', address, { shouldValidate: true })} />
      {/https?:\/\//.test(text) && <FormSwitch name="track" label="Say when links are opened" hint="Each address becomes a short link made for this chat. See the opens under Person." />}
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', rowGap: 1 }}>
        <FormSubmit>Send</FormSubmit>
        <Button onClick={suggest} disabled={busy}>{busy ? 'Reading the chat…' : 'Suggest replies'}</Button>
        <TextField select size="small" label="Suggest in" value={language} onChange={(e) => setLanguage(e.target.value)} sx={{ minWidth: 150 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          <MenuItem value="">Their language</MenuItem>
          {LANGUAGES.map((l) => <MenuItem key={l} value={l}>{l}</MenuItem>)}
        </TextField>
        <Button onClick={(e) => setMenu(e.currentTarget)} aria-haspopup="menu">Saved replies</Button>
        <Button onClick={() => setPlacing(true)}>Add a location</Button>
        <Emojis onPick={insert} />
      </Stack>
      <Menu anchorEl={menu} open={Boolean(menu)} onClose={() => setMenu(null)}>
        {replies.length === 0 && <MenuItem disabled>No saved replies yet</MenuItem>}
        {replies.map((r) => (
          <MenuItem key={r.id} onClick={() => { put(r.text); form.setValue('picture', r.picture); setMenu(null); }}>{r.title}</MenuItem>
        ))}
      </Menu>
      {placing && <PlaceDialog onClose={() => setPlacing(false)} onPick={(link) => { put([text.trim(), link].filter(Boolean).join('\n')); setPlacing(false); }} />}
    </Form>
  );
}

function PlaceDialog({ onClose, onPick }: Readonly<{ onClose: () => void; onPick: (link: string) => void }>) {
  const form = useSchemaForm(placeSchema, { defaultValues: { place: '' }, onSubmit: ({ place }) => onPick(mapLink(place)) });
  return (
    <FormDialog title="Add a location" description="The message gets a link that opens the place on a map." submitLabel="Add" onClose={onClose} form={form}>
      <FormText name="place" label="Name or address" autoFocus />
    </FormDialog>
  );
}
