/**
 * The WhatsApp connections this portal may use: whether each works, its credit, what WhatsApp thinks of the number,
 * and asking the provider again. The keys stay in Integrations; nothing here shows or takes one.
 */
import { canManage, Card, errorMessage, formatDateTime, formatMoney, notifySuccess, SectionHeader, StatusChip, type Tone, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { count, Empty, Loading, Problem } from './common.tsx';
import { type Account, accountsPath, askDeliveries, type Line, type Look, lookAt, readTemplates } from './whatsappApi.ts';

const STATE: Record<Line['state'], [string, Tone]> = { ok: ['Good', 'good'], warn: ['Look at this', 'warn'], bad: ['Problem', 'bad'], info: ['Note', 'neutral'] };

function Lines({ title, lines }: Readonly<{ title: string; lines: Line[] }>) {
  return (
    <Box>
      <Typography variant="subtitle2" component="h3">{title}</Typography>
      <Stack component="ul" aria-label={title} sx={{ listStyle: 'none', m: 0, p: 0 }}>
        {lines.map((l) => (
          <Stack component="li" key={l.id} direction="row" sx={{ gap: 1, py: 0.75, alignItems: 'flex-start' }}>
            <Box sx={{ flexGrow: 1, minWidth: 0 }}>
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{l.label}</Typography>
              {l.detail && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{l.detail}</Typography>}
            </Box>
            <StatusChip label={STATE[l.state][0]} tone={STATE[l.state][1]} />
          </Stack>
        ))}
      </Stack>
    </Box>
  );
}

function Credit({ account: { balance, tells } }: Readonly<{ account: Account }>) {
  if (!balance) {
    return <Typography variant="body2" color="text.secondary">{tells.balance ? 'Credit: not asked yet.' : 'The provider does not tell its credit here; look it up in its own dashboard.'}</Typography>;
  }
  const amount = formatMoney(balance.amount, balance.currency);
  return balance.low
    ? <Alert severity="warning">Only {amount} of credit left. Without credit nothing goes out: add some at the provider.</Alert>
    : <Typography variant="body2">Credit: {amount}{balance.at && <Typography component="span" variant="caption" color="text.secondary"> on {formatDateTime(balance.at)}</Typography>}</Typography>;
}

function Templates({ templates: t }: Readonly<{ templates: Account['templates'] }>) {
  const known = t.count === null ? 'Templates: not read yet.' : `${count(t.count)} templates${t.at ? `, read ${formatDateTime(t.at)}` : ''}.`;
  return (
    <>
      <Typography variant="body2">{t.reads || known}</Typography>
      {t.error && <Alert severity="error">{t.error}</Alert>}
      {t.writes && <Typography variant="body2" color="text.secondary">{t.writes}</Typography>}
    </>
  );
}

type Busy = 'look' | 'ask' | 'read' | '';

function One({ account, manager, onChanged }: Readonly<{ account: Account; manager: boolean; onChanged: () => void }>) {
  const { org } = usePortal();
  const [look, setLook] = useState<Look | null>(null);
  const [busy, setBusy] = useState<Busy>('');
  const [problem, setProblem] = useState<string | null>(null);
  const a = look?.account ?? account;
  const run = async (what: Busy, work: () => Promise<void>) => {
    setBusy(what);
    setProblem(null);
    try {
      await work();
    } catch (e) {
      setProblem(errorMessage(e));
    }
    setBusy('');
  };
  const check = () => run('look', async () => setLook(await lookAt(org.slug, a.id)));
  const ask = () => run('ask', async () => {
    const { asked, news } = await askDeliveries(org.slug, a.id);
    notifySuccess(asked ? `Asked about ${count(asked)} messages; ${count(news)} changed. The log shows them.` : 'No message waits for news.');
  });
  const read = () => run('read', async () => {
    const done = await readTemplates(org.slug, a.id);
    notifySuccess(done.busy ? 'They are being read already.' : `${count(done.count)} templates read.`);
    setLook(null);
    onChanged();
  });
  const button = (what: Busy, label: string, working: string, act: () => Promise<void>) => (
    <Button variant="outlined" disabled={busy !== ''} onClick={() => void act()} aria-label={`${busy === what ? working : label}: ${a.name}`}>{busy === what ? working : label}</Button>
  );
  return (
    <Card title={a.name} action={<StatusChip label={a.works ? 'Works' : 'Does not work'} tone={a.works ? 'good' : 'bad'} />}>
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary">{a.provider}{a.isDefault && ' · Used unless another is chosen'}</Typography>
        {a.problem && <Alert severity="error">{a.problem}</Alert>}
        <Credit account={a} />
        <Templates templates={a.templates} />
        {look && look.number.length > 0 && <Lines title="Number" lines={look.number} />}
        {look && look.checks.length > 0 && <Lines title="Checks" lines={look.checks} />}
        {problem && <Alert severity="error">{problem}</Alert>}
        {manager && (
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            {button('look', 'Check now', 'Checking…', check)}
            {a.tells.status && button('ask', 'Ask what became of messages', 'Asking…', ask)}
            {!a.templates.reads && button('read', 'Read templates again', 'Reading…', read)}
          </Stack>
        )}
        {!a.tells.status && <Typography variant="caption" color="text.secondary">This provider reports deliveries by itself; it cannot be asked later.</Typography>}
      </Stack>
    </Card>
  );
}

export function WhatsappAccounts({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const { data, error, reload } = useApi<{ items: Account[] }>(accountsPath(org.slug));
  const manager = canManage(session, org);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The numbers your WhatsApp messages go out from. They are connected in the Integrations portal, through the official WhatsApp API." />
      {!manager && <Alert severity="info">Only owners and admins of the organization can ask the provider.</Alert>}
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data?.items.length === 0 && <Empty>No WhatsApp connection yet. An owner or admin adds one in the Integrations portal.</Empty>}
      {data && (
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 360px), 1fr))', gap: 2, alignItems: 'start' }}>
          {data.items.map((a) => <One key={a.id} account={a} manager={manager} onChanged={reload} />)}
        </Box>
      )}
    </Stack>
  );
}
