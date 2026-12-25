/**
 * Mail automation: the inboxes that are read for new emails. Connecting one goes to the provider's own sign-in page
 * and back here; Integrations keeps the permission. What happens with the mails is Support's, and only shown.
 */
import {
  canManage, Card, errorMessage, FormDialog, formatDateTime, FormSelect, FormText, KeyValues, notifySuccess, notifyWarning, SectionHeader, StatusChip, type Tone, useApi, useConfirm,
  usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { count, Empty, go, Loading, Problem } from './common.tsx';
import { addMailbox, connectMailbox, disconnectMailbox, type Mailbox, type Mailboxes as All, mailboxesPath, readMailbox, type Rule, stopMailbox } from './mailboxApi.ts';
import { newMailboxSchema } from './schemas.ts';

const OPENS: Record<Rule['opens'], string> = { support: 'A support ticket', problem: 'A reported problem' };
function ruleLines(r: Rule): Array<[string, string]> {
  return [['Each email opens', OPENS[r.opens]], ['Reply promise', r.promise || '—'], ['Reply worded by', r.ai ? 'AI' : 'The template'], ['Support', r.answers ? 'Answers' : 'Switched off there']];
}

function stateOf(m: Mailbox): [string, Tone] {
  if (m.state === 'off') return ['Switched off', 'neutral'];
  if (m.state === 'error') return ['Problem', 'bad'];
  if (m.state === 'disconnected') return ['Not connected', 'neutral'];
  if (!m.reads) return ['Only sends', 'neutral'];
  return m.lastError ? ['Cannot be read', 'bad'] : ['Read for new emails', 'good'];
}

function AddDialog({ apps, onClose }: Readonly<{ apps: Mailbox[]; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(newMailboxSchema, {
    defaultValues: { like: apps[0]!.id, name: '' },
    onSubmit: async (values) => go((await addMailbox(org.slug, values)).url),
  });
  return (
    <FormDialog title="Connect another mailbox" submitLabel="Go to sign-in" busyLabel="One moment…" form={form} onClose={onClose} description="You sign in at the provider and allow reading and sending. You come back here afterwards; nobody here sees the password.">
      <FormText name="name" label="Name" required hint="For you, for example Sales inbox." />
      <FormSelect name="like" label="Sign in through the app of" options={apps.map((a) => ({ value: a.id, label: `${a.name} (${a.provider})` }))} />
    </FormDialog>
  );
}

type Work = 'connect' | 'read' | 'stop' | 'disconnect';

function One({ mailbox: m, manager, support, integrations, onChanged }: Readonly<{ mailbox: Mailbox; manager: boolean; support: string; integrations: string; onChanged: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [busy, setBusy] = useState<Work | ''>('');
  const [problem, setProblem] = useState<string | null>(null);
  const [label, tone] = stateOf(m);
  const run = async (what: Work, work: () => Promise<void>) => {
    setBusy(what);
    setProblem(null);
    try {
      await work();
    } catch (e) {
      setProblem(errorMessage(e));
    }
    setBusy('');
  };
  const connect = () => run('connect', async () => go((await connectMailbox(org.slug, m.id)).url));
  const read = () => run('read', async () => {
    const { told, busy: already, started } = await readMailbox(org.slug, m.id);
    if (already) notifySuccess('It is being read already.');
    else notifySuccess(started ? 'From now on new emails are read.' : `${count(told)} new emails.`);
    onChanged();
  });
  const stop = async () => {
    if (!(await confirm({ title: `Stop reading ${m.name}?`, message: 'New emails open no tickets and get no reply from here. Emails can still be sent through it.', confirmLabel: 'Stop reading' }))) return;
    await run('stop', async () => { await stopMailbox(org.slug, m.id); onChanged(); });
  };
  const disconnect = async () => {
    const message = m.added ? 'It is no longer read, nothing is sent through it any more, and it goes from this list.' : 'It is no longer read, and nothing is sent through it any more. You can connect it again.';
    if (!(await confirm({ title: `Disconnect ${m.name}?`, message, destructive: true, confirmLabel: 'Disconnect' }))) return;
    await run('disconnect', async () => {
      const { note } = await disconnectMailbox(org.slug, m.id);
      if (note) notifyWarning(note);
      else notifySuccess(`${m.name} is disconnected.`);
      onChanged();
    });
  };
  const signedIn = m.state === 'connected' || m.state === 'error';
  // A mailbox read over IMAP has a password, not a sign-in page.
  const password = m.kind === 'smtp';
  const reads = m.state === 'connected' && m.reads;
  const button = (what: Work, text: string, act: () => Promise<void>, color?: 'error') => (
    <Button variant={color ? 'text' : 'outlined'} color={color} disabled={busy !== ''} onClick={() => void act()} aria-label={`${text}: ${m.name}`}>{text}</Button>
  );
  return (
    <Card title={m.address || m.name} action={<StatusChip label={label} tone={tone} />}>
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
          {[m.address && m.name, m.provider, m.connectedAt && `connected ${formatDateTime(m.connectedAt)}`].filter(Boolean).join(' · ')}
        </Typography>
        {m.problem && <Alert severity="error">{m.problem}</Alert>}
        {m.lastError && <Alert severity="error">{m.lastError}</Alert>}
        {reads && <Typography variant="body2">{m.reading ? 'Being read now.' : m.lastReadAt ? `Last read ${formatDateTime(m.lastReadAt)}. It is read every two minutes.` : 'Not read yet; the first time is within a minute.'}</Typography>}
        {m.rule && <KeyValues items={ruleLines(m.rule)} />}
        {reads && !m.rule?.takes && (
          <Alert severity="info">Support does not take its emails yet. Choose this address in <Link href={support}>Support, Mail automation</Link>.</Alert>
        )}
        {problem && <Alert severity="error">{problem}</Alert>}
        {manager && m.state !== 'off' && (
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            {password && <Button variant="outlined" href={integrations}>Settings in Integrations</Button>}
            {!password && button('connect', m.state === 'disconnected' ? 'Connect' : m.state === 'connected' && !m.reads ? 'Read its emails' : 'Connect again', connect)}
            {reads && button('read', 'Read now', read)}
            {reads && button('stop', 'Stop reading', stop)}
            {!password && (signedIn || m.added) && button('disconnect', signedIn ? 'Disconnect' : 'Remove', disconnect, 'error')}
          </Stack>
        )}
      </Stack>
    </Card>
  );
}

/** What the sign-in page sent the browser back with. It stays until it is closed, as it is said nowhere else. */
function useOutcome() {
  const [params, setParams] = useSearchParams();
  const [outcome, setOutcome] = useState<{ error: string } | { connected: string } | null>(null);
  useEffect(() => {
    const error = params.get('error');
    const connected = params.get('connected');
    if (!error && !connected) return;
    setOutcome(error ? { error } : { connected: connected! });
    setParams((now) => { now.delete('error'); now.delete('connected'); return now; }, { replace: true });
  }, [params, setParams]);
  return [outcome, () => setOutcome(null)] as const;
}

export function Mailboxes({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const { data, error, reload } = useApi<All>(mailboxesPath(org.slug));
  const [outcome, close] = useOutcome();
  const [adding, setAdding] = useState(false);
  const manager = canManage(session, org);
  const apps = data?.items.filter((m) => m.kind !== 'smtp') ?? [];
  const came = outcome && 'connected' in outcome ? data?.items.find((m) => m.id === outcome.connected) : undefined;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Inboxes that are read for new emails. Each email goes to Support once, which opens a ticket and answers."
        actions={manager && apps.length > 0 && <Button variant="contained" onClick={() => setAdding(true)}>Connect another mailbox</Button>}
      />
      {!manager && <Alert severity="info">Only owners and admins of the organization can connect mailboxes.</Alert>}
      {outcome && 'error' in outcome && <Alert severity="error" onClose={close}>The mailbox was not connected. {outcome.error}</Alert>}
      {came && <Alert severity="success" onClose={close}>{came.address || came.name} is connected. Emails that arrive from now on are read.</Alert>}
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data?.items.length === 0 && (
        <Empty>No mailbox yet. The first one needs the organization's own Google or Microsoft app: an owner or admin enters it once under <Link href={data.integrations}>Integrations, Connections</Link>, and connects mailboxes here afterwards. Any other mailbox is read over IMAP: add an SMTP connection there with its IMAP host.</Empty>
      )}
      {data && (
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 360px), 1fr))', gap: 2, alignItems: 'start' }}>
          {data.items.map((m) => <One key={m.id} mailbox={m} manager={manager} support={data.support} integrations={data.integrations} onChanged={reload} />)}
          {data.waiting.map((r) => (
            <Card key={r.address} title={r.address} action={<StatusChip label="Not connected" tone="warn" />}>
              <Stack spacing={1.5}>
                <Typography variant="body2">Support has a rule for this address, but its inbox is not connected{r.takes ? ', so no email arrives' : ''}.</Typography>
                <KeyValues items={ruleLines(r)} />
              </Stack>
            </Card>
          ))}
        </Box>
      )}
      {adding && <AddDialog apps={apps} onClose={() => setAdding(false)} />}
    </Stack>
  );
}
