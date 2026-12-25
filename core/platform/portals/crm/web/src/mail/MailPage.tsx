/**
 * Leads → Mail: the mailboxes connected in Integrations, read here as in the mail app. Folders, a search, one
 * conversation with its files and the leads in it, and starring, archiving and binning where the connection allows it.
 * The mailbox, folder and search stay in the URL.
 */
import { asError, Empty, errorMessage, formatDateTime, Loading, notifyError, Problem, SectionHeader, sectionPath, StatusChip, useApi, usePortal, fileSize } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { Link as RouterLink, useSearchParams } from 'react-router-dom';
import { changeThread, fileUrl, loadTalk, loadThreads, mailPath, type Change, type Mailbox, type Mailboxes, type MailMessage, type Talk, type ThreadRow } from './api.ts';

const FOLDERS = [['inbox', 'Inbox'], ['starred', 'Starred'], ['sent', 'Sent'], ['archive', 'Archive'], ['bin', 'Bin'], ['all', 'All mail']] as const;
type Folder = (typeof FOLDERS)[number][0];
/** The changes that take a conversation out of the folder it is shown in. */
const LEAVES: Record<Folder, Change[]> = { inbox: ['archive', 'bin'], starred: ['unstar', 'bin'], sent: ['bin'], archive: ['inbox', 'bin'], bin: ['restore'], all: ['bin'] };
const DONE: Partial<Record<Change, Partial<ThreadRow>>> = { read: { unread: false }, unread: { unread: true }, star: { starred: true }, unstar: { starred: false } };
const when = (at: number | null) => (at ? formatDateTime(new Date(at).toISOString()) : '');

function Message({ m, box }: Readonly<{ m: MailMessage; box: string }>) {
  const { org } = usePortal();
  return (
    <Paper variant="outlined" component="li" sx={{ p: 1.5 }}>
      <Typography variant="subtitle2" sx={{ overflowWrap: 'anywhere' }}>{m.from.name ? `${m.from.name} (${m.from.address})` : m.from.address}</Typography>
      <Typography variant="caption" component="p" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
        {when(m.at)} · To {m.to.join(', ')}{m.cc.length > 0 ? ` · Copy to ${m.cc.join(', ')}` : ''}
      </Typography>
      <Typography variant="body2" sx={{ mt: 1, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{m.text || 'This email has no text.'}</Typography>
      {m.files.length > 0 && (
        <Stack direction="row" useFlexGap spacing={1} sx={{ mt: 1, flexWrap: 'wrap' }}>
          {m.files.map((f) => (
            <Chip key={f.id} variant="outlined" component="a" clickable download={f.name} href={fileUrl(org.slug, box, m.id, f)} label={`${f.name} (${fileSize(f.size)})`} />
          ))}
        </Stack>
      )}
    </Paper>
  );
}

type OpenProps = { row: ThreadRow; box: Mailbox; folder: Folder; onChange: (what: Change) => Promise<boolean>; onBack: () => void };

function Conversation({ row, box, folder, onChange, onBack }: Readonly<OpenProps>) {
  const { org } = usePortal();
  const [talk, setTalk] = useState<Talk | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => {
    setError(null);
    loadTalk(org.slug, box.id, row.id).then(setTalk, (e) => setError(asError(e)));
  }, [org.slug, box.id, row.id]);
  useEffect(load, [load]);
  const act = async (what: Change) => {
    setBusy(true);
    const done = await onChange(what);
    setBusy(false);
    if (done && (what === 'unread' || LEAVES[folder].includes(what))) onBack();
  };
  const button = (what: Change, label: string) => <Button size="small" variant="outlined" color="inherit" disabled={busy} onClick={() => act(what)}>{label}</Button>;
  return (
    <Stack spacing={2}>
      <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
        <Button size="small" onClick={onBack}>Back to the list</Button>
        {box.changes && folder === 'bin' && button('restore', 'Take out of the bin')}
        {box.changes && folder !== 'bin' && (
          <>
            {row.starred ? button('unstar', 'Remove the star') : button('star', 'Star')}
            {button('unread', 'Mark as unread')}
            {folder === 'archive' ? button('inbox', 'Move to the inbox') : button('archive', 'Archive')}
            {button('bin', 'Move to the bin')}
          </>
        )}
      </Stack>
      <Typography variant="h6" component="h2" sx={{ overflowWrap: 'anywhere' }}>{row.subject || '(no subject)'}</Typography>
      {!talk && !error && <Loading />}
      {error && <Problem error={error} retry={load} />}
      {talk && (
        <>
          {talk.leads.length > 0 && (
            <Typography variant="body2">
              In the CRM: {talk.leads.map((l, i) => <span key={l.id}>{i > 0 && ', '}<Link component={RouterLink} to={`${sectionPath(org.slug, 'leads')}/${l.id}`}>{l.name}</Link></span>)}
            </Typography>
          )}
          <Stack component="ul" aria-label="Emails" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>{talk.messages.map((m) => <Message key={m.id} m={m} box={box.id} />)}</Stack>
        </>
      )}
    </Stack>
  );
}

function Row({ row, onOpen }: Readonly<{ row: ThreadRow; onOpen: () => void }>) {
  const weight = row.unread ? 700 : 400;
  return (
    <ListItem disablePadding divider>
      <ListItemButton onClick={onOpen} sx={{ display: 'block' }}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Typography noWrap sx={{ fontWeight: weight, flexGrow: 1 }}>{row.people.join(', ')}{row.count > 1 ? ` (${row.count})` : ''}</Typography>
          {row.unread && <StatusChip label="New" tone="info" />}
          {row.starred && <StatusChip label="Starred" tone="warn" />}
          <Typography variant="caption" color="text.secondary" sx={{ flexShrink: 0 }}>{when(row.at)}</Typography>
        </Stack>
        <Typography variant="body2" noWrap sx={{ fontWeight: weight }}>{row.subject || '(no subject)'}</Typography>
        <Typography variant="body2" noWrap color="text.secondary">{row.snippet}</Typography>
      </ListItemButton>
    </ListItem>
  );
}

function Threads({ box, folder, search }: Readonly<{ box: Mailbox; folder: Folder; search: string }>) {
  const { org } = usePortal();
  const [rows, setRows] = useState<ThreadRow[]>([]);
  const [next, setNext] = useState('');
  const [error, setError] = useState<Error | null>(null);
  const [busy, setBusy] = useState(true);
  const [openId, setOpenId] = useState('');
  const load = useCallback(async (from: string) => {
    setBusy(true);
    setError(null);
    try {
      const page = await loadThreads(org.slug, box.id, { folder, search, next: from });
      setRows((old) => {
        const had = from ? old : [];
        return [...had, ...page.items.filter((i) => !had.some((h) => h.id === i.id))];
      });
      setNext(page.next);
    } catch (e) {
      setError(asError(e));
    }
    setBusy(false);
  }, [org.slug, box.id, folder, search]);
  useEffect(() => { void load(''); }, [load]);

  const change = async (row: ThreadRow, what: Change) => {
    try {
      await changeThread(org.slug, box.id, row.id, what);
    } catch (e) {
      notifyError(errorMessage(e));
      return false;
    }
    const leaves = LEAVES[folder].includes(what);
    setRows((old) => old.flatMap((r) => (r.id !== row.id ? [r] : leaves ? [] : [{ ...r, ...DONE[what] }])));
    return true;
  };
  const open = rows.find((r) => r.id === openId);
  if (open) return <Conversation row={open} box={box} folder={folder} onChange={(what) => change(open, what)} onBack={() => setOpenId('')} />;
  return (
    <Stack spacing={1}>
      {rows.length > 0 && (
        <List aria-label="Conversations" disablePadding>
          {rows.map((r) => (
            <Row key={r.id} row={r} onOpen={() => {
              setOpenId(r.id);
              if (r.unread && box.changes) void change(r, 'read');
            }} />
          ))}
        </List>
      )}
      {rows.length === 0 && !next && !busy && !error && <Empty>{search ? 'Nothing found' : 'Nothing here'}</Empty>}
      {busy && <Loading />}
      {error && <Problem error={error} retry={() => load('')} />}
      {next && !busy && <div><Button onClick={() => load(next)}>Show more</Button></div>}
    </Stack>
  );
}

export function MailPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Mailboxes>(mailPath(org.slug));
  const [params, setParams] = useSearchParams();
  const search = params.get('q') ?? '';
  const [words, setWords] = useState(search);
  const folder = FOLDERS.find(([id]) => id === params.get('folder'))?.[0] ?? 'inbox';
  const boxes = data?.mailboxes ?? [];
  const box = boxes.find((b) => b.id === params.get('mailbox')) ?? boxes.find((b) => !b.problem) ?? boxes[0];
  const put = (key: string, value: string) => {
    const p = new URLSearchParams(params);
    if (value) p.set(key, value);
    else p.delete(key);
    setParams(p);
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The connected mailboxes, read here. Nothing is copied into the CRM." />
      {!data && !error && <Loading />}
      {error && !data && <Problem error={error} retry={reload} />}
      {data && !box && (
        <Empty>
          {data.canManage ? 'Connect Gmail or Microsoft 365 in Integrations and switch on reading incoming email.' : 'You see the mailboxes you connected in Integrations. An owner or admin sees all of them.'}
        </Empty>
      )}
      {box && (
        <>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
            <TextField select size="small" label="Mailbox" value={box.id} onChange={(e) => put('mailbox', e.target.value)} sx={{ minWidth: 220 }}>
              {boxes.map((b) => <MenuItem key={b.id} value={b.id}>{b.account || b.name}</MenuItem>)}
            </TextField>
            <Stack component="form" role="search" direction="row" spacing={1} sx={{ flexGrow: 1 }} onSubmit={(e) => { e.preventDefault(); put('q', words.trim()); }}>
              <TextField size="small" type="search" label="Search this folder" value={words} onChange={(e) => setWords(e.target.value)} sx={{ flexGrow: 1 }} />
              <Button type="submit" variant="outlined">Search</Button>
            </Stack>
          </Stack>
          {box.problem ? <Alert severity="warning">{box.problem}</Alert> : (
            <>
              <Tabs value={folder} onChange={(_, f: string) => put('folder', f)} variant="scrollable" allowScrollButtonsMobile aria-label="Folders">
                {FOLDERS.map(([id, label]) => <Tab key={id} value={id} label={label} />)}
              </Tabs>
              <Threads key={`${box.id} ${folder} ${search}`} box={box} folder={folder} search={search} />
            </>
          )}
        </>
      )}
    </Stack>
  );
}
