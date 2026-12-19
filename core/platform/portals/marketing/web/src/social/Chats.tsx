/** Direct messages: the chats of every account, how fast people get an answer, and the replies the team saved. */
import {
  formatValue, SectionHeader, StatTile, StatusChip, UrlTabs, useApi, useDebounced, useParam, usePolling, usePortal, withQuery,
} from '@dashapp/platform-ui';
import Avatar from '@mui/material/Avatar';
import Badge from '@mui/material/Badge';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItemAvatar from '@mui/material/ListItemAvatar';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { Empty, Loading, networkName, plural, Problem, useRun } from '../common.tsx';
import { chatsPath, personName, readAllChats, when, type Chat, type ChatOverview, type ChatPage } from './api.ts';
import { ChatThread } from './ChatThread.tsx';
import { Reviews } from './Reviews.tsx';
import { SavedReplies } from './SavedReplies.tsx';

const VIEWS: Record<string, string> = { open: 'Open', unread: 'Unread', waiting: 'Waiting for an answer', mine: 'Mine', hot: 'Hot leads', done: 'Done' };

export function Chats({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Messages people send to your Instagram and Facebook accounts. Answer them here; the answer goes out on the network." />
      <UrlTabs
        label="Direct messages"
        items={[
          { value: 'chats', label: 'Chats', content: <ChatList /> },
          { value: 'overview', label: 'Overview', content: <Overview /> },
          { value: 'reviews', label: 'Reviews', content: <Reviews /> },
          { value: 'replies', label: 'Saved replies', content: <SavedReplies /> },
        ]}
      />
    </Stack>
  );
}

export function Person({ chat }: Readonly<{ chat: Chat }>) {
  return <Avatar src={chat.picture || undefined} alt="">{personName(chat).slice(0, 1).toUpperCase()}</Avatar>;
}

/** The list and the chosen chat side by side; a phone shows one of them. */
function ChatList() {
  const { org } = usePortal();
  const [open, setOpen] = useParam('chat');
  const [view, setView] = useState('open');
  const [search, setSearch] = useState('');
  const [page, setPage] = useState(1);
  const [busy, run] = useRun();
  const q = useDebounced(search, 300);
  const list = useApi<ChatPage>(withQuery(chatsPath(org.slug), new URLSearchParams({ view, search: q, page: String(page) }).toString()));
  usePolling(list.reload, { intervalMs: 15_000 });
  const readAll = () => run(() => readAllChats(org.slug), 'Every chat is marked as read.').then(list.reload);
  const rows = list.data?.chats ?? [];
  return (
    <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '340px 1fr' }, alignItems: 'start' }}>
      <Stack spacing={1.5} sx={{ display: { xs: open ? 'none' : 'flex', md: 'flex' }, minWidth: 0 }}>
        <TextField select label="Show" value={view} onChange={(e) => { setView(e.target.value); setPage(1); }}>
          {Object.entries(VIEWS).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        <TextField label="Search name or message" value={search} onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
        {view === 'unread' && rows.length > 0 && <Button onClick={readAll} disabled={busy}>Mark all as read</Button>}
        {!list.data && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
        {list.data && rows.length === 0 && (
          <Empty>No chats here. Messages arrive by themselves once “Direct messages” is switched on for an account in the Integrations portal.</Empty>
        )}
        {rows.length > 0 && (
          <Paper variant="outlined">
            <List disablePadding aria-label="Chats">
              {rows.map((c) => (
                <li key={c.id}>
                  <ListItemButton selected={c.id === open} onClick={() => setOpen(c.id)} sx={{ minHeight: 64 }}>
                    <ListItemAvatar><Badge color="primary" badgeContent={c.unread}><Person chat={c} /></Badge></ListItemAvatar>
                    <ListItemText
                      primary={personName(c)} secondary={`${c.lastText || 'No words'} · ${when(c.lastAt)}`}
                      slotProps={{ primary: { noWrap: true, sx: { fontWeight: c.unread > 0 ? 700 : 500 } }, secondary: { noWrap: true } }}
                    />
                    {c.lead === 'hot' && <StatusChip label="Hot" tone="bad" />}
                  </ListItemButton>
                </li>
              ))}
            </List>
          </Paper>
        )}
        {list.data && list.data.total > list.data.pageSize && (
          <Pagination count={Math.ceil(list.data.total / list.data.pageSize)} page={page} onChange={(_, p) => setPage(p)} aria-label="Pages of chats" />
        )}
      </Stack>
      <Box sx={{ display: { xs: open ? 'block' : 'none', md: 'block' }, minWidth: 0 }}>
        {open ? <ChatThread key={open} id={open} onBack={() => setOpen(null)} onChange={list.reload} /> : <Empty>Pick a chat to read and answer it.</Empty>}
      </Box>
    </Box>
  );
}

const minutes = (n: number): string => (n < 90 ? plural(Math.round(n), 'minute', 'minutes') : plural(Math.round(n / 60), 'hour', 'hours'));

export function Overview() {
  const { org } = usePortal();
  const o = useApi<ChatOverview>(`${chatsPath(org.slug)}/overview`);
  if (!o.data) return o.error ? <Problem error={o.error} retry={o.reload} /> : <Loading />;
  const { all, accounts, longest, replyMinutes, replies } = o.data;
  return (
    <Stack spacing={3}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))' }}>
        <StatTile label="Open chats" value={formatValue(all.open, 'number')} />
        <StatTile label="Unread messages" value={formatValue(all.unreadMessages, 'number')} hint={`In ${plural(all.unread, 'chat', 'chats')}`} />
        <StatTile label="Waiting for an answer" value={formatValue(all.waiting, 'number')} />
        <StatTile label="Usual time to an answer" value={replyMinutes === null ? '—' : minutes(replyMinutes)} hint={`${plural(replies, 'answer', 'answers')} in 30 days`} />
        <StatTile label="Hot leads" value={formatValue(all.hot, 'number')} />
      </Box>
      <Stack spacing={1}>
        <Typography variant="h6" component="h2">Waiting longest</Typography>
        {longest.length === 0 && <Empty>Nobody waits for an answer.</Empty>}
        {longest.map((c) => (
          <Paper key={c.id} variant="outlined" sx={{ p: 1.5, display: 'flex', gap: 2, alignItems: 'center', flexWrap: 'wrap' }}>
            <Person chat={c} />
            <Box sx={{ flex: 1, minWidth: 160 }}>
              <Typography sx={{ fontWeight: 600 }}>{personName(c)}</Typography>
              <Typography variant="body2" color="text.secondary">{c.lastText || 'No words'} · since {when(c.waiting!)}</Typography>
            </Box>
            <Button component={Link} to={`?chat=${encodeURIComponent(c.id)}`} aria-label={`Open the chat with ${personName(c)}`}>Open</Button>
          </Paper>
        ))}
      </Stack>
      <Stack spacing={1}>
        <Typography variant="h6" component="h2">By account</Typography>
        {accounts.length === 0 && <Empty>No account sends and gets direct messages yet. Switch them on in the account’s connection in the Integrations portal.</Empty>}
        {accounts.map((a) => (
          <Paper key={a.connection} variant="outlined" sx={{ p: 2 }}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography sx={{ fontWeight: 600 }}>{a.name}</Typography>
              <Typography variant="body2" color="text.secondary">{networkName(a.network)}</Typography>
              <StatusChip label={a.ready ? 'Ready' : 'Cannot send now'} tone={a.ready ? 'good' : 'warn'} />
            </Stack>
            <Typography variant="body2" color="text.secondary">
              {`${a.open} open · ${a.unread} unread · ${a.waiting} waiting · ${a.hot} hot`}
            </Typography>
          </Paper>
        ))}
      </Stack>
    </Stack>
  );
}
