/** Live chats: who wrote, the whole conversation as it goes on, and taking it over from the bot and giving it back. */
import {
  Empty, errorMessage, KeyValues, Loading, notifyError, Problem, ScrollBox, SectionHeader, sectionPath, StatusChip, useApi, useDebounced, useOrgStream, usePortal,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Badge from '@mui/material/Badge';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';
import { Link as RouterLink, useSearchParams } from 'react-router-dom';
import {
  cancelRun, olderLines, paths, pauseChat, releaseChat, replyInChat, type BusinessNumber, type Chat, type ChatDetail, type ChatPage, type Line, type Reply,
} from './api.ts';
import { count, numberName, RunChip, str, Transcript, when } from './common.tsx';
import { MEDIA } from './flowKinds.tsx';
import { TemplateFields, type TemplateChoice } from './TemplateFields.tsx';
import { AlertSwitches, waitsWhy } from './Waiting.tsx';

const VIEWS: Array<[string, string]> = [['all', 'All'], ['waiting', 'Waiting for a person'], ['quiet', 'With a person'], ['bot', 'With a bot']];
const WHY: Record<string, string> = {
  handover: 'A bot gave this chat to a person', person: 'A person answered', paused: 'Bots are paused here', limit: 'Too many bot messages in a short time',
};
const nameOf = (c: Chat) => c.name || c.phone;

/** Why bots are quiet here, by whom and until when. */
export function quietLine(c: Chat): string {
  const by = c.quietBy ? ` (${c.quietBy})` : '';
  const until = c.quietUntil ? `until ${when(c.quietUntil)}` : 'until the chat is given back';
  return `${WHY[c.quietWhy]}${by}. Bots stay quiet ${until}.`;
}

const PAUSES: Array<[number, string]> = [[1, '1 hour'], [4, '4 hours'], [24, '1 day'], [72, '3 days'], [0, 'Until it is given back']];

const NO_TEMPLATE: TemplateChoice = { template: '', params: '', url: '' };

type Act = (what: () => Promise<ChatDetail>) => Promise<boolean>;

/** Where a person writes: free text, a file, or (when WhatsApp allows nothing else) an approved template. */
function Composer({ chat, quietHours, busy, act }: Readonly<{ chat: Chat; quietHours: number; busy: boolean; act: Act }>) {
  const { org } = usePortal();
  const open = chat.freeTextUntil !== null;
  const [wanted, setWanted] = useState('text');
  const [text, setText] = useState('');
  const [template, setTemplate] = useState(NO_TEMPLATE);
  const [file, setFile] = useState({ mediaUrl: '', mediaType: 'image' });
  const kind = open ? wanted : 'template';
  const ready = kind === 'text' ? text.trim() : kind === 'media' ? file.mediaUrl.trim() : template.template.trim();
  const quiet = quietHours > 0 ? `Bots stay quiet here for ${quietHours} h after you answer.` : 'Bots stay quiet here until you give the chat back.';
  const send = async () => {
    const reply: Reply = kind === 'template'
      ? { text: template.params, template: template.template.trim(), ...(template.url.trim() && { mediaUrl: template.url.trim() }) }
      : { text, ...(kind === 'media' && file) };
    if (await act(() => replyInChat(org.slug, chat.id, reply))) {
      setText('');
      setTemplate(NO_TEMPLATE);
      setFile({ ...file, mediaUrl: '' });
    }
  };
  return (
    <Stack component="form" aria-label="Answer" spacing={1} onSubmit={(e) => { e.preventDefault(); void send(); }}>
      {!open && <Alert severity="info">Their last message is more than 24 hours old, so WhatsApp only allows an approved template.</Alert>}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <TextField select size="small" label="Send" value={kind} disabled={!open} onChange={(e) => setWanted(e.target.value)} sx={{ minWidth: 130 }}>
          <MenuItem value="text">A message</MenuItem>
          <MenuItem value="media">A file</MenuItem>
          <MenuItem value="template">A template</MenuItem>
        </TextField>
        {kind === 'template' && <TemplateFields value={template} onChange={setTemplate} help={quiet} />}
        {kind === 'media' && (
          <>
            <TextField select size="small" label="Kind of file" value={file.mediaType} onChange={(e) => setFile({ ...file, mediaType: e.target.value })} sx={{ minWidth: 120 }}>
              {MEDIA.map(([v, l]) => <MenuItem key={v} value={v}>{l}</MenuItem>)}
            </TextField>
            <TextField size="small" label="Address of the file" placeholder="https://" value={file.mediaUrl} onChange={(e) => setFile({ ...file, mediaUrl: e.target.value })} sx={{ flexGrow: 1 }} />
          </>
        )}
      </Stack>
      {kind !== 'template' && (
        <TextField
          size="small" multiline minRows={2} maxRows={8} value={text} onChange={(e) => setText(e.target.value)}
          label={kind === 'media' ? 'Text under it' : 'Message'} helperText={quiet}
        />
      )}
      <Button type="submit" size="small" variant="contained" disabled={busy || !ready} sx={{ alignSelf: 'flex-end' }}>Send</Button>
    </Stack>
  );
}

function Conversation({ id, beat, numbers, onBack }: Readonly<{ id: string; beat: number; numbers: BusinessNumber[]; onBack: () => void }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<ChatDetail>(paths.chat(org.slug, id));
  const [older, setOlder] = useState<{ lines: Line[]; more: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const [hours, setHours] = useState(4);
  const end = useRef<HTMLDivElement>(null);
  const last = data?.lines.at(-1)?.seq;

  const again = useRef(reload);
  again.current = reload;
  useEffect(() => { if (beat) again.current(); }, [beat]);
  useEffect(() => { end.current?.scrollIntoView?.({ block: 'nearest' }); }, [last]);

  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const { chat, contact } = data;
  const act = async (what: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await what();
      reload();
      return true;
    } catch (err) {
      notifyError(errorMessage(err));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const lines = [...(older?.lines ?? []).filter((l) => l.seq < (data.lines[0]?.seq ?? 0)), ...data.lines];
  const more = older ? older.more : data.more;
  const readOlder = () => act(async () => {
    const page = await olderLines(org.slug, id, lines[0]!.seq);
    setOlder({ lines: [...page.lines, ...(older?.lines ?? [])], more: page.more });
  });

  return (
    <Stack spacing={1.5}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Button size="small" color="inherit" onClick={onBack} sx={{ display: { md: 'none' } }}>All chats</Button>
        <Typography variant="h2" component="h2" sx={{ flexGrow: 1 }}>{nameOf(chat)}</Typography>
        {chat.quiet || chat.waiting ? (
          <Button size="small" variant="contained" disabled={busy} onClick={() => void act(() => releaseChat(org.slug, id))}>Give back to the bots</Button>
        ) : (
          <>
            <TextField select size="small" label="For" value={hours} onChange={(e) => setHours(Number(e.target.value))}>
              {PAUSES.map(([h, l]) => <MenuItem key={h} value={h}>{l}</MenuItem>)}
            </TextField>
            <Button size="small" variant="outlined" color="inherit" disabled={busy} onClick={() => void act(() => pauseChat(org.slug, id, hours))}>Take the chat</Button>
          </>
        )}
      </Stack>
      {chat.waiting && <Alert severity="warning">{`${waitsWhy(chat.waitingWhy)}. Waiting since ${when(chat.waitingSince)}.`}</Alert>}
      {chat.quiet && <Alert severity="info">{quietLine(chat)}</Alert>}
      <KeyValues
        columns={3}
        items={[
          ['Phone', chat.phone], ['On', numberName(chat.number, numbers)], ['Last message from them', when(chat.lastInAt)],
          ...(contact ? [['Tags', contact.tags.join(', ')], ['Notes', contact.notes]] as Array<[string, string]> : []),
        ]}
      />
      {data.runs.map((r) => (
        <Stack key={r.id} direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
          <Link component={RouterLink} to={`${sectionPath(org.slug, 'runs')}?run=${encodeURIComponent(r.id)}`} variant="body2">{r.botName}</Link>
          <RunChip status={r.status} />
          <Button size="small" color="warning" disabled={busy} onClick={() => void act(() => cancelRun(org.slug, r.id))}>{`Stop ${r.botName}`}</Button>
        </Stack>
      ))}
      <ScrollBox label={`Messages with ${nameOf(chat)}`} sx={{ p: 1.5, maxHeight: '52vh', overflow: 'auto', border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: 'background.paper' }}>
        {more && <Button size="small" color="inherit" disabled={busy} onClick={() => void readOlder()}>Older messages</Button>}
        {lines.length === 0 ? <Empty>No messages yet.</Empty> : <Transcript lines={lines} label={`Chat with ${nameOf(chat)}`} />}
        <div ref={end} />
      </ScrollBox>
      {data.refused ? <Alert severity="warning">{data.refused}</Alert> : <Composer chat={chat} quietHours={data.quietHours} busy={busy} act={act} />}
    </Stack>
  );
}

const SIZE = 30;

export function Chats({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [params, setParams] = useSearchParams();
  const open = params.get('chat');
  const number = params.get('number') ?? '';
  const view = params.get('view') ?? 'all';
  const [search, setSearch] = useState('');
  const [size, setSize] = useState(SIZE);
  const [beat, setBeat] = useState<Record<string, number>>({});
  const q = useDebounced(search);
  const numbers = useApi<{ items: BusinessNumber[] }>(paths.numbers(org.slug)).data?.items ?? [];
  const { data, error, reload } = useApi<ChatPage>(paths.chats(org.slug, { view, q, number, pageSize: String(size) }));

  const bump = (id: string) => setBeat((b) => ({ ...b, [id]: (b[id] ?? 0) + 1 }));
  useOrgStream({
    'agents.chat': (d) => { bump((d as { chat: string }).chat); reload(); },
    // A delivery report changes the mark of a message.
    record: (d) => { if ((d as { module: string }).module === 'messages' && open) bump(open); },
  }, { onResync: () => { if (open) bump(open); reload(); } });

  const go = (next: Record<string, string>) => setParams(new URLSearchParams(Object.entries({ view: params.get('view') ?? '', number, chat: open ?? '', ...next }).filter(([, v]) => v)));
  const counted = (id: string, label: string) => `${label}${data ? ` (${count(data.counts[id] ?? 0)})` : ''}`;

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Every WhatsApp conversation as it goes on. Answer yourself at any time: the bots go quiet and wait until you give the chat back." actions={<AlertSwitches />} />
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: '340px minmax(0, 1fr)' }, gap: 2, alignItems: 'start' }}>
        <Stack spacing={1} sx={{ display: { xs: open ? 'none' : 'flex', md: 'flex' }, minWidth: 0 }}>
          <Tabs value={view} onChange={(_, v: string) => { go({ view: v === 'all' ? '' : v }); setSize(SIZE); }} variant="scrollable" allowScrollButtonsMobile aria-label="Chats">
            {VIEWS.map(([id, label]) => <Tab key={id} value={id} label={counted(id, label)} />)}
          </Tabs>
          <TextField size="small" label="Search" value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Name, phone or last message" />
          {numbers.length > 1 && (
            <TextField select size="small" label="Number" value={number} onChange={(e) => go({ number: e.target.value })}>
              <MenuItem value="">All numbers</MenuItem>
              {numbers.map((n) => <MenuItem key={n.id} value={str(n.values.number)}>{numberName(str(n.values.number), numbers)}</MenuItem>)}
            </TextField>
          )}
          {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : data.items.length === 0 ? <Empty>No chats here.</Empty> : (
            <List dense disablePadding aria-label="Chats" sx={{ maxHeight: '70vh', overflow: 'auto' }}>
              {data.items.map((c) => (
                <ListItem key={c.id} disablePadding>
                  <ListItemButton selected={c.id === open} onClick={() => go({ chat: c.id })} sx={{ gap: 1 }}>
                    <ListItemText
                      primary={nameOf(c)} secondary={`${c.lastBy === 'contact' ? '' : 'Us: '}${c.lastText}`}
                      slotProps={{ primary: { noWrap: true, sx: { fontWeight: c.waiting ? 700 : 500 } }, secondary: { noWrap: true } }}
                    />
                    <Stack sx={{ alignItems: 'flex-end', flexShrink: 0 }}>
                      <Typography variant="caption" color="text.secondary">{c.waitingSince ? `Since ${when(c.waitingSince)}` : when(c.lastAt)}</Typography>
                      {c.waiting ? <Badge color="warning" variant="dot" sx={{ mr: 1 }}><StatusChip label="Waiting" tone="warn" /></Badge> : c.quiet && <StatusChip label="Person" tone="info" />}
                    </Stack>
                  </ListItemButton>
                </ListItem>
              ))}
            </List>
          )}
          {data && data.total > data.items.length && size < 100 && <Button size="small" color="inherit" onClick={() => setSize(100)}>Show more</Button>}
        </Stack>
        <Box sx={{ display: { xs: open ? 'block' : 'none', md: 'block' }, minWidth: 0 }}>
          {open ? <Conversation key={open} id={open} beat={beat[open] ?? 0} numbers={numbers} onBack={() => go({ chat: '' })} /> : <Empty>Choose a chat to read it.</Empty>}
        </Box>
      </Box>
    </Stack>
  );
}
