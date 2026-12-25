/**
 * My mailboxes: a member connects their own Gmail or Microsoft mailbox and sends emails from it. Integrations keeps
 * the permission, which is for sending only, and shows a mailbox to nobody but its owner.
 */
import { Card, errorMessage, formatDateTime, notifySuccess, notifyWarning, SectionHeader, StatusChip, useApi, useConfirm, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, go, Loading, Problem } from './common.tsx';
import { actOnMine, addMine, type OwnMailbox, type OwnMailboxes, ownMailboxesPath, useOutcome } from './mailboxApi.ts';

/** Does one thing at a time and keeps what went wrong. */
function useWork() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    await work().catch((e: unknown) => setProblem(errorMessage(e)));
    setBusy(false);
  };
  return { busy, problem, run };
}

function One({ mailbox: m, onChanged }: Readonly<{ mailbox: OwnMailbox; onChanged: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { busy, problem, run } = useWork();
  const works = m.state === 'connected';
  const connect = () => run(async () => go((await actOnMine(org.slug, m.id, 'connect')).url));
  const test = () => run(async () => {
    const { to } = await actOnMine(org.slug, m.id, 'test');
    notifySuccess(`A test email is on its way to ${to}.`);
  });
  const usual = () => run(async () => {
    await actOnMine(org.slug, m.id, 'usual');
    onChanged();
  });
  const disconnect = async () => {
    if (!(await confirm({ title: `Disconnect ${m.address}?`, message: 'No email is sent from it any more. You can connect it again.', destructive: true, confirmLabel: 'Disconnect' }))) return;
    await run(async () => {
      const { note } = await actOnMine(org.slug, m.id, 'disconnect');
      if (note) notifyWarning(note);
      else notifySuccess(`${m.address} is disconnected.`);
      onChanged();
    });
  };
  const button = (text: string, act: () => Promise<void>, color?: 'error') => (
    <Button variant={color ? 'text' : 'outlined'} color={color} disabled={busy} onClick={() => void act()} aria-label={`${text}: ${m.address}`}>{text}</Button>
  );
  return (
    <Card title={m.address} action={<StatusChip label={works ? (m.usual ? 'Used for your emails' : 'Connected') : 'Sign in again'} tone={works ? 'good' : 'warn'} />}>
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary">{[m.provider, m.connectedAt && `connected ${formatDateTime(m.connectedAt)}`].filter(Boolean).join(' · ')}</Typography>
        {m.problem && <Alert severity="error">{m.problem}</Alert>}
        {problem && <Alert severity="error">{problem}</Alert>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {works && button('Send a test', test)}
          {works && !m.usual && button('Use for my emails', usual)}
          {!works && button('Connect again', connect)}
          {button('Disconnect', disconnect, 'error')}
        </Stack>
      </Stack>
    </Card>
  );
}

export function MyMailboxes({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<OwnMailboxes>(ownMailboxesPath(org.slug));
  const [outcome, close] = useOutcome();
  const { busy, problem, run } = useWork();
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Your own mailboxes, to send emails from in New message and in the CRM. They are only for sending: nothing in them is read, and nobody else can use or see them here."
        actions={data?.apps.map((a) => <Button key={a.id} variant="contained" disabled={busy} onClick={() => void run(async () => go((await addMine(org.slug, a.id)).url))}>Connect {a.name}</Button>)}
      />
      {outcome && 'error' in outcome && <Alert severity="error" onClose={close}>The mailbox was not connected. {outcome.error}</Alert>}
      {outcome && 'connected' in outcome && <Alert severity="success" onClose={close}>Your mailbox is connected. Send a test to see how its emails look.</Alert>}
      {problem && <Alert severity="error">{problem}</Alert>}
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data?.items.length === 0 && (
        <Empty>
          {data.apps.length > 0
            ? 'No mailbox yet. You sign in at the provider and allow sending; you come back here afterwards.'
            : <>No mailbox can be connected yet. An owner or admin first enters the organization's own Google or Microsoft app under <Link href={data.integrations}>Integrations, Connections</Link>.</>}
        </Empty>
      )}
      {data && data.items.length > 0 && (
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 360px), 1fr))', gap: 2, alignItems: 'start' }}>
          {data.items.map((m) => <One key={m.id} mailbox={m} onChanged={reload} />)}
        </Box>
      )}
    </Stack>
  );
}
