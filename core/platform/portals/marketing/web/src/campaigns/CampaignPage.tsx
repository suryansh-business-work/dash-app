/** One campaign: the message as a person gets it, who it reaches, launching and steering it, and how it went. */
import {
  canManage, Card, formatDateTime, FunnelChart, HtmlPreview, KeyValues, SectionHeader, Stat, TrendChart, UrlTabs,
  useApi, useConfirm, usePolling, usePortal, type ConfirmOptions,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num, str } from '../api.ts';
import { Loading, plural, Problem, Status, useRun } from '../common.tsx';
import { CostCard } from '../WhatsApp.tsx';
import { Brought } from './Brought.tsx';
import { act, detailPath, duplicate, peoplePath, previewPath, sends, submit, type Action, type AudienceCheck as Check, type Detail, type Preview, type Reason } from './api.ts';
import { AudienceCheck } from './AudienceCheck.tsx';
import { SubmitDialog, TestDialog } from './dialogs.tsx';
import { FollowUps } from './FollowUps.tsx';
import { Recipients } from './Recipients.tsx';
import { Series } from './Series.tsx';
import { SocialCampaign } from './SocialCampaign.tsx';

type Props = Readonly<{ id: string; onBack: () => void; onEdit: () => void; onOpen: (id: string) => void }>;

const ASK: Partial<Record<Action, ConfirmOptions>> = {
  launch: { title: 'Launch this campaign?', message: 'The message can no longer change, and what went out cannot be taken back.', confirmLabel: 'Launch' },
  cancel: { title: 'Cancel this campaign?', message: 'Nobody else gets it. This cannot be undone.', confirmLabel: 'Cancel campaign', cancelLabel: 'Keep it', destructive: true },
  retry: { title: 'Send the failed messages again?', confirmLabel: 'Send again' },
};
const DONE: Record<Action, string> = {
  launch: 'Campaign launched.', pause: 'Campaign paused.', resume: 'Campaign goes on.', cancel: 'Campaign cancelled.', retry: 'Sending the failed messages again.',
  withdraw: 'Taken back. You can change it again.',
};
/** What a manager can do in each state. */
const MOVES: Record<string, Array<[Action, string]>> = {
  planned: [['launch', 'Launch']],
  'pending-approval': [['launch', 'Approve and launch']],
  scheduled: [['pause', 'Pause'], ['cancel', 'Cancel']],
  active: [['pause', 'Pause'], ['cancel', 'Cancel']],
  paused: [['resume', 'Resume'], ['cancel', 'Cancel']],
};

export function CampaignPage({ id, onBack, onEdit, onOpen }: Props) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const manager = canManage(session, org);
  const detail = useApi<Detail>(detailPath(org.slug, id));
  const v = detail.data?.campaign.values ?? {};
  const ours = sends(v.channel);
  const preview = useApi<Preview>(ours ? previewPath(org.slug, id, '') : null);
  const [dialog, setDialog] = useState<'test' | 'submit' | null>(null);
  const [busy, start] = useRun();
  const status = str(v.status);
  usePolling(detail.reload, { intervalMs: 15_000, enabled: ours && status === 'active' });

  if (!detail.data) return detail.error ? <Problem error={detail.error} retry={detail.reload} /> : <Loading />;
  if (v.channel === 'social') return <SocialCampaign id={id} onBack={onBack} onOpen={onOpen} />;
  const { counts, quietNow } = detail.data;
  const failed = counts.failed ?? 0;
  const launched = Boolean(str(v.launchedAt));
  const draft = !launched && status !== 'pending-approval';
  const checks = preview.data?.checks ?? [];
  const warnings = checks.filter((c) => c.level === 'warning');
  const problems = [...Object.values(preview.data?.problems ?? {}), ...checks.filter((c) => c.level === 'error').map((c) => c.text)];

  const run = async (work: () => Promise<unknown>, done: string) => {
    await start(work, done);
    detail.reload();
    preview.reload();
  };
  const steer = async (action: Action) => {
    const ask = ASK[action];
    if (ask && !(await confirm(ask))) return;
    await run(() => act(org.slug, id, action), DONE[action]);
  };
  const copy = () => run(async () => onOpen((await duplicate(org.slug, id)).campaign.id), 'Copied. This is the new campaign.');
  const moves = manager && ours ? MOVES[status] ?? [] : [];

  return (
    <Stack spacing={2}>
      <div><Button size="small" color="inherit" onClick={onBack}>Back to campaigns</Button></div>
      <SectionHeader
        title={str(v.name)}
        description={str(v.goal)}
        actions={(
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
            <Status value={status} />
            {ours && draft && <Button onClick={onEdit}>Edit</Button>}
            {ours && <Button onClick={() => setDialog('test')}>Send a test</Button>}
            {ours && <Button onClick={() => void copy()} disabled={busy}>Duplicate</Button>}
            {ours && draft && <Button onClick={() => setDialog('submit')} disabled={problems.length > 0}>Ask for approval</Button>}
            {status === 'pending-approval' && <Button onClick={() => void steer('withdraw')} disabled={busy}>Take back</Button>}
            {manager && failed > 0 && ['completed', 'failed'].includes(status) && <Button onClick={() => void steer('retry')} disabled={busy}>Retry {failed} failed</Button>}
            {moves.map(([action, label]) => {
              const main = action === 'launch' || action === 'resume';
              return (
                <Button key={action} variant={main ? 'contained' : 'text'} color={action === 'cancel' ? 'error' : 'primary'} disabled={busy || (action === 'launch' && problems.length > 0)} onClick={() => void steer(action)}>
                  {label}
                </Button>
              );
            })}
          </Stack>
        )}
      />
      {!ours && <Alert severity="info">This campaign runs outside this portal. Keep its budget and results up to date under “Budgets and other channels”.</Alert>}
      {str(v.error) && <Alert severity="error">{str(v.error)}</Alert>}
      {quietNow && <Alert severity="info">These are quiet hours, so messages wait until they are over.</Alert>}
      {status === 'scheduled' && <Alert severity="info">Goes out {formatDateTime(str(v.scheduledAt))}.</Alert>}
      {!launched && problems.length > 0 && <Alert severity="warning">Before it can go out: {problems.join('. ')}.</Alert>}
      {!launched && warnings.length > 0 && (
        <Alert severity="info">
          Worth a look before it goes out:
          <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{warnings.map((c) => <li key={c.text}>{c.text}</li>)}</Box>
        </Alert>
      )}
      {v.channel === 'whatsapp' && <CostCard key={status} campaign={id} />}
      {ours ? (
        <UrlTabs
          param="view"
          label="Campaign sections"
          items={[
            ...(launched ? [
              { value: 'results', label: 'Results', content: <Results detail={detail.data} /> },
              { value: 'brought', label: 'What it brought', count: counts.converted, content: <Brought campaign={id} /> },
              { value: 'people', label: 'People', count: counts.all, content: <Recipients campaign={id} name={str(v.name)} counts={counts} onOpen={onOpen} /> },
            ] : []),
            { value: 'message', label: 'Message', content: <Message id={id} email={v.channel === 'email'} /> },
            ...(launched ? [] : [{ value: 'audience', label: 'Who gets it', content: <AudienceCheck campaign={id} editable={draft} /> }]),
            { value: 'next', label: 'What happens next', content: <Stack spacing={2}><FollowUps campaign={id} /><Series campaign={id} onOpen={onOpen} /></Stack> },
          ]}
        />
      ) : <Facts detail={detail.data} />}
      {dialog === 'test' && <TestDialog id={id} email={v.channel === 'email'} onClose={() => setDialog(null)} />}
      {dialog === 'submit' && (
        <SubmitDialog
          what="The campaign"
          approving="Approving it launches it."
          send={(reviewer, note) => submit(org.slug, id, reviewer, note)}
          onClose={() => setDialog(null)}
          onDone={() => {
            setDialog(null);
            detail.reload();
          }}
        />
      )}
    </Stack>
  );
}

function Facts({ detail }: Readonly<{ detail: Detail }>) {
  const { values: v, refs } = detail.campaign;
  const at = (k: string) => (str(v[k]) ? formatDateTime(str(v[k])) : null);
  return (
    <Card title="About">
      <KeyValues
        items={[
          ['Audience', refs?.audience?.title ?? null],
          ['Launched', at('launchedAt')],
          ['Launched by', str(v.launchedBy) || null],
          ['Finished', at('sentAt')],
          ['People', num(v.recipients)],
          ['Unsubscribed', num(v.unsubscribes)],
        ]}
      />
    </Card>
  );
}

const Quiet = ({ children }: Readonly<{ children: string }>) => <Typography variant="body2" color="text.secondary">{children}</Typography>;

function Results({ detail }: Readonly<{ detail: Detail }>) {
  const { counts: n, links, buttons, machineOpens, leftOut, failures } = detail;
  const stage = (key: string, label: string) => ({ key, label, count: n[key]! });
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(5, 1fr)' } }}>
        <Stat label="Waiting" value={n.waiting} />
        <Stat label="Not reached" value={n.failed} hint={`${n.skipped} left out`} />
        <Stat label="Replied" value={n.replied} hint="Wrote back by email or on WhatsApp" />
        <Stat label="Unsubscribed" value={n.unsubscribed} />
        <Stat label="Opened by machines" value={machineOpens} hint="Mail apps that load pictures by themselves; not counted as people" />
      </Box>
      <Paper variant="outlined" sx={{ p: 2 }}>
        <FunnelChart title="From sent to a result" unit="people" stages={[stage('reached', 'Sent'), stage('delivered', 'Delivered'), stage('opened', 'Opened'), stage('clicked', 'Clicked'), stage('converted', 'Brought a result')]} />
      </Paper>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } }}>
        <Card title="Links people pressed">
          {links.length === 0 && buttons.length === 0 && <Quiet>The message has no links.</Quiet>}
          {links.map((l) => (
            <Typography key={l.url} variant="body2" sx={{ overflowWrap: 'anywhere' }}>{l.url}: {plural(l.clicks, 'click', 'clicks')} by {plural(l.people, 'person', 'people')}</Typography>
          ))}
          {buttons.map((b) => (
            <Typography key={b.url} variant="body2" sx={{ overflowWrap: 'anywhere' }}>Button “{b.text}”, {b.url}: {b.clicks === null ? 'not counted, it opens no short link of yours' : plural(b.clicks, 'click', 'clicks')}</Typography>
          ))}
        </Card>
        <Reasons title="Why people were left out" items={leftOut} />
        <Reasons title="Why messages failed" items={failures} />
      </Box>
      <Moments detail={detail} />
      <Facts detail={detail} />
    </Stack>
  );
}

const WHERE: Array<[string, string]> = [['device', 'Devices'], ['os', 'Systems'], ['browser', 'Browsers'], ['country', 'Countries']];
const seriesOf = (all: Array<{ opens: number; clicks: number }>) => [{ key: 'opens', label: 'Opens', data: all.map((x) => x.opens) }, { key: 'clicks', label: 'Clicks', data: all.map((x) => x.clicks) }];
const hour = (h: number) => `${String(h % 24).padStart(2, '0')}:00`;

/** When people opened the message and pressed its links, and where they were. */
function Moments({ detail }: Readonly<{ detail: Detail }>) {
  const { facts, days, hours } = detail;
  if (days.length === 0) return <Card title="When and where"><Quiet>Nobody opened it yet.</Quiet></Card>;
  const busy = hours.map((h) => h.opens + h.clicks);
  const best = busy.indexOf(Math.max(...busy));
  return (
    <>
      <Card title="Opens and clicks by day">
        <TrendChart title="Opens and clicks by day" labels={days.map((d) => d.day)} series={seriesOf(days)} />
      </Card>
      <Card title="Opens and clicks by hour">
        <Quiet>{`Most of them between ${hour(best)} and ${hour(best + 1)}.`}</Quiet>
        <TrendChart title="Opens and clicks by hour" labels={hours.map((_, h) => hour(h))} series={seriesOf(hours)} />
      </Card>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
        {WHERE.map(([key, title]) => (
          <Card key={key} title={title}>{facts[key]!.map((f) => <Typography key={f.value} variant="body2" sx={{ overflowWrap: 'anywhere' }}>{f.value === 'unknown' ? 'Not known' : f.value}: {f.count}</Typography>)}</Card>
        ))}
      </Box>
    </>
  );
}

function Reasons({ title, items }: Readonly<{ title: string; items: Reason[] }>) {
  if (items.length === 0) return null;
  return <Card title={title}>{items.map((r) => <Typography key={r.reason} variant="body2">{r.reason}: {r.count}</Typography>)}</Card>;
}

/** The message as the server writes it for one person of the audience. */
function Message({ id, email }: Readonly<{ id: string; email: boolean }>) {
  const { org } = usePortal();
  const [contact, setContact] = useState('');
  const preview = useApi<Preview>(previewPath(org.slug, id, contact));
  const people = useApi<Check>(peoplePath(org.slug, id, 'reached', '', 1));
  if (!preview.data) return preview.error ? <Problem error={preview.error} retry={preview.reload} /> : <Loading />;
  const p = preview.data;
  return (
    <Stack spacing={2}>
      <Quiet>{p.contact ? `As ${p.name ?? p.to} gets it.` : 'Nobody is in the audience yet, so personal fields are empty.'}</Quiet>
      {people.data && people.data.items.length > 1 && (
        <TextField select label="Read it as" value={people.data.items.some((x) => x.id === contact) ? contact : ''} onChange={(e) => setContact(e.target.value)} size="small" sx={{ maxWidth: 360 }}>
          {people.data.items.map((x) => <MenuItem key={x.id} value={x.id}>{x.name ?? x.email ?? x.phone}</MenuItem>)}
        </TextField>
      )}
      {email ? (
        <>
          <KeyValues items={[['Subject', p.subject], ['Preview text', p.preheader]]} />
          <HtmlPreview html={p.body} title="The email" />
        </>
      ) : (
        <>
          <KeyValues items={[['Template', p.subject], ['Starts with', p.mediaUrl]]} />
          <Card title="Values for the template"><Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{p.body || 'None'}</Typography></Card>
        </>
      )}
    </Stack>
  );
}
