/** The pool: add a mailbox or an email sender, switch each on or off, give it limits of its own, run it now, remove it. */
import {
  Card, errorMessage, FormCheckboxes, FormDialog, formatDateTime, FormNumber, FormSelect, FormText, notifySuccess, SectionHeader, StatusChip, useApi, useChoices, useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { count, Empty, go, Loading, Problem } from './common.tsx';
import { percent, toneOf } from './WarmupDashboard.tsx';
import { newMailboxSchema, warmupJoinSchema, warmupLimitsSchema } from './schemas.ts';
import {
  accountsPath, type Account, type Accounts, authorizeAccount, connectGmail, joinPool, leavePool, type Pool, poolPath, type RunReport, runMailbox, saveLimits, STATUS, switchMailbox, type WarmMailbox, WARMUP,
} from './warmupApi.ts';

const KINDS = [{ value: 'gmail', label: 'Gmail mailbox (sends and receives)' }, { value: 'smtp', label: 'Email sender (only sends)' }];

/** What a round did, in one line. */
export function reportLine(r: RunReport): string {
  const parts = [`${r.sent} sent`, `${r.found} found`, `${r.replies} answered`];
  if (r.failed) parts.push(`${r.failed} failed`);
  return parts.join(' · ');
}

/** What a Gmail mailbox may do for the warm-up; one that Integrations told nothing of is as good as never asked. */
const permissionOf = (a: Account) => WARMUP[a.warmup ?? 'off'];

/** The label of the button that asks a Gmail mailbox for the warm-up's permission. */
const authorizeLabel = (a: { warmup: Account['warmup'] }) => (a.warmup === 'off' ? 'Authorize' : 'Authorize again');

/** A Gmail mailbox that cannot join yet: what is missing, and the way to give it. */
function NeedsPermission({ account: a, busy, onAuthorize }: Readonly<{ account: Account; busy: boolean; onAuthorize: (connection: string) => void }>) {
  const [label, tone] = permissionOf(a);
  return (
    <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
      <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{a.address}</Typography>
      <StatusChip label={label} tone={tone} />
      <Button size="small" variant="outlined" disabled={busy} onClick={() => onAuthorize(a.id)} aria-label={`${authorizeLabel(a)}: ${a.address}`}>{authorizeLabel(a)}</Button>
    </Stack>
  );
}

/** Another Gmail mailbox for the pool: Google's sign-in page asks for the warm-up's permission along with the rest. */
function ConnectDialog({ apps, onClose }: Readonly<{ apps: Account[]; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(newMailboxSchema, {
    defaultValues: { like: apps[0]!.id, name: '' },
    onSubmit: async (values) => go((await connectGmail(org.slug, values)).url),
  });
  return (
    <FormDialog title="Connect another Gmail mailbox" submitLabel="Go to sign-in" busyLabel="One moment…" form={form} onClose={onClose} description="You sign in at Google and allow reading, sending and sorting mail, which the warm-up needs. You come back to Mail automation afterwards; then add it to the pool here.">
      <FormText name="name" label="Name" required hint="For you, for example Warm-up one." />
      <FormSelect name="like" label="Sign in through the app of" options={apps.map((a) => ({ value: a.id, label: a.address }))} />
    </FormDialog>
  );
}

function JoinDialog({ onClose, onDone, onConnect }: Readonly<{ onClose: () => void; onDone: () => void; onConnect: (apps: Account[]) => void }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Accounts>(accountsPath(org.slug));
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const authorize = async (connection: string) => {
    setBusy(true);
    setProblem(null);
    try {
      go((await authorizeAccount(org.slug, connection)).url);
    } catch (e) {
      setProblem(errorMessage(e));
    }
    setBusy(false);
  };
  const form = useSchemaForm(warmupJoinSchema, {
    defaultValues: { kind: 'gmail', connection: '' },
    onSubmit: async (body) => {
      const m = await joinPool(org.slug, body);
      notifySuccess(`${m.email} is in the pool. Switch it on when the plan is right.`);
      onDone();
      onClose();
    },
  });
  const kind = form.watch('kind');
  const list = data ? (kind === 'gmail' ? data.gmail : data.senders) : [];
  const waiting = kind === 'gmail' ? list.filter((a) => a.warmup !== 'ready') : [];
  const joinable = list.length - waiting.length;
  return (
    <FormDialog title="Add a mailbox" submitLabel="Add" busyLabel="Adding…" form={form} onClose={onClose} description="Choose a mailbox that is connected in Integrations. It starts switched off.">
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data?.note && <Alert severity="warning">{data.note}</Alert>}
      {data && (
        <>
          <FormSelect name="kind" label="Kind" options={KINDS} />
          <FormSelect
            name="connection" label="Mailbox" required none={list.length ? 'Choose one' : 'None connected'}
            options={list.map((a) => ({ value: a.id, label: kind === 'gmail' ? `${a.address} · ${permissionOf(a)[0]}` : a.address, disabled: kind === 'gmail' && a.warmup !== 'ready' }))}
            hint={list.length ? (joinable ? undefined : 'None of them has given the warm-up its permission yet. Authorize one below.') : 'Connect one under Integrations first.'}
          />
          {waiting.length > 0 && (
            <Stack spacing={1}>
              <Typography variant="body2" color="text.secondary">The warm-up reads, sorts and sends mail as a Gmail mailbox, so Google asks its owner once. These mailboxes cannot join before:</Typography>
              {waiting.map((a) => <NeedsPermission key={a.id} account={a} busy={busy} onAuthorize={(c) => void authorize(c)} />)}
            </Stack>
          )}
          {kind === 'gmail' && list.length > 0 && <Button variant="text" disabled={busy} onClick={() => onConnect(data.gmail)} sx={{ alignSelf: 'flex-start' }}>Connect another Gmail mailbox</Button>}
          {problem && <Alert severity="error">{problem}</Alert>}
        </>
      )}
    </FormDialog>
  );
}

function LimitsDialog({ mailbox: m, onClose, onDone }: Readonly<{ mailbox: WarmMailbox; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const languages = useChoices('warmup-mailboxes', 'languages');
  const form = useSchemaForm(warmupLimitsSchema, {
    defaultValues: { maxPerDay: m.maxPerDay === null ? '' : String(m.maxPerDay), replyRate: m.replyRate === null ? '' : String(m.replyRate), languages: m.languages },
    onSubmit: async (body) => {
      await saveLimits(org.slug, m.id, { maxPerDay: body.maxPerDay ?? null, replyRate: body.replyRate ?? null, languages: body.languages });
      notifySuccess('Limits saved.');
      onDone();
      onClose();
    },
  });
  return (
    <FormDialog title={`Limits of ${m.email}`} submitLabel="Save" busyLabel="Saving…" form={form} onClose={onClose} description="What you leave empty follows the plan.">
      <FormNumber name="maxPerDay" label="Most emails a day" hint="0 to 100. Empty follows the plan; 0 sends none." />
      <FormNumber name="replyRate" label="Answers to what it receives (%)" hint="0 to 100. Empty follows the plan." />
      <FormCheckboxes name="languages" label="Languages of its mails" options={languages.offered()} hint="None chosen follows the plan." />
    </FormDialog>
  );
}

function One({ mailbox: m, onChanged, onLimits }: Readonly<{ mailbox: WarmMailbox; onChanged: () => void; onLimits: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [label, tone] = STATUS[m.status];
  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    try {
      await work();
    } catch (e) {
      setProblem(errorMessage(e));
    }
    setBusy(false);
  };
  const flip = () => run(async () => {
    await switchMailbox(org.slug, m.id, !m.enabled);
    onChanged();
  });
  const authorize = () => run(async () => go((await authorizeAccount(org.slug, m.connection)).url));
  const now = () => run(async () => {
    notifySuccess(reportLine(await runMailbox(org.slug, m.id)));
    onChanged();
  });
  const remove = async () => {
    const sure = await confirm({ title: `Remove ${m.email} from the pool?`, message: 'Its warm-up history goes too. The mailbox stays connected in Integrations.', destructive: true, confirmLabel: 'Remove' });
    if (sure) await run(async () => { await leavePool(org.slug, m.id); onChanged(); });
  };
  const own = [m.maxPerDay !== null && `at most ${m.maxPerDay} a day`, m.replyRate !== null && `answers ${m.replyRate}%`, m.languages.length > 0 && `${m.languages.length} own language${m.languages.length === 1 ? '' : 's'}`].filter(Boolean);
  return (
    <Card title={m.email} action={<StatusChip label={label} tone={tone} />}>
      <Stack spacing={1.25}>
        <Typography variant="body2" color="text.secondary">
          {m.kind === 'gmail' ? 'Gmail mailbox' : 'Email sender'}
          {m.enabled && ` · day ${m.day} · sends up to ${m.todayQuota} today`}
          {m.startedAt && ` · started ${formatDateTime(m.startedAt)}`}
        </Typography>
        {m.kind === 'gmail' && m.warmup && (
          <Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}>
            <Typography variant="body2">Permission</Typography>
            <StatusChip label={WARMUP[m.warmup][0]} tone={WARMUP[m.warmup][1]} />
          </Stack>
        )}
        <Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}>
          <Typography variant="body2">Health</Typography>
          <StatusChip label={m.health === null ? 'Not enough mail yet' : percent(m.health)} tone={toneOf(m.health)} />
        </Stack>
        <Typography variant="body2">
          Last 7 days: {count(m.sent7d)} sent · {count(m.inbox7d)} reached an inbox · {count(m.spam7d)} in spam · {count(m.replies7d)} answers
        </Typography>
        {own.length > 0 && <Typography variant="body2" color="text.secondary">Own limits: {own.join(' · ')}</Typography>}
        {m.lastError && <Alert severity={m.status === 'error' ? 'error' : 'warning'}>{m.lastError}</Alert>}
        {problem && <Alert severity="error">{problem}</Alert>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {m.kind === 'gmail' && m.warmup && m.warmup !== 'ready' && (
            <Button variant="contained" disabled={busy} onClick={() => void authorize()} aria-label={`${authorizeLabel(m)}: ${m.email}`}>{authorizeLabel(m)}</Button>
          )}
          {m.status !== 'error' && <Button variant="outlined" disabled={busy} onClick={() => void flip()} aria-label={`${m.enabled ? 'Switch off' : 'Switch on'}: ${m.email}`}>{m.enabled ? 'Switch off' : 'Switch on'}</Button>}
          {m.enabled && m.status !== 'error' && <Button variant="outlined" disabled={busy} onClick={() => void now()} aria-label={`Run now: ${m.email}`}>Run now</Button>}
          <Button variant="outlined" disabled={busy} onClick={onLimits} aria-label={`Limits: ${m.email}`}>Limits</Button>
          <Button color="error" disabled={busy} onClick={() => void remove()} aria-label={`Remove: ${m.email}`}>Remove</Button>
        </Stack>
      </Stack>
    </Card>
  );
}

export function WarmupMailboxes() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Pool>(poolPath(org.slug));
  const [adding, setAdding] = useState(false);
  const [connecting, setConnecting] = useState<Account[] | null>(null);
  const [limits, setLimits] = useState<WarmMailbox | null>(null);
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const full = data.items.length >= data.most;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title="Mailboxes" description={`The pool holds up to ${data.most} mailboxes. A mailbox that is switched on sends and answers by the plan.`}
        actions={<Button variant="contained" disabled={full} onClick={() => setAdding(true)}>Add a mailbox</Button>}
      />
      {full && <Alert severity="info">The pool is full. Remove a mailbox to add another.</Alert>}
      {data.items.length === 0 && <Empty>No mailbox yet. Add a connected Gmail mailbox or an email sender to start.</Empty>}
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 360px), 1fr))', gap: 2, alignItems: 'start' }}>
        {data.items.map((m) => <One key={m.id} mailbox={m} onChanged={reload} onLimits={() => setLimits(m)} />)}
      </Box>
      {adding && <JoinDialog onClose={() => setAdding(false)} onDone={reload} onConnect={(apps) => { setAdding(false); setConnecting(apps); }} />}
      {connecting && <ConnectDialog apps={connecting} onClose={() => setConnecting(null)} />}
      {limits && <LimitsDialog mailbox={limits} onClose={() => setLimits(null)} onDone={reload} />}
    </Stack>
  );
}
