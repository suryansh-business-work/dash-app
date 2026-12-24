/**
 * Live chat: the agents' inbox. Chats waiting for someone, the ones being answered and the closed ones on the left,
 * with a search; the open chat (`?chat=<id>`) on the right with its messages and files, a reply box and the actions:
 * pick it up, close, reopen with a reason, turn it into a ticket, write down who the visitor is, get the transcript.
 * New messages appear by themselves, a visitor who starts waiting is heard, and a visitor on the help page or on the
 * organization's own site shows as online, typing, and having read what we wrote.
 */
import {
  Card, errorMessage, type FileValue, Form, formatDateTime, FormDialog, FormSubmit, FormText, type RecordEvent, type RecordPage, SectionHeader, useApi, useDebounced, useOrgStream,
  usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Badge from '@mui/material/Badge';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import { useEffect, useRef, useState } from 'react';
import { chatAction, chatPath, listPath, nameVisitor, num, reopenChat, sayTyping, sendChatMessage, str, type ChatDetail } from './api.ts';
import { CannedPicker } from './CannedReplies.tsx';
import { Attach, ByDay, Chip, Empty, filesOf, Loading, Message, Problem, useParam, wasRead } from './common.tsx';
import { chime, useLiveReload } from './live.ts';
import { replySchema, visitorSchema } from './schemas.ts';
import { ReopenDialog } from './Tickets.tsx';
import { TranscriptMenu } from './Transcript.tsx';

/** Live updates do the work; this only covers a browser whose live connection is blocked. */
const REFRESH_MS = 60_000;
/** The visitor's "typing" fades after this without news; ours is told again this often. */
const TYPING_MS = 8_000;
const TELL_MS = 3_000;

/** Whether the visitor of chat `id` is typing: what the chat said when it was read, then what is heard live. */
function useVisitorTyping(id: string, read: ChatDetail | null): boolean {
  const [typing, setTyping] = useState(false);
  useEffect(() => setTyping(read?.presence?.typing === true), [read]);
  useOrgStream({
    'support.chat-typing': (data) => {
      const e = data as { chat: string; typing: boolean };
      if (e.chat === id) setTyping(e.typing);
    },
  });
  useEffect(() => {
    if (!typing) return undefined;
    const timer = setTimeout(() => setTyping(false), TYPING_MS);
    return () => clearTimeout(timer);
  }, [typing]);
  return typing;
}

/** Reloads `reload` every `ms` while the page is open. */
function useEvery(reload: () => void, ms: number) {
  useEffect(() => {
    const timer = setInterval(reload, ms);
    return () => clearInterval(timer);
  }, [reload, ms]);
}

export function LiveChat({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [status, setStatus] = useState<'waiting' | 'active' | 'closed'>('waiting');
  const [open, setOpen] = useParam('chat');
  const [q, setQ] = useState('');
  const list = useApi<RecordPage>(listPath(org.slug, 'chats', { status }, useDebounced(q), { field: 'lastMessageAt', dir: 'desc' }));
  useLiveReload(['chats'], list.reload);
  useOrgStream({
    record: (data) => {
      const e = data as RecordEvent;
      if (e.module === 'chats' && e.action === 'created') chime();
    },
  });
  useEvery(list.reload, REFRESH_MS);

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Visitors chatting with the team right now." />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '320px 1fr' }, alignItems: 'start' }}>
        <Card>
          <Tabs value={status} onChange={(_, s: 'waiting' | 'active' | 'closed') => setStatus(s)} variant="fullWidth" aria-label="Chats by status">
            <Tab value="waiting" label="Waiting" />
            <Tab value="active" label="Active" />
            <Tab value="closed" label="Closed" />
          </Tabs>
          <TextField label="Search chats" value={q} onChange={(e) => setQ(e.target.value)} size="small" fullWidth sx={{ mt: 1.5 }} placeholder="Visitor, email or chat number" />
          {list.error && !list.data ? <Problem error={list.error} retry={list.reload} /> : list.loading && !list.data ? <Loading /> : !list.data?.items.length ? (
            <Empty>No {status} chats.</Empty>
          ) : (
            <List dense aria-label="Chats">
              {list.data?.items.map((c) => (
                <ListItem key={c.id} disablePadding>
                  <ListItemButton selected={c.id === open} onClick={() => setOpen(c.id)}>
                    <ListItemText
                      primary={
                        <Badge color="error" badgeContent={num(c.values.unread) ?? 0} max={99}>
                          <span>{str(c.values.visitor)}</span>
                        </Badge>
                      }
                      secondary={`${c.values.withAi === true ? 'AI is answering · ' : ''}${str(c.values.lastMessage)}${str(c.values.agent) ? ` · ${c.values.status === 'waiting' ? 'for ' : ''}${str(c.values.agent)}` : ''}`}
                    />
                  </ListItemButton>
                </ListItem>
              ))}
            </List>
          )}
        </Card>
        {open ? <ChatPane key={open} id={open} onChanged={list.reload} /> : <Card><Empty>Pick a chat to answer it.</Empty></Card>}
      </Box>
    </Stack>
  );
}

export function ChatPane({ id, onChanged }: Readonly<{ id: string; onChanged: () => void }>) {
  const { org, session } = usePortal();
  const loaded = useApi<ChatDetail>(chatPath(org.slug, id));
  const [fresh, setFresh] = useState<ChatDetail | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [acting, setActing] = useState(false);
  const [reopening, setReopening] = useState(false);
  const [naming, setNaming] = useState(false);
  const told = useRef(0);
  const typing = useVisitorTyping(id, loaded.data);
  const form = useSchemaForm(replySchema('Message text or attachment required'), {
    defaultValues: { body: '', attachments: [] as FileValue[] },
    onSubmit: async ({ body, attachments }) => {
      setFresh(await sendChatMessage(org.slug, id, body, attachments));
      onChanged();
      form.reset();
    },
  });
  const busy = acting || form.busy;
  useEvery(loaded.reload, REFRESH_MS);
  useLiveReload(['chats', 'chat-messages'], loaded.reload, (e) => e.module === 'chat-messages' || e.id === id);
  useEffect(() => setFresh(null), [loaded.data]);

  const data = fresh ?? loaded.data;
  const unread = num(data?.chat.values.unread) ?? 0;
  useEffect(() => {
    if (unread > 0) void chatAction(org.slug, id, 'read').then(onChanged, () => undefined);
  }, [unread, org.slug, id, onChanged]);

  if (!data) return <Card>{loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />}</Card>;
  const v = data.chat.values;
  const status = str(v.status);

  const act = async (run: () => Promise<ChatDetail>) => {
    setProblem(null);
    setActing(true);
    try {
      setFresh(await run());
      onChanged();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setActing(false);
    }
  };
  const tellTyping = () => {
    if (!data.presence || Date.now() - told.current < TELL_MS) return;
    told.current = Date.now();
    void sayTyping(org.slug, id).catch(() => undefined);
  };

  return (
    <Card
      title={`${str(v.chatNo) || 'Chat'} · ${str(v.visitor)}`}
      action={
        <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
          <Chip value={status} />
          {data.presence?.online && <Chip value="online" />}
          {(!str(v.agent) || status === 'waiting') && status !== 'closed' && <Button size="small" disabled={busy} onClick={() => void act(() => chatAction(org.slug, id, 'claim'))}>Pick up</Button>}
          {status !== 'closed' && <Button size="small" disabled={busy} onClick={() => void act(() => chatAction(org.slug, id, 'close'))}>Close</Button>}
          {status === 'closed' && <Button size="small" disabled={busy} onClick={() => setReopening(true)}>Reopen</Button>}
          {!str(v.ticket) && <Button size="small" disabled={busy} onClick={() => void act(() => chatAction(org.slug, id, 'ticket'))}>Make a ticket</Button>}
          <Button size="small" disabled={busy} onClick={() => setNaming(true)}>Visitor</Button>
          {(str(v.email) || str(v.phone)) && !str(v.customerAt) && <Button size="small" disabled={busy} onClick={() => void act(() => chatAction(org.slug, id, 'customer'))}>Add to CRM</Button>}
          <TranscriptMenu path={chatPath(org.slug, id)} email={str(v.email)} />
        </Stack>
      }
    >
      <Stack spacing={1}>
        {problem && <Alert severity="error">{problem}</Alert>}
        {str(v.ticket) && <Alert severity="info">Followed up as a ticket{data.ticket ? ` (${str(data.ticket.values.ticketNo)})` : ''}.</Alert>}
        {str(v.customerAt) && <Alert severity="info">Sent to CRM as a customer on {formatDateTime(str(v.customerAt))}.</Alert>}
        {v.withAi === true && <Alert severity="info">AI is answering this visitor from the FAQs and articles. Pick the chat up, or answer, to take over.</Alert>}
        {num(v.rating) !== null && <Alert severity="info">The visitor rated this chat {num(v.rating)}/5{str(v.feedback) ? `: ${str(v.feedback)}` : ''}.</Alert>}
        {[str(v.email), str(v.phone), str(v.pageUrl)].filter(Boolean).length > 0 && (
          <Box sx={{ typography: 'caption', color: 'text.secondary' }}>{[str(v.email), str(v.phone), str(v.pageUrl)].filter(Boolean).join(' · ')}</Box>
        )}
        <Stack spacing={1} sx={{ maxHeight: 480, overflowY: 'auto', py: 1 }} aria-label="Messages">
          {data.messages.length === 0 ? <Empty>No messages yet.</Empty> : <ByDay items={data.messages} at={(m) => m.createdAt}>{(m) => {
            const role = str(m.values.role);
            const kind = role === 'system' ? 'system' : role === 'visitor' ? 'theirs' : 'mine';
            const who = role === 'agent' && str(m.values.authorEmail) === session.user.email ? 'You' : str(m.values.author);
            return <Message who={who} when={formatDateTime(m.createdAt)} body={str(m.values.body) || 'Attachment'} kind={kind} files={filesOf(m.values.attachments)} read={role === 'agent' && wasRead(m.createdAt, v.visitorReadAt)} />;
          }}</ByDay>}
        </Stack>
        {data.closesAt && <Box sx={{ typography: 'caption', color: 'text.secondary' }}>Closes by itself on {formatDateTime(data.closesAt)} when nobody writes.</Box>}
        <Box role="status" sx={{ typography: 'caption', color: 'text.secondary' }}>{typing ? `${str(v.visitor)} is typing…` : ''}</Box>
        <Form form={form} spacing={1}>
          <FormText name="body" label="Message" size="small" multiline minRows={2} onChange={tellTyping} hint={str(v.agent) && status !== 'waiting' ? undefined : 'Answering picks the chat up for you.'} />
          <Attach module="chat-messages" />
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            <FormSubmit busyLabel="Send" disabled={busy}>Send</FormSubmit>
            <CannedPicker disabled={busy} onPick={(words) => form.setValue('body', [form.getValues('body').trim(), words].filter(Boolean).join('\n\n'), { shouldDirty: true })} />
          </Stack>
        </Form>
      </Stack>
      {naming && (
        <VisitorDialog
          values={v}
          onClose={() => setNaming(false)}
          onSubmit={async (who) => {
            setFresh(await nameVisitor(org.slug, id, who));
            onChanged();
            setNaming(false);
          }}
        />
      )}
      {reopening && (
        <ReopenDialog
          title="Reopen chat"
          onClose={() => setReopening(false)}
          onSubmit={async (reason) => {
            setFresh(await reopenChat(org.slug, id, reason));
            onChanged();
            setReopening(false);
          }}
        />
      )}
    </Card>
  );
}

type Who = { visitor: string; email: string; phone: string };

/** Who the visitor is, as the agent learned it. With an email or a phone the chat joins that customer's history. */
function VisitorDialog({ values, onClose, onSubmit }: Readonly<{ values: Record<string, unknown>; onClose: () => void; onSubmit: (who: Who) => Promise<void> }>) {
  const form = useSchemaForm(visitorSchema, { defaultValues: { visitor: str(values.visitor), email: str(values.email), phone: str(values.phone) }, onSubmit });
  return (
    <FormDialog form={form} title="Who is this visitor?" description="With an email or a phone, this chat joins the customer's history." onClose={onClose}>
      <FormText name="visitor" label="Name" size="small" />
      <FormText name="email" label="Email" size="small" />
      <FormText name="phone" label="Phone" size="small" />
    </FormDialog>
  );
}
