/** The people of each social account: who can be written to now, messages one by one or to many, the log, and files. */
import { canManage, FormDialog, FormNumber, FormProblem, FormSelect, FormSubmit, FormSwitch, FormText, Form, formatDateTime, formatValue, SectionHeader, StatusChip, UrlTabs, useApi, useConfirm, usePortal, useSchemaForm, useWatch, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Avatar from '@mui/material/Avatar';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, networkName, plural, Problem, useRun } from '../common.tsx';
import {
  byHand, bulkSchema, cancelBatch, followersPath, importFollowers, importSchema, markFollower, messageMany, messageOne, messageSchema, notesPath, REACH, readPeople, readsPath,
  REASONS, saveSettings, settingsPath, settingsSchema, WAYS, type BulkResult, type FileRead, type Follower, type Followers as Page, type Note, type Notes, type Reach, type Settings,
} from './followersApi.ts';

export function Followers({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Everybody who wrote to your accounts and everybody of a follower file you bring from the network. The networks do not hand out the list of followers, so it is made of these."
      />
      <UrlTabs
        label="Followers"
        items={[
          { value: 'people', label: 'People', content: <People /> },
          { value: 'messages', label: 'Messages', content: <Log /> },
          { value: 'files', label: 'Files', content: <Files /> },
          { value: 'settings', label: 'Settings', content: <SettingsForm /> },
        ]}
      />
    </Stack>
  );
}

const TONE: Record<Reach, Tone> = { now: 'good', by_hand: 'warn', none: 'neutral' };
const STATUS_TONE: Record<Note['status'], Tone> = { queued: 'info', sent: 'good', failed: 'bad', skipped: 'warn', cancelled: 'neutral' };
const STATUS_LABEL: Record<Note['status'], string> = { queued: 'Waiting', sent: 'Sent', failed: 'Failed', skipped: 'Left out', cancelled: 'Stopped' };
const reasonOf = (r: string): string => REASONS[r] ?? r;
const nameOf = (f: Pick<Follower, 'name' | 'handle'>): string => f.name || (f.handle ? `@${f.handle}` : 'Somebody');

function Select({ label, value, onChange, options }: Readonly<{ label: string; value: string; onChange: (v: string) => void; options: Record<string, string> }>) {
  return (
    <TextField select label={label} value={value} onChange={(e) => onChange(e.target.value)} sx={{ minWidth: 200 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
      {Object.entries(options).map(([v, l]) => <MenuItem key={v} value={v}>{l}</MenuItem>)}
    </TextField>
  );
}

function People() {
  const { org, session } = usePortal();
  const [q, setQ] = useState({ account: '', reach: '', state: '', source: '', search: '', page: '1' });
  const [picked, setPicked] = useState<string[]>([]);
  const [writing, setWriting] = useState<Follower | null>(null);
  const [many, setMany] = useState(false);
  const [importing, setImporting] = useState(false);
  const [busy, run] = useRun();
  const list = useApi<Page>(followersPath(org.slug, q));
  const d = list.data;
  const set = (k: keyof typeof q) => (v: string) => { setQ({ ...q, [k]: v, page: '1' }); setPicked([]); };
  const toggle = (id: string) => setPicked(picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id]);
  const mark = (f: Follower) => run(() => markFollower(org.slug, f.id, !f.doNotMessage), f.doNotMessage ? 'They may be messaged again.' : 'They will not be messaged.').then(list.reload);
  const accounts = Object.fromEntries([['', 'All accounts'], ...(d?.accounts ?? []).map((a) => [a.connection, `${a.name} (${networkName(a.network)})`])]);
  return (
    <Stack spacing={2}>
      {d && d.accounts.length === 0 && <Alert severity="info">No account can send direct messages yet. Connect one in the Integrations portal.</Alert>}
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={2} useFlexGap sx={{ flexWrap: 'wrap' }}>
        {d?.accounts.map((a) => (
          <Paper key={a.connection} variant="outlined" sx={{ p: 2, minWidth: 260 }} component="section" aria-label={a.name}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Avatar src={a.picture || undefined} alt="" sx={{ width: 32, height: 32 }} />
              <Typography sx={{ fontWeight: 600 }}>{a.name}</Typography>
              {!a.canMessage && <StatusChip label="Cannot message" tone="warn" />}
            </Stack>
            <Typography variant="body2" color="text.secondary">
              {a.followers === null ? 'The network does not say how many follow.' : `${formatValue(a.followers, 'number')} follow on ${networkName(a.network)}.`}
              {` ${plural(a.listed, 'person', 'people')} listed here, ${formatValue(a.reachable, 'number')} can be written to now, ${formatValue(a.left30Days, 'number')} left in 30 days.`}
            </Typography>
            {a.lastFile && <Typography variant="caption" color="text.secondary">Last file: {a.lastFile.fileName || 'without a name'}, {formatDateTime(a.lastFile.createdAt)}</Typography>}
          </Paper>
        ))}
      </Stack>
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={2} useFlexGap sx={{ flexWrap: 'wrap' }}>
        <TextField label="Search people" value={q.search} onChange={(e) => set('search')(e.target.value)} />
        <Select label="Account" value={q.account} onChange={set('account')} options={accounts} />
        <Select label="Can be written to" value={q.reach} onChange={set('reach')} options={{ '': 'Everybody', ...REACH }} />
        <Select label="Following" value={q.state} onChange={set('state')} options={{ '': 'Everybody', following: 'Still following', left: 'Left' }} />
        <Select label="Known from" value={q.source} onChange={set('source')} options={{ '': 'Anywhere', chat: 'A direct message', file: 'A follower file' }} />
      </Stack>
      <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
        <Button variant="outlined" onClick={() => setImporting(true)}>Bring a follower file</Button>
        {canManage(session, org) && <Button variant="contained" disabled={picked.length === 0} onClick={() => setMany(true)}>Message {plural(picked.length, 'person', 'people')}</Button>}
        {d && <Typography variant="body2" color="text.secondary">{(['now', 'by_hand', 'none'] as const).map((r) => `${REACH[r]}: ${formatValue(d.counts[r] ?? 0, 'number')}`).join(' · ')}</Typography>}
      </Stack>
      {!d && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {d?.followers.length === 0 && <Empty>Nobody fits. People appear when they write to an account, or from a follower file.</Empty>}
      {d && d.followers.length > 0 && (
        <Table size="small" aria-label="People">
          <TableHead>
            <TableRow>
              <TableCell padding="checkbox" />
              <TableCell>Person</TableCell>
              <TableCell>Account</TableCell>
              <TableCell>Can be written to</TableCell>
              <TableCell>Messages</TableCell>
              <TableCell>Actions</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {d.followers.map((f) => (
              <TableRow key={f.id}>
                <TableCell padding="checkbox">
                  <Checkbox checked={picked.includes(f.id)} onChange={() => toggle(f.id)} slotProps={{ input: { 'aria-label': `Pick ${nameOf(f)}` } }} />
                </TableCell>
                <TableCell>
                  <Typography variant="body2" sx={{ fontWeight: 600 }}>{nameOf(f)}</Typography>
                  <Typography variant="caption" color="text.secondary">
                    {[f.handle && f.name ? `@${f.handle}` : '', f.sources.map((s) => (s === 'chat' ? 'wrote' : 'file')).join(' and '), f.state === 'left' ? 'left' : ''].filter(Boolean).join(' · ')}
                  </Typography>
                </TableCell>
                <TableCell>{f.account ?? networkName(f.network)}</TableCell>
                <TableCell>
                  <StatusChip label={reasonOf(f.reason)} tone={TONE[f.reach]} />
                  {f.windowClosesAt && <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }}>Until {formatDateTime(f.windowClosesAt)}</Typography>}
                </TableCell>
                <TableCell>{f.messagesSent > 0 ? `${f.messagesSent}, last ${formatDateTime(new Date(f.lastMessaged).toISOString())}` : 'None'}</TableCell>
                <TableCell>
                  <Stack direction="row" spacing={1}>
                    {f.reach !== 'none' && <Button size="small" onClick={() => setWriting(f)}>{f.reach === 'now' ? 'Message' : 'Write by hand'}</Button>}
                    <Button size="small" color="inherit" disabled={busy} onClick={() => void mark(f)} aria-label={`${f.doNotMessage ? 'Allow messages to' : 'Do not message'} ${nameOf(f)}`}>
                      {f.doNotMessage ? 'Allow messages' : 'Do not message'}
                    </Button>
                    {f.url && <Link href={f.url} target="_blank" rel="noopener noreferrer" sx={{ alignSelf: 'center' }}>Profile</Link>}
                  </Stack>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      {d && d.total > d.pageSize && <Pagination count={Math.ceil(d.total / d.pageSize)} page={Number(q.page)} onChange={(_, p) => setQ({ ...q, page: String(p) })} aria-label="Pages of people" />}
      {writing && <MessageDialog follower={writing} onClose={() => setWriting(null)} onDone={() => { setWriting(null); list.reload(); }} />}
      {many && <BulkDialog ids={picked} onClose={() => setMany(false)} onDone={() => { setMany(false); setPicked([]); list.reload(); }} />}
      {importing && d && <ImportDialog accounts={d.accounts.map((a) => ({ value: a.connection, label: a.name }))} onClose={() => setImporting(false)} onDone={() => { setImporting(false); list.reload(); }} />}
    </Stack>
  );
}

function MessageDialog({ follower: f, onClose, onDone }: Readonly<{ follower: Follower; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const now = f.reach === 'now';
  const form = useSchemaForm(messageSchema(f.limit), {
    defaultValues: { text: '' },
    onSubmit: async ({ text }) => {
      if (now) await messageOne(org.slug, f.id, text);
      else await byHand(org.slug, f.id, text);
      onDone();
    },
  });
  return (
    <FormDialog
      title={now ? `Message ${nameOf(f)}` : `Write to ${nameOf(f)} by hand`}
      description={now ? 'It goes out as a direct message from the account.' : `${reasonOf(f.reason)}: write in the network's app, then note here what you wrote so nobody writes again too soon.`}
      submitLabel={now ? 'Send' : 'Note it'}
      form={form}
      onClose={onClose}
    >
      {!now && f.url && <Link href={f.url} target="_blank" rel="noopener noreferrer">Open the profile</Link>}
      <FormText name="text" label="Message" multiline minRows={3} hint="{name}, {first_name} and {handle} are filled in." required />
    </FormDialog>
  );
}

function BulkDialog({ ids, onClose, onDone }: Readonly<{ ids: string[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const [result, setResult] = useState<BulkResult | null>(null);
  const form = useSchemaForm(bulkSchema, {
    defaultValues: { text: '', dryRun: true },
    onSubmit: async (v) => {
      const r = await messageMany(org.slug, { ids, text: v.text, dryRun: v.dryRun });
      if (r.dryRun) setResult(r);
      else onDone();
    },
  });
  const dry = useWatch({ control: form.control, name: 'dryRun' });
  return (
    <FormDialog
      title={`Message ${plural(ids.length, 'person', 'people')}`}
      description="Messages go out one by one with the pauses and limits of the settings. Only people who can be written to now get one."
      submitLabel={dry ? 'Check who gets it' : 'Send'}
      form={form}
      onClose={onClose}
    >
      <FormText name="text" label="Message" multiline minRows={3} hint="{name}, {first_name} and {handle} are filled in for each person." required />
      <FormSwitch name="dryRun" label="Only check who would get it" />
      {result && (
        <Alert severity="info">
          {`${plural(result.queued, 'person gets', 'people get')} it, over about ${plural(result.minutes, 'minute', 'minutes')}.`}
          {result.leftOut.map((l) => <span key={l.reason}>{` ${formatValue(l.count, 'number')} left out: ${l.text}`}</span>)}
        </Alert>
      )}
    </FormDialog>
  );
}

function ImportDialog({ accounts, onClose, onDone }: Readonly<{ accounts: { value: string; label: string }[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const [read, setRead] = useState<string | null>(null);
  const form = useSchemaForm(importSchema, {
    defaultValues: { account: accounts.length === 1 ? accounts[0].value : '', fileName: '', people: [] as { handle: string; name: string; url: string; followedAt: string }[], replace: false },
    onSubmit: async (v) => {
      await importFollowers(org.slug, v);
      onDone();
    },
  });
  const pick = async (file: File | undefined) => {
    if (!file) return;
    try {
      const people = readPeople(await file.text());
      form.setValue('people', people, { shouldValidate: true });
      form.setValue('fileName', file.name);
      setRead(`${plural(people.length, 'person', 'people')} in ${file.name}.`);
    } catch {
      form.setValue('people', []);
      setRead(null);
      form.setError('people', { message: 'This file could not be read. Use the network\'s download, a CSV or one handle a line.' });
    }
  };
  const problem = form.formState.errors.people?.message;
  return (
    <FormDialog title="Bring a follower file" description="Download the follower list in the network's app (Instagram: Your activity › Download your information › Followers), then pick it here." submitLabel="Bring them" form={form} onClose={onClose}>
      <FormSelect name="account" label="Account" options={accounts} required />
      <Button variant="outlined" component="label">
        Pick the file
        <input hidden type="file" accept=".json,.csv,.txt" aria-label="Follower file" onChange={(e) => void pick(e.target.files?.[0])} />
      </Button>
      {read && <Typography variant="body2">{read}</Typography>}
      {problem && <Typography variant="caption" color="error" role="alert">{problem}</Typography>}
      <FormSwitch name="replace" label="This is the whole list now: people of earlier files who are not in it left" />
    </FormDialog>
  );
}

function Log() {
  const { org, session } = usePortal();
  const [q, setQ] = useState({ status: '', way: '', page: '1' });
  const [busy, run] = useRun();
  const confirm = useConfirm();
  const list = useApi<Notes>(notesPath(org.slug, q));
  const d = list.data;
  const stop = async (batch: string) => {
    if (await confirm({ title: 'Stop this message to many?', message: 'What has not gone out yet stays unsent.', confirmLabel: 'Stop it' })) {
      await run(() => cancelBatch(org.slug, batch), 'Stopped.');
      list.reload();
    }
  };
  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
        <Select label="Status" value={q.status} onChange={(status) => setQ({ ...q, status, page: '1' })} options={{ '': 'Any', ...STATUS_LABEL }} />
        <Select label="How" value={q.way} onChange={(way) => setQ({ ...q, way, page: '1' })} options={{ '': 'Any', ...WAYS }} />
      </Stack>
      {!d && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {d?.messages.length === 0 && <Empty>No message to followers yet.</Empty>}
      {d?.messages.map((m) => (
        <Paper key={m.id} variant="outlined" sx={{ p: 2 }} component="article" aria-label={`To ${nameOf(m)}`}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <Typography sx={{ fontWeight: 600 }}>{nameOf(m)}</Typography>
            <StatusChip label={STATUS_LABEL[m.status]} tone={STATUS_TONE[m.status]} />
            <Typography variant="caption" color="text.secondary">{WAYS[m.way]} · {m.sender} · {formatDateTime(m.finishedAt ?? m.dueAt ?? m.createdAt)}</Typography>
          </Stack>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{m.text}</Typography>
          {(m.reasonText || m.error) && <Typography variant="body2" color="text.secondary">{m.reasonText ?? m.error}</Typography>}
          {m.status === 'queued' && m.batch && canManage(session, org) && <Button size="small" disabled={busy} onClick={() => void stop(m.batch!)}>Stop the rest of this send</Button>}
        </Paper>
      ))}
      {d && d.total > d.pageSize && <Pagination count={Math.ceil(d.total / d.pageSize)} page={Number(q.page)} onChange={(_, p) => setQ({ ...q, page: String(p) })} aria-label="Pages of messages" />}
    </Stack>
  );
}

function Files() {
  const { org } = usePortal();
  const list = useApi<{ reads: FileRead[] }>(readsPath(org.slug));
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  if (list.data.reads.length === 0) return <Empty>No follower file was brought yet.</Empty>;
  return (
    <Table size="small" aria-label="Follower files">
      <TableHead>
        <TableRow>{['File', 'Account', 'Found', 'New', 'Came back', 'Left', 'Skipped', 'When'].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow>
      </TableHead>
      <TableBody>
        {list.data.reads.map((r) => (
          <TableRow key={r.id}>
            <TableCell>{r.fileName || 'Without a name'}</TableCell>
            <TableCell>{networkName(r.network)}</TableCell>
            {[r.found, r.added, r.returned, r.left, r.skipped].map((n, i) => <TableCell key={i}>{formatValue(n, 'number')}</TableCell>)}
            <TableCell>{formatDateTime(r.createdAt)} · {r.by}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

function SettingsForm() {
  const { org, session } = usePortal();
  const s = useApi<Settings>(settingsPath(org.slug));
  if (!s.data) return s.error ? <Problem error={s.error} retry={s.reload} /> : <Loading />;
  return <SettingsFields saved={s.data} manage={canManage(session, org)} />;
}

function SettingsFields({ saved, manage }: Readonly<{ saved: Settings; manage: boolean }>) {
  const { org } = usePortal();
  const [busy, run] = useRun();
  const form = useSchemaForm(settingsSchema, {
    defaultValues: { ...saved },
    onSubmit: (v) => run(() => saveSettings(org.slug, v), 'Saved.'),
  });
  return (
    <Form form={form} label="Messages to followers">
      <Stack spacing={2} sx={{ maxWidth: 520 }}>
        {!manage && <Alert severity="info">Only owners and admins change these.</Alert>}
        <FormSwitch name="bulkEnabled" label="Messages to many may be sent" disabled={!manage} />
        <FormNumber name="bulkMax" label="People in one send" hint="1 to 500" disabled={!manage} />
        <FormNumber name="bulkGapSeconds" label="Seconds between two messages" hint="5 to 3600" disabled={!manage} />
        <FormNumber name="personGapDays" label="Days before the same person gets another" hint="0 to 365" disabled={!manage} />
        <FormNumber name="accountDailyLimit" label="Messages an account sends a day" hint="1 to 1000" disabled={!manage} />
        <FormProblem problem={form.problem} />
        {manage && <FormSubmit disabled={busy}>Save</FormSubmit>}
      </Stack>
    </Form>
  );
}
