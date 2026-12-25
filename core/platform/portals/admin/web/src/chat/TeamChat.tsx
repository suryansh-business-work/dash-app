import {
  Card, errorMessage, FormCheckboxes, FormDialog, FormSwitch, FormText, formatDateTime, notifyError, notifySuccess, request,
  SectionHeader, t, useApi, useDebounced, useOrgStream, usePortal, useSchemaForm, y,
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
import { type ChatEvent, chatApi, inShort, type Mark, type Message, messageApi, nameOf, type Overview, type Person, post, statusOf, type Thread, threadApi, type ThreadPage, titleOf } from './api.ts';
import { useCalls } from './Call.tsx';
import { SettingsDialog, SIZES } from './ChatSettings.tsx';
import { Composer } from './Composer.tsx';
import { MessageLine } from './MessageLine.tsx';
import { StatusMenu, WithDot } from './Presence.tsx';
import { MOST } from './schema.ts';
import { chime } from './sounds.ts';
import { ForwardDialog, MOST_CHOSEN, SelectionBar } from './Selection.tsx';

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

function Conversation({ data, thread, typing, onChanged, onCall }: Readonly<{ data: Overview; thread: Thread; typing: string; onChanged: () => void; onCall: (video: boolean) => void }>) {
  const { org } = usePortal();
  const [before, setBefore] = useState<string | null>(null);
  const [replyTo, setReplyTo] = useState<Message | null>(null);
  const [editing, setEditing] = useState<Message | null>(null);
  const [history, setHistory] = useState<Message | null>(null);
  const [settings, setSettings] = useState(false);
  const [chosen, setChosen] = useState<string[] | null>(null);
  const [forwarding, setForwarding] = useState<Message[] | null>(null);
  const page = useApi<ThreadPage>(`${threadApi(org.slug, thread.id, '/messages')}${before ? `?before=${encodeURIComponent(before)}` : ''}`);
  const last = page.data?.messages.at(-1)?.id;
  const changed = useRef(onChanged);
  changed.current = onChanged;
  useEffect(() => {
    if (last && thread.joined) void post(threadApi(org.slug, thread.id, '/read')).then(() => changed.current(), Boolean);
  }, [last, thread.joined, thread.id, org.slug]);
  // Marks only grow, so those that came live are added to those of the page.
  const [heard, setHeard] = useState<Mark[]>([]);
  useOrgStream({
    'admin.chat': (d) => {
      const e = d as ChatEvent;
      if (e.thread !== thread.id || e.type === 'typing') return;
      if (e.type === 'mark') setHeard((all) => [...all.filter((k) => k.email !== e.mark!.email), e.mark!]);
      else page.reload();
    },
  });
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
  const marks = [...(page.data?.marks ?? []), ...heard];
  const others = thread.members.filter((x) => x !== data.me);
  const picked = messages.filter((m) => !m.deletedAt && chosen?.includes(m.id));
  const choose = (m: Message) => {
    const had = chosen ?? [];
    if (had.includes(m.id)) setChosen(had.filter((x) => x !== m.id));
    else if (had.length < MOST_CHOSEN) setChosen([...had, m.id]);
    else notifyError(t('Choose at most {{n}} messages at once.', { n: MOST_CHOSEN }));
  };
  const actions = { reply: setReplyTo, edit: setEditing, edits: setHistory, forward: (m: Message) => setForwarding([m]), choose };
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
        {thread.kind === 'direct' && <Typography variant="body2" color="text.secondary"><WithDot status={statusOf(data.people, thread.with)}>{thread.with}</WithDot></Typography>}
        {thread.topic && <Typography variant="body2" color="text.secondary">{thread.topic}</Typography>}
        {page.data && page.data.pinned.length > 0 && (
          <Box sx={{ p: 1, bgcolor: 'action.hover', borderRadius: 1 }}>
            <Typography variant="caption">Pinned</Typography>
            {page.data.pinned.map((p) => <Typography key={p.id} variant="body2">{nameOf(data.people, p.from)}: {inShort(p)}</Typography>)}
          </Box>
        )}
        {page.data?.more && <Button size="small" onClick={() => setBefore(messages[0]!.at)}>Earlier messages</Button>}
        {before && <Button size="small" onClick={() => setBefore(null)}>Newest messages</Button>}
        {page.data && messages.length === 0 && <Typography variant="body2" color="text.secondary">No message yet. Say hello.</Typography>}
        <Box component="ul" sx={{ p: 0, m: 0, maxHeight: 480, overflowY: 'auto', '& .chat-words': { fontSize: SIZES[data.settings.textSize] } }} aria-label="Messages">
          {messages.map((m) => (
            <MessageLine key={m.id} m={m} me={data.me} manages={data.manages} people={data.people} all={messages} chosen={chosen && chosen.includes(m.id)} on={actions} others={others} marks={marks} />
          ))}
        </Box>
        {typing && <Typography variant="caption" color="text.secondary">{nameOf(data.people, typing)} is writing…</Typography>}
        {chosen && <SelectionBar messages={picked} data={data} onForward={() => setForwarding(picked)} onDone={() => setChosen(null)} />}
        <Composer thread={thread} replyTo={replyTo} enterSends={data.settings.enterSends} onCancelReply={() => setReplyTo(null)} onSent={() => { setReplyTo(null); setBefore(null); page.reload(); onChanged(); }} />
      </Stack>
      {forwarding && <ForwardDialog messages={forwarding} data={data} onClose={() => setForwarding(null)} onDone={() => { setForwarding(null); setChosen(null); onChanged(); }} />}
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
          <ListItemText primary={inShort(m)} secondary={`${nameOf(people, m.from)} · ${formatDateTime(m.at)}`} />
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
  const [setting, setSetting] = useState(false);
  const [search, setSearch] = useState('');
  const [typing, setTyping] = useState<{ thread: string; by: string } | null>(null);
  const q = useDebounced(search.trim());
  const data = overview.data;
  const calls = useCalls(data?.me ?? '', data?.people ?? [], data?.settings.sounds);
  useOrgStream({
    'admin.chat': (d) => {
      const e = d as ChatEvent;
      if (e.type === 'typing') {
        if (e.by !== data?.me) setTyping({ thread: e.thread, by: e.by! });
        return;
      }
      // How far others are changes nothing in the list.
      if (e.type === 'mark') return;
      if (e.type === 'message') {
        setTyping(null);
        const mine = e.message?.from === data?.me || !data?.threads.some((x) => x.id === e.thread && x.joined);
        if (data?.settings.sounds && !mine) chime('message');
      }
      overview.reload();
    },
  }, { onResync: overview.reload });
  // What is listed here has arrived: the writers see it as delivered.
  const newest = data?.threads.map((x) => x.lastAt).sort().at(-1);
  useEffect(() => { if (newest) void post(chatApi(org.slug, '/received')).catch(Boolean); }, [newest, org.slug]);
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
            <StatusMenu status={data.status} onChanged={overview.reload} />
            <Button size="small" sx={{ alignSelf: 'flex-start' }} onClick={() => setSetting(true)}>{t('Chat settings')}</Button>
            <TextField size="small" label="Search messages" value={search} onChange={(e) => setSearch(e.target.value)} />
            {q.length >= 2 && <Found q={q} people={data.people} onOpen={(t) => { setSearch(''); setOpen(t); }} />}
            <TextField select size="small" label="Message someone" value="" onChange={(e) => void direct(e.target.value)}>
              {data.people.filter((p) => p.email !== data.me).map((p) => <MenuItem key={p.email} value={p.email}><WithDot status={p.status}>{nameOf(data.people, p.email)}</WithDot></MenuItem>)}
            </TextField>
            {data.threads.length === 0 && <Typography variant="body2" color="text.secondary">No conversation yet. Make a channel or message someone.</Typography>}
            <List dense aria-label="Conversations">
              {data.threads.map((t) => (
                <ListItemButton key={t.id} selected={t.id === open} onClick={() => setOpen(t.id)}>
                  <ListItemText
                    primary={t.kind === 'direct' ? <WithDot status={statusOf(data.people, t.with)}>{titleOf(t, data.people)}</WithDot> : `${titleOf(t, data.people)}${t.archived ? ' (archived)' : ''}`}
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
      {setting && <SettingsDialog settings={data.settings} onSaved={overview.reload} onClose={() => setSetting(false)} />}
      {making && <ChannelDialog people={data.people} me={data.me} onClose={() => setMaking(false)} onSaved={(t) => { overview.reload(); setOpen(t.id); }} />}
    </Stack>
  );
}
