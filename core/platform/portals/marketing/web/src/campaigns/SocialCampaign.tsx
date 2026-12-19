/** One social campaign: its posts and what they still need, asking for approval, launching and steering it, and its results. */
import {
  canManage, Card, DataTable, formatValue, notifySuccess, SectionHeader, Stat, UrlTabs, useApi, useConfirm, usePolling, usePortal,
  type BulkAction, type ConfirmOptions, type DataColumn, type TableSelection,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { str } from '../api.ts';
import { Empty, Loading, networkName, NETWORKS, plural, Problem, Status, useModule, useRun } from '../common.tsx';
import { plannerPath, type Planner } from '../planner/api.ts';
import { Composer, type Start } from '../planner/Composer.tsx';
import { PostDrawer } from '../planner/PostDrawer.tsx';
import { act, duplicate, submit, type Action } from './api.ts';
import { SubmitDialog } from './dialogs.tsx';
import { SocialDialog, TakeDialog, TimesDialog } from './SocialDialogs.tsx';
import { socialPath, takePosts, type CampaignPost, type PostFigures, type SocialDetail } from './social.ts';

type Props = Readonly<{ id: string; onBack: () => void; onOpen: (id: string) => void }>;
type Dialog = { kind: 'write'; start: Start } | { kind: 'take' | 'name' | 'submit' } | { kind: 'times'; ids: string[] };

const ASK: Partial<Record<Action, ConfirmOptions>> = {
  launch: { title: 'Launch these posts?', message: 'Each goes out at its time. One without a time, or whose time passed while it waited for approval, goes out now.', confirmLabel: 'Launch' },
  cancel: { title: 'Cancel this campaign?', message: 'What did not go out yet is a draft again. What is out stays out.', confirmLabel: 'Cancel campaign', cancelLabel: 'Keep it', destructive: true },
  retry: { title: 'Publish the failed posts again?', confirmLabel: 'Publish again' },
};
const DONE: Record<Action, string> = {
  launch: 'The posts are on their way.', pause: 'Campaign paused. What did not go out is a draft.', resume: 'Campaign goes on.', cancel: 'Campaign cancelled.', retry: 'The failed posts go out again.',
  withdraw: 'Taken back. You can change it again.',
};
const COUNTS: ReadonlyArray<[keyof PostFigures, string]> = [['published', 'Published'], ['waiting', 'Still to come'], ['failed', 'Failed'], ['views', 'Views'], ['likes', 'Likes'], ['comments', 'Comments'], ['shares', 'Shares']];
const shown = (n: number | null) => (n === null ? '—' : formatValue(n, 'number'));

/** What a manager does next in each state. */
function movesOf(status: string, drafts: number): Array<[Action, string]> {
  if (status === 'pending-approval') return [['launch', 'Approve and launch']];
  if (status === 'paused') return [['resume', 'Resume'], ['cancel', 'Cancel']];
  const launch: Array<[Action, string]> = drafts > 0 && status !== 'cancelled' ? [['launch', status === 'planned' ? 'Launch' : 'Launch the new posts']] : [];
  return status === 'active' ? [...launch, ['pause', 'Pause'], ['cancel', 'Cancel']] : launch;
}

export function SocialCampaign({ id, onBack, onOpen }: Props) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const manager = canManage(session, org);
  const detail = useApi<SocialDetail>(socialPath(org.slug, id));
  const planner = useApi<Planner>(plannerPath(org.slug));
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [busy, start] = useRun();
  const status = str(detail.data?.campaign.values.status);
  usePolling(detail.reload, { intervalMs: 15_000, enabled: status === 'active' });

  const error = detail.error ?? planner.error;
  const reload = () => { detail.reload(); planner.reload(); };
  if (!detail.data || !planner.data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const { campaign, posts, figures, links, networks } = detail.data;
  const v = campaign.values;
  const drafts = posts.filter((p) => p.values.status === 'draft').length;
  const wrong = posts.filter((p) => p.problems.length > 0).length;
  const { guard } = planner.data;
  const editable = !['pending-approval', 'cancelled'].includes(status);
  const planned = status === 'planned' && !str(v.launchedAt);

  const run = async (work: () => Promise<unknown>, done: string) => {
    await start(work, done);
    detail.reload();
  };
  const steer = async (action: Action) => {
    const ask = ASK[action];
    if (ask && !(await confirm(ask))) return;
    await run(() => act(org.slug, id, action), DONE[action]);
  };
  const close = () => setDialog(null);
  const done = () => {
    close();
    detail.reload();
  };

  return (
    <Stack spacing={2}>
      <div><Button size="small" color="inherit" onClick={onBack}>Back to campaigns</Button></div>
      <SectionHeader
        title={str(v.name)}
        description={str(v.goal)}
        actions={(
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
            <Status value={status} />
            {editable && <Button onClick={() => setDialog({ kind: 'name' })}>Edit</Button>}
            <Button disabled={busy} onClick={() => void run(async () => onOpen((await duplicate(org.slug, id)).campaign.id), 'Copied. This is the new campaign.')}>Duplicate</Button>
            {planned && drafts > 0 && <Button disabled={wrong > 0} onClick={() => setDialog({ kind: 'submit' })}>Ask for approval</Button>}
            {status === 'pending-approval' && <Button disabled={busy} onClick={() => void steer('withdraw')}>Take back</Button>}
            {manager && figures.failed > 0 && ['active', 'completed', 'failed'].includes(status) && <Button disabled={busy} onClick={() => void steer('retry')}>Publish {figures.failed} failed again</Button>}
            {manager && movesOf(status, drafts).map(([action, label]) => (
              <Button
                key={action}
                variant={action === 'launch' || action === 'resume' ? 'contained' : 'text'}
                color={action === 'cancel' ? 'error' : 'primary'}
                disabled={busy || (action === 'launch' && wrong > 0 && status !== 'pending-approval')}
                onClick={() => void steer(action)}
              >
                {label}
              </Button>
            ))}
          </Stack>
        )}
      />
      {str(v.error) && <Alert severity="error">{str(v.error)}</Alert>}
      {guard.paused && <Alert severity="warning">Publishing is stopped: {guard.reason}</Alert>}
      {status === 'pending-approval' && <Alert severity="info">It waits for approval, so its posts cannot change.</Alert>}
      {wrong > 0 && <Alert severity="warning">{plural(wrong, 'post is', 'posts are')} not ready. See what each still needs below.</Alert>}
      <UrlTabs
        param="view"
        label="Campaign sections"
        items={[
          {
            value: 'posts', label: 'Posts', count: posts.length,
            content: (
              <Posts
                posts={posts}
                editable={editable}
                drafts={drafts}
                onOpen={setOpen}
                onDialog={setDialog}
                onOut={(ids) => run(() => takePosts(org.slug, id, ids, true), `${plural(ids.length, 'post', 'posts')} taken out and kept in the planner.`)}
                write={{ campaign: id }}
              />
            ),
          },
          { value: 'results', label: 'Results', content: <Results figures={figures} networks={networks} links={links} /> },
        ]}
      />
      {open && <PostDrawer key={open} id={open} planner={planner.data} onClose={() => setOpen(null)} onEdit={(post, text) => setDialog({ kind: 'write', start: { post, text } })} onChanged={detail.reload} />}
      {dialog?.kind === 'write' && <Composer planner={planner.data} start={dialog.start} onClose={close} onDone={() => { setOpen(null); notifySuccess('Saved.'); done(); }} />}
      {dialog?.kind === 'take' && <TakeDialog id={id} onClose={close} onDone={done} />}
      {dialog?.kind === 'times' && <TimesDialog id={id} ids={dialog.ids} onClose={close} onDone={done} />}
      {dialog?.kind === 'name' && <SocialDialog campaign={campaign} onClose={close} onDone={done} />}
      {dialog?.kind === 'submit' && (
        <SubmitDialog what="The campaign with its posts" approving="Approving it launches it." send={(reviewer, note) => submit(org.slug, id, reviewer, note)} onClose={close} onDone={done} />
      )}
    </Stack>
  );
}

const COLUMNS: DataColumn<CampaignPost>[] = [
  { field: 'title', header: 'Post', hideable: false, value: (r) => str(r.values.title) },
  { field: 'network', header: 'Network', type: 'enum', options: Object.entries(NETWORKS).map(([value, label]) => ({ value, label })), value: (r) => r.values.network },
  { field: 'status', header: 'Status', type: 'enum', value: (r) => r.values.status, render: (r) => <Status value={r.values.status} /> },
  { field: 'scheduledAt', header: 'Planned for', type: 'datetime', value: (r) => r.values.scheduledAt },
  { field: 'problems', header: 'Still needs', value: (r) => [...r.problems, str(r.values.error)].filter(Boolean).join('. ') },
];

function Posts({ posts, editable, drafts, write, onOpen, onDialog, onOut }: Readonly<{
  posts: CampaignPost[]; editable: boolean; drafts: number; write: Start; onOpen: (id: string) => void; onDialog: (d: Dialog) => void; onOut: (ids: string[]) => Promise<void>;
}>) {
  const options = useModule('posts').fields.find((f) => f.key === 'status')!.options!;
  const idsOf = (s: TableSelection<CampaignPost>) => (s as Extract<TableSelection<CampaignPost>, { kind: 'rows' }>).ids;
  const actions: BulkAction<CampaignPost>[] = [
    { id: 'times', label: 'Set times', scopes: ['rows'], run: (s) => onDialog({ kind: 'times', ids: idsOf(s) }) },
    { id: 'out', label: 'Take out of the campaign', scopes: ['rows'], run: (s) => onOut(idsOf(s)) },
  ];
  return (
    <Stack spacing={2}>
      {editable && (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <Button variant="outlined" onClick={() => onDialog({ kind: 'write', start: write })}>Write a post</Button>
          <Button onClick={() => onDialog({ kind: 'take' })}>Take posts from the planner</Button>
          {drafts > 0 && <Button onClick={() => onDialog({ kind: 'times', ids: [] })}>Set the times</Button>}
        </Stack>
      )}
      <DataTable<CampaignPost>
        tableId="marketing-social-campaign"
        ariaLabel="Posts of the campaign"
        columns={COLUMNS.map((c) => (c.field === 'status' ? { ...c, options } : c))}
        rows={posts}
        getRowId={(r) => r.id}
        rowLabel={(r) => str(r.values.title)}
        onRowClick={(r) => onOpen(r.id)}
        rowTone={(r) => (r.values.status === 'failed' ? 'bad' : r.problems.length > 0 ? 'warn' : undefined)}
        bulkActions={editable ? actions : []}
        emptyText="No posts yet. Write the first one."
      />
    </Stack>
  );
}

function Results({ figures, networks, links }: Readonly<Pick<SocialDetail, 'figures' | 'networks' | 'links'>>) {
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
        {COUNTS.map(([key, label]) => <Stat key={key} label={label} value={shown(figures[key])} />)}
      </Box>
      <Card title="By network">
        {networks.length === 0 ? <Empty>There are no posts yet.</Empty> : (
          <Box sx={{ overflowX: 'auto' }} role="region" aria-label="Results by network" tabIndex={0}>
            <Table>
              <TableHead><TableRow><TableCell>Network</TableCell>{COUNTS.map(([key, label]) => <TableCell key={key} align="right">{label}</TableCell>)}</TableRow></TableHead>
              <TableBody>
                {networks.map((n) => <TableRow key={n.network}><TableCell>{networkName(n.network)}</TableCell>{COUNTS.map(([key]) => <TableCell key={key} align="right">{shown(n[key])}</TableCell>)}</TableRow>)}
              </TableBody>
            </Table>
          </Box>
        )}
      </Card>
      <Card title="Short links of this campaign">
        {links.length === 0 && <Empty>Pick this campaign when you make a short link, and its clicks show here.</Empty>}
        {links.map((l) => <Typography key={l.id} variant="body2" sx={{ overflowWrap: 'anywhere' }}>{l.label} (/{l.code}): {plural(l.clicks, 'click', 'clicks')}</Typography>)}
      </Card>
    </Stack>
  );
}
