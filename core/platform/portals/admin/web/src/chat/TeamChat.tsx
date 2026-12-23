import {
  Card, errorMessage, Form, FormCheckboxes, FormDialog, FormSubmit, FormSwitch, FormText, formatDateTime, notifyError, notifySuccess, request,
  SectionHeader, useApi, useConfirm, useDebounced, useOrgStream, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import List from '@mui/material/List';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';
import { type ChatEvent, chatApi, type Message, messageApi, nameOf, type Overview, type Person, post, REACTIONS, type Thread, threadApi, type ThreadPage, titleOf } from './api.ts';
import { useCalls } from './Call.tsx';

const MOST = 4000;
const textSchema = y.object({ text: y.string().trim().required('Write a message').max(MOST, `Keep it to ${MOST} characters`) });
const NAME = 'Name the channel in 2 to 60 characters';
const channelSchema = y.object({
  name: y.string().trim().required(NAME).min(2, NAME).max(60, NAME),
  topic: y.string().trim().default('').max(250, 'Keep the topic to 250 characters'),
  private: y.boolean().default(false),
  members: y.array(y.string().required()).default([]),
});

/** The whole thread as a text file. */
async function download(org: string, t: Thread) {
  try {
    const out = await request<{ name: string; text: string }>(threadApi(org, t.id, '/export'));
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([out.text], { type: 'text/plain' }));
    link.download = `${out.name.replace(/[^\w -]+/g, '').trim() || 'conversation'}.txt`;
    link.click();
    URL.revokeObjectURL(link.href);
  } catch (e) {
    notifyError(errorMessage(e));
  }
}

function ChannelDialog({ people, me, thread, onClose, onSaved }: Readonly<{ people: Person[]; me: string; thread?: Thread; onClose: () => void; onSaved: (t: Thread) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(channelSchema, {
    defaultValues: { name: thread?.name ?? '', topic: thread?.topic ?? '', private: false, members: [] as string[] },
    onSubmit: async (v) => {
      const saved = thread
        ? await request<Thread>(chatApi(org.slug, `/channels/${encodeURIComponent(thread.id)}`), { method: 'PUT', body: { name: v.name, topic: v.topic } })
        : await post<Thread>(chatApi(org.slug, '/channels'), v);
      notifySuccess(thread ? 'Channel saved.' : 'Channel made.');
      onSaved(saved);
      onClose();
    },
  });
  return (
    <FormDialog title={thread ? 'Channel settings' : 'New channel'} submitLabel={thread ? 'Save' : 'Make channel'} form={form} onClose={onClose}>
      <FormText name="name" label="Name" required />
      <FormText name="topic" label="Topic" hint="What the channel is for." />
      {!thread && <FormSwitch name="private" label="Private" hint="Only its members see a private channel." />}
      {!thread && <FormCheckboxes name="members" label="People in it" options={people.filter((p) => p.email !== me).map((p) => ({ value: p.email, label: p.name }))} />}
    </FormDialog>
  );
}

function EditDialog({ message, onClose }: Readonly<{ message: Message; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(textSchema, {
    defaultValues: { text: message.text },
    onSubmit: async ({ text }) => {
      await request(messageApi(org.slug, message.id), { method: 'PUT', body: { text } });
      onClose();
    },
  });
  return (
    <FormDialog title="Change the message" submitLabel="Save" form={form} onClose={onClose}>
      <FormText name="text" label="Message" required multiline minRows={2} />
    </FormDialog>
  );
}

function Edits({ message, onClose }: Readonly<{ message: Message; onClose: () => void }>) {
  const { org } = usePortal();
  const edits = useApi<{ edits: Array<{ text: string; at: string }> }>(messageApi(org.slug, message.id, '/edits')).data?.edits ?? [];
  return (
    <FormDialog title="Earlier wordings" submitLabel="Close" onSubmit={async () => onClose()} onClose={onClose}>
      {edits.map((e) => <Typography key={e.at} variant="body2">{formatDateTime(e.at)} · {e.text}</Typography>)}
    </FormDialog>
  );
}

function Composer({ thread, replyTo, onSent, onCancelReply }: Readonly<{ thread: Thread; replyTo: Message | null; onSent: () => void; onCancelReply: () => void }>) {
  const { org } = usePortal();
  const typed = useRef(0);
  const form = useSchemaForm(textSchema, {
    defaultValues: { text: '' },
    onSubmit: async ({ text }) => {
      await post(threadApi(org.slug, thread.id, '/messages'), { text, replyTo: replyTo?.id ?? null });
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
          <Typography variant="caption" sx={{ flex: 1 }}>Answering: {replyTo.text.slice(0, 80)}</Typography>
          <Button size="small" onClick={onCancelReply}>Cancel</Button>
        </Stack>
      )}
      <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
        <FormText name="text" label="Message" hint="Name someone with @ and their email." multiline maxRows={6} onChange={typing} />
        <FormSubmit busyLabel="Sending…">Send</FormSubmit>
      </Stack>
    </Form>
  );
}

function Line({ m, me, manages, people, all, onReply, onEdit, onEdits }: Readonly<{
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
      {answered && <Typography variant="caption" sx={{ display: 'block', pl: 1, borderLeft: 2, borderColor: 'divider' }}>{nameOf(people, answered.from)}: {answered.text.slice(0, 80) || 'taken back'}</Typography>}
      {m.deletedAt ? <Typography variant="body2" color="text.secondary">This message was taken back.</Typography> : (
        <>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', fontWeight: m.mentions.includes(me) ? 600 : 400 }}>
            {m.text}
            {m.editedAt && <Button size="small" sx={{ ml: 0.5, minWidth: 0, p: 0 }} onClick={onEdits}>(edited)</Button>}
          </Typography>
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

function Conversation({ data, thread, typing, onChanged, onCall }: Readonly<{ data: Overview; thread: Thread; typing: string; onChanged: () => void; onCall: (video: boolean) => void }>) {
  const { org } = usePortal();
  const [before, setBefore] = useState<string | null>(null);
  const [replyTo, setReplyTo] = useState<Message | null>(null);
  const [editing, setEditing] = useState<Message | null>(null);
  const [history, setHistory] = useState<Message | null>(null);
  const [settings, setSettings] = useState(false);
  const page = useApi<ThreadPage>(`${threadApi(org.slug, thread.id, '/messages')}${before ? `?before=${encodeURIComponent(before)}` : ''}`);
  const last = page.data?.messages.at(-1)?.id;
  const changed = useRef(onChanged);
  changed.current = onChanged;
  useEffect(() => {
    if (last && thread.joined) void post(threadApi(org.slug, thread.id, '/read')).then(() => changed.current(), Boolean);
  }, [last, thread.joined, thread.id, org.slug]);
  useOrgStream({ 'admin.chat': (d) => { if ((d as ChatEvent).thread === thread.id && (d as ChatEvent).type !== 'typing') page.reload(); } });
  const member = async (action: string) => {
    await post(chatApi(org.slug, `/channels/${encodeURIComponent(thread.id)}/members`), { action }).catch((e: unknown) => notifyError(errorMessage(e)));
    onChanged();
  };
  const archive = async () => {
    await request(chatApi(org.slug, `/channels/${encodeURIComponent(thread.id)}/archive`), { method: 'PUT', body: { archived: !thread.archived } }).catch((e: unknown) => notifyError(errorMessage(e)));
    onChanged();
  };
  const mayChange = thread.kind === 'channel' && (data.manages || thread.createdBy === data.me);
  const messages = page.data?.messages ?? [];
  return (
    <Card
      title={titleOf(thread, data.people)}
      action={(
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
          <Button size="small" onClick={() => onCall(false)}>Call</Button>
          <Button size="small" onClick={() => onCall(true)}>Video call</Button>
          <Button size="small" onClick={() => void download(org.slug, thread)}>Export</Button>
          {thread.kind === 'channel' && !thread.joined && <Button size="small" onClick={() => void member('join')}>Join</Button>}
          {thread.kind === 'channel' && thread.joined && <Button size="small" onClick={() => void member('leave')}>Leave</Button>}
          {mayChange && <Button size="small" onClick={() => setSettings(true)}>Settings</Button>}
          {mayChange && <Button size="small" onClick={() => void archive()}>{thread.archived ? 'Bring back' : 'Archive'}</Button>}
        </Stack>
      )}
    >
      <Stack spacing={1}>
        {thread.topic && <Typography variant="body2" color="text.secondary">{thread.topic}</Typography>}
        {page.data && page.data.pinned.length > 0 && (
          <Box sx={{ p: 1, bgcolor: 'action.hover', borderRadius: 1 }}>
            <Typography variant="caption">Pinned</Typography>
            {page.data.pinned.map((p) => <Typography key={p.id} variant="body2">{nameOf(data.people, p.from)}: {p.text}</Typography>)}
          </Box>
        )}
        {page.data?.more && <Button size="small" onClick={() => setBefore(messages[0]!.at)}>Earlier messages</Button>}
        {before && <Button size="small" onClick={() => setBefore(null)}>Newest messages</Button>}
        {page.data && messages.length === 0 && <Typography variant="body2" color="text.secondary">No message yet. Say hello.</Typography>}
        <Box component="ul" sx={{ p: 0, m: 0, maxHeight: 480, overflowY: 'auto' }} aria-label="Messages">
          {messages.map((m) => (
            <Line key={m.id} m={m} me={data.me} manages={data.manages} people={data.people} all={messages} onReply={() => setReplyTo(m)} onEdit={() => setEditing(m)} onEdits={() => setHistory(m)} />
          ))}
        </Box>
        {typing && <Typography variant="caption" color="text.secondary">{nameOf(data.people, typing)} is writing…</Typography>}
        <Composer thread={thread} replyTo={replyTo} onCancelReply={() => setReplyTo(null)} onSent={() => { setReplyTo(null); setBefore(null); page.reload(); onChanged(); }} />
      </Stack>
      {editing && <EditDialog message={editing} onClose={() => { setEditing(null); page.reload(); }} />}
      {history && <Edits message={history} onClose={() => setHistory(null)} />}
      {settings && <ChannelDialog people={data.people} me={data.me} thread={thread} onClose={() => setSettings(false)} onSaved={onChanged} />}
    </Card>
  );
}

function Found({ q, people, onOpen }: Readonly<{ q: string; people: Person[]; onOpen: (thread: string) => void }>) {
  const { org } = usePortal();
  const found = useApi<{ items: Message[] }>(`${chatApi(org.slug, '/search')}?q=${encodeURIComponent(q)}`);
  if (!found.data) return null;
  if (found.data.items.length === 0) return <Typography variant="body2" color="text.secondary">Nothing found.</Typography>;
  return (
    <List dense aria-label="Found messages">
      {found.data.items.map((m) => (
        <ListItemButton key={m.id} onClick={() => onOpen(m.thread)}>
          <ListItemText primary={m.text} secondary={`${nameOf(people, m.from)} · ${formatDateTime(m.at)}`} />
        </ListItemButton>
      ))}
    </List>
  );
}

/** Team chat: channels and direct conversations of the organization's people, live. */
export function TeamChat({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const overview = useApi<Overview>(chatApi(org.slug));
  const [open, setOpen] = useState<string | null>(null);
  const [making, setMaking] = useState(false);
  const [search, setSearch] = useState('');
  const [typing, setTyping] = useState<{ thread: string; by: string } | null>(null);
  const q = useDebounced(search.trim());
  const data = overview.data;
  const calls = useCalls(data?.me ?? '', data?.people ?? []);
  useOrgStream({
    'admin.chat': (d) => {
      const e = d as ChatEvent;
      if (e.type === 'typing') {
        if (e.by !== data?.me) setTyping({ thread: e.thread, by: e.by! });
        return;
      }
      if (e.type === 'message') setTyping(null);
      overview.reload();
    },
  }, { onResync: overview.reload });
  const direct = async (email: string) => {
    try {
      const t = await post<Thread>(chatApi(org.slug, '/direct'), { email });
      overview.reload();
      setOpen(t.id);
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  if (overview.error && !data) return <Typography color="error">{overview.error.message}</Typography>;
  if (!data) return <Typography aria-busy>Loading…</Typography>;
  const thread = data.threads.find((t) => t.id === open);
  const online = (t: Thread) => t.kind === 'direct' && data.people.find((p) => p.email === t.with)?.online;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Talk with the people of your organization in channels and direct messages, and call them with sound or video. Only the people of a conversation read it."
        actions={<Button variant="contained" onClick={() => setMaking(true)}>New channel</Button>}
      />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: '320px minmax(0, 1fr)' }, alignItems: 'start' }}>
        <Card title="Conversations">
          <Stack spacing={1}>
            <TextField size="small" label="Search messages" value={search} onChange={(e) => setSearch(e.target.value)} />
            {q.length >= 2 && <Found q={q} people={data.people} onOpen={(t) => { setSearch(''); setOpen(t); }} />}
            <TextField select size="small" label="Message someone" value="" onChange={(e) => void direct(e.target.value)}>
              {data.people.filter((p) => p.email !== data.me).map((p) => <MenuItem key={p.email} value={p.email}>{nameOf(data.people, p.email)}{p.online ? ' · here' : ''}</MenuItem>)}
            </TextField>
            {data.threads.length === 0 && <Typography variant="body2" color="text.secondary">No conversation yet. Make a channel or message someone.</Typography>}
            <List dense aria-label="Conversations">
              {data.threads.map((t) => (
                <ListItemButton key={t.id} selected={t.id === open} onClick={() => setOpen(t.id)}>
                  <ListItemText
                    primary={`${titleOf(t, data.people)}${online(t) ? ' ●' : ''}${t.archived ? ' (archived)' : ''}`}
                    secondary={t.lastText || (t.joined ? 'No message yet' : 'Not joined')}
                  />
                  {t.unread > 0 && <Chip size="small" color="primary" label={t.unread} aria-label={`${t.unread} unread`} />}
                </ListItemButton>
              ))}
            </List>
          </Stack>
        </Card>
        {thread ? (
          <Conversation key={thread.id} data={data} thread={thread} typing={typing?.thread === thread.id ? typing.by : ''} onChanged={overview.reload} onCall={(video) => void calls.start(thread.id, video)} />
        ) : <Typography variant="body2" color="text.secondary">Choose a conversation.</Typography>}
      </Box>
      {calls.window}
      {making && <ChannelDialog people={data.people} me={data.me} onClose={() => setMaking(false)} onSaved={(t) => { overview.reload(); setOpen(t.id); }} />}
    </Stack>
  );
}
