/** The social inbox: comments from the connected accounts, by view. Replies go out at the network; AI reads and suggests. */
import { formatDateTime, FormDialog, FormSwitch, FormText, listQuery, moduleApi, notifySuccess, SectionHeader, StatusChip, useApi, usePolling, usePortal, useSchemaForm, withQuery, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { CommentDrawer } from './social/CommentDrawer.tsx';
import { changeItems, readWithAi, replyTo } from './social/api.ts';
import { inboxSummaryPath, str, updateRecord, type InboxCounts, type Page } from './api.ts';
import { Empty, Loading, networkName, plural, Problem, RecordSelect, Status, useRun } from './common.tsx';
import { REPLY_LIMITS, replySchema } from './schemas.ts';

type View = 'open' | 'flagged' | 'unassigned' | 'mine' | 'leads' | 'all';

export function inView(item: PortalRecord, view: View, me: string): boolean {
  const v = item.values;
  const open = v.status === 'open';
  switch (view) {
    case 'open': return open;
    case 'flagged': return open && v.flagged === true;
    case 'unassigned': return open && !str(v.assignee);
    case 'mine': return open && str(v.assignee).toLowerCase() === me.toLowerCase();
    case 'leads': return open && v.lead === true;
    default: return true;
  }
}

const SENTIMENT: Record<string, ['good' | 'neutral' | 'bad', string]> = { positive: ['good', 'Positive'], neutral: ['neutral', 'Neutral'], negative: ['bad', 'Negative'] };

export function Inbox({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const me = session.user.email;
  const [view, setView] = useState<View>('open');
  const [account, setAccount] = useState('');
  const [picked, setPicked] = useState<string[]>([]);
  const counts = useApi<InboxCounts>(inboxSummaryPath(org.slug));
  const items = useApi<Page>(withQuery(moduleApi(org.slug, 'inbox'), listQuery({ filters: { ...(view === 'all' ? {} : { status: 'open' }), ...(account ? { account } : {}) }, pageSize: 100, sort: { field: 'receivedAt', dir: 'desc' } })));
  const [replying, setReplying] = useState<{ item: PortalRecord; draft?: string } | null>(null);
  const [openedId, setOpenedId] = useState<string | null>(null);
  const opened = items.data?.items.find((i) => i.id === openedId);
  const [reading, run] = useRun();
  const [problem, setProblem] = useState<string | null>(null);
  const reload = () => {
    items.reload();
    counts.reload();
  };
  const read = (ids: string[]): Promise<boolean> => run(async () => {
    const { read: n } = await readWithAi(org.slug, ids);
    notifySuccess(`AI read ${plural(n, 'comment', 'comments')}.`);
    reload();
  });
  const all = (set: Parameters<typeof changeItems>[2], done: string) => run(() => changeItems(org.slug, picked, set), done).then((ok) => {
    if (ok) setPicked([]);
    reload();
  });
  // A reply on its way says in a moment how it went.
  usePolling(reload, { intervalMs: 5000, enabled: items.data?.items.some((i) => i.values.delivery === 'sending') ?? false });
  const change = async (item: PortalRecord, values: Record<string, unknown>) => {
    try {
      await updateRecord(org.slug, 'inbox', item, values);
      reload();
    } catch (e) {
      setProblem((e as Error).message);
    }
  };

  const c = counts.data;
  const shown = (items.data?.items ?? []).filter((i) => inView(i, view, me));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Comments, replies and messages on your social accounts. Reply, assign or close them here." actions={<Button variant="outlined" disabled={reading} onClick={() => read([])}>{reading ? 'AI is reading…' : 'Read new ones with AI'}</Button>} />
      <Tabs value={view} onChange={(_, v: View) => { setView(v); setPicked([]); }} aria-label="Inbox views" variant="scrollable">
        <Tab value="open" label={`Open${c ? ` (${c.open})` : ''}`} />
        <Tab value="flagged" label={`Flagged${c ? ` (${c.flagged})` : ''}`} />
        <Tab value="unassigned" label={`Unassigned${c ? ` (${c.unassigned})` : ''}`} />
        <Tab value="mine" label={`Mine${c ? ` (${c.mine})` : ''}`} />
        <Tab value="leads" label="Leads" />
        <Tab value="all" label="All" />
      </Tabs>
      <Box sx={{ maxWidth: 360 }}><RecordSelect module="channels" label="Account" none="Every account" value={account} onChange={(id) => { setAccount(id); setPicked([]); }} /></Box>
      {shown.length > 0 && (
        <Bulk shown={shown.map((i) => i.id)} picked={picked} busy={reading} onPick={setPicked} onChange={all} onRead={() => read(picked).then((ok) => ok && setPicked([]))} me={me} />
      )}
      {problem && <Alert severity="error" onClose={() => setProblem(null)}>{problem}</Alert>}
      {items.loading && !items.data && <Loading />}
      {items.error && !items.data && <Problem error={items.error} retry={items.reload} />}
      {items.data && shown.length === 0 && <Empty>Nothing here. New comments arrive with each sync.</Empty>}
      {shown.map((i) => {
        const v = i.values;
        const sentiment = SENTIMENT[str(v.sentiment)];
        return (
          <Paper key={i.id} variant="outlined" sx={{ p: 2 }}>
            <Stack spacing={1}>
              <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                <Checkbox sx={{ ml: -1.25 }} checked={picked.includes(i.id)} onChange={(_, on) => setPicked(on ? [...picked, i.id] : picked.filter((id) => id !== i.id))} slotProps={{ input: { 'aria-label': `Pick the message of ${str(v.author) || str(v.authorHandle) || 'someone'}` } }} />
                <Typography variant="body2" sx={{ fontWeight: 600 }}>{str(v.author) || str(v.authorHandle) || 'Someone'}</Typography>
                <Typography variant="caption" color="text.secondary">{networkName(v.network)}{str(v.receivedAt) ? ` · ${formatDateTime(str(v.receivedAt))}` : ''}</Typography>
                <Status value={v.status} />
                {sentiment && <StatusChip label={sentiment[1]} tone={sentiment[0]} />}
                {v.urgency === 'high' && <StatusChip label="Urgent" tone="bad" />}
                {v.lead === true && <StatusChip label="Lead" tone="info" />}
                {AWAY[str(v.visibility)] && <StatusChip label={AWAY[str(v.visibility)]!} tone="neutral" />}
                {v.flagged === true && <StatusChip label={`Flagged${str(v.flagReason) ? `: ${str(v.flagReason)}` : ''}`} tone="warn" />}
              </Stack>
              <Typography variant="body1" sx={{ overflowWrap: 'anywhere' }}>{str(v.message)}</Typography>
              {str(v.postText) && <Typography variant="caption" color="text.secondary">On: {str(v.postText)}</Typography>}
              {str(v.reply) && <Typography variant="body2" color="text.secondary">Replied{str(v.repliedBy) ? ` by ${str(v.repliedBy)}` : ''}: {str(v.reply)}</Typography>}
              {v.delivery === 'asking' && <Typography variant="body2" color="text.secondary">An answer waits for the yes of an owner or admin. More shows what it says.</Typography>}
              {v.delivery === 'sending' && <Typography variant="body2" color="text.secondary">The reply is on its way to the network.</Typography>}
              {str(v.deliveryError) && <Alert severity="error">{str(v.deliveryError)}</Alert>}
              {v.status === 'open' && str(v.suggestion) && (
                <Typography variant="body2">
                  AI suggests: {str(v.suggestion)} <Button size="small" onClick={() => setReplying({ item: i, draft: str(v.suggestion) })}>Use this</Button>
                </Typography>
              )}
              <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', rowGap: 1 }}>
                {v.status !== 'spam' && v.delivery !== 'asking' && <Button size="small" variant="contained" onClick={() => setReplying({ item: i })}>Reply</Button>}
                {str(v.assignee).toLowerCase() !== me.toLowerCase() && <Button size="small" onClick={() => change(i, { assignee: me })}>Assign to me</Button>}
                {v.status === 'open' && <Button size="small" onClick={() => change(i, { status: 'done' })}>Mark done</Button>}
                {v.status === 'open' && <Button size="small" color="inherit" onClick={() => change(i, { status: 'spam' })}>Spam</Button>}
                {v.status === 'open' && !v.urgency && <Button size="small" disabled={reading} onClick={() => read([i.id])}>Read with AI</Button>}
                <Button size="small" onClick={() => setOpenedId(i.id)} aria-label={`More about the comment of ${str(v.author) || str(v.authorHandle) || 'someone'}`}>More</Button>
              </Stack>
            </Stack>
          </Paper>
        );
      })}
      {opened && <CommentDrawer item={opened} onClose={() => setOpenedId(null)} onDone={reload} />}
      {replying && (
        <ReplyDialog
          {...replying}
          onClose={() => setReplying(null)}
          onDone={() => {
            setReplying(null);
            reload();
          }}
        />
      )}
    </Stack>
  );
}

type Set = Parameters<typeof changeItems>[2];
const CHANGES: Record<string, [label: string, done: string, set: (me: string) => Set]> = {
  mine: ['Assign to me', 'They are yours now.', (assignee) => ({ assignee })],
  nobody: ['Take the assignee off', 'Nobody has them now.', () => ({ assignee: '' })],
  done: ['Mark done', 'Marked as done.', () => ({ status: 'done' })],
  open: ['Open again', 'They are open again.', () => ({ status: 'open' })],
  spam: ['Mark as spam', 'Marked as spam.', () => ({ status: 'spam' })],
  flag: ['Flag', 'Flagged.', () => ({ flagged: true })],
  unflag: ['Take the flag off', 'The flag is off.', () => ({ flagged: false })],
};

/** Everything that can be done with several messages at once. */
function Bulk({ shown, picked, busy, me, onPick, onChange, onRead }: Readonly<{
  shown: string[]; picked: string[]; busy: boolean; me: string; onPick: (ids: string[]) => void; onChange: (set: Set, done: string) => void; onRead: () => void;
}>) {
  const everything = picked.length === shown.length;
  const pick = (key: string) => {
    const [, done, set] = CHANGES[key]!;
    onChange(set(me), done);
  };
  return (
    <Stack direction="row" role="group" aria-label="Several at once" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
      <FormControlLabel label={picked.length > 0 ? `${picked.length} picked` : 'Pick all'} control={<Checkbox checked={everything} indeterminate={picked.length > 0 && !everything} onChange={() => onPick(everything ? [] : shown)} />} />
      {picked.length > 0 && (
        <>
          <TextField select label="Change them" value="" disabled={busy} onChange={(e) => pick(e.target.value)} sx={{ minWidth: 200 }}>
            {Object.entries(CHANGES).map(([key, [label]]) => <MenuItem key={key} value={key}>{label}</MenuItem>)}
          </TextField>
          {picked.length <= 20 && <Button disabled={busy} onClick={onRead}>Read with AI</Button>}
        </>
      )}
    </Stack>
  );
}

const AWAY: Record<string, string> = { hidden: 'Hidden at the network', deleted: 'Deleted at the network' };

export function ReplyDialog({ item, draft = '', onClose, onDone }: Readonly<{ item: PortalRecord; draft?: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const network = str(item.values.network);
  const form = useSchemaForm(useMemo(() => replySchema(network), [network]), {
    defaultValues: { text: draft, private: false },
    onSubmit: async ({ text, private: alone }) => {
      await replyTo(org.slug, item.id, text, alone);
      onDone();
    },
  });
  return (
    <FormDialog title="Reply" description={str(item.values.message)} submitLabel="Send reply" busyLabel="Sending…" onClose={onClose} form={form}>
      <FormText name="text" label="Your reply" hint={`${form.watch('text').trim().length} / ${REPLY_LIMITS[network]?.[0] ?? 2200}`} multiline minRows={3} />
      {(network === 'instagram' || network === 'facebook') && <FormSwitch name="private" label="Send it as a direct message, only to them" hint="Within 7 days of the comment, once." />}
    </FormDialog>
  );
}
