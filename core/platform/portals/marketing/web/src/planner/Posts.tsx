/** Social posts: the week's goals, every post with its queue, changing many at once, and the switch that stops publishing. */
import { DataTable, formatDateTime, notifySuccess, notifyWarning, ScoreRing, SectionHeader, Stat, UrlTabs, useApi, useConfirm, usePortal, type BulkAction, type DataColumn, type TableSelection } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { list, num, str } from '../api.ts';
import { Loading, NETWORKS, networkName, Problem, Status, useModule, useRun } from '../common.tsx';
import { bulkPosts, checkPosts, plannerPath, postsPath, setGuard, type BulkAnswer, type Planner, type PostRow } from './api.ts';
import { Composer, type Start } from './Composer.tsx';
import { BulkDialog, IdeasDialog, SettingsDialog, StopDialog } from './dialogs.tsx';
import { Labels } from './Labels.tsx';
import { PostDrawer } from './PostDrawer.tsx';
import { QualityReport } from './QualityReport.tsx';
import { bulkText } from './rules.ts';

/** The tabs: which statuses each shows. */
const SHOWS: Array<[string, string, string[]]> = [
  ['all', 'All', []],
  ['drafts', 'Drafts', ['draft']],
  ['approval', 'Waiting for approval', ['pending-approval']],
  ['queue', 'Queue', ['scheduled', 'queued']],
  ['published', 'Published', ['published']],
  ['failed', 'Failed', ['failed']],
  ['removed', 'Deleted at the network', ['removing', 'removed']],
];
const engagement = (r: PostRow) => ['likes', 'comments', 'shares'].reduce<number | null>((sum, k) => {
  const n = num(r.values[k]);
  return n === null ? sum : (sum ?? 0) + n;
}, null);

type Dialog = { kind: 'write'; start: Start } | { kind: 'ideas' } | { kind: 'quality' } | { kind: 'settings' } | { kind: 'stop' } | { kind: 'schedule' | 'shift' | 'labels'; ids: string[] };

export function Posts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const planner = useApi<Planner>(plannerPath(org.slug));
  const posts = useApi<{ items: PostRow[] }>(postsPath(org.slug));
  const [params, setParams] = useSearchParams();
  const [dialog, setDialog] = useState<Dialog | null>(params.has('write') ? { kind: 'write', start: { at: params.get('write')! } } : null);
  const [busy, run] = useRun();
  const reload = () => {
    planner.reload();
    posts.reload();
  };
  const close = () => setDialog(null);
  const done = (text?: string) => () => {
    if (text) notifySuccess(text);
    close();
    reload();
  };
  const show = (id: string | null) => setParams((p) => {
    p.delete('write');
    if (id) p.set('post', id);
    else p.delete('post');
    return p;
  });

  const failed = planner.error ?? posts.error;
  if (!planner.data || !posts.data) return failed ? <Problem error={failed} retry={reload} /> : <Loading />;
  const p = planner.data;
  const items = posts.data.items;
  const open = params.get('post');

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Write once for every network, plan it, get it approved and see how it did."
        actions={(
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button onClick={() => setDialog({ kind: 'ideas' })}>Find ideas</Button>
            <Button onClick={() => setDialog({ kind: 'quality' })}>Quality report</Button>
            {p.manager && <Button onClick={() => setDialog({ kind: 'settings' })}>Settings</Button>}
            {p.manager && !p.guard.paused && <Button color="error" onClick={() => setDialog({ kind: 'stop' })}>Stop publishing</Button>}
            <Button variant="contained" onClick={() => setDialog({ kind: 'write', start: {} })}>New post</Button>
          </Stack>
        )}
      />
      {p.guard.paused && (
        <Alert
          severity="warning"
          action={p.manager && <Button color="inherit" disabled={busy} onClick={() => void run(() => setGuard(org.slug, false, ''), 'Publishing goes on.').then(reload)}>Start again</Button>}
        >
          Publishing is stopped since {formatDateTime(p.guard.at)} by {p.guard.by}: {p.guard.reason}
        </Alert>
      )}
      {p.accounts.length === 0 && <Alert severity="info">No social account is added yet. Add one under Social accounts, or give a post to somebody to publish by hand.</Alert>}
      {p.goals.length > 0 && (
        <Box component="section" aria-label="This week's goals" sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
          {p.goals.map((g) => <Stat key={g.network} label={`${networkName(g.network)} this week`} value={`${g.published} of ${g.goal}`} hint={`${g.planned} more planned`} />)}
        </Box>
      )}
      <UrlTabs
        param="show"
        label="Posts by status"
        items={SHOWS.map(([value, label, statuses]) => {
          const rows = statuses.length === 0 ? items : items.filter((r) => statuses.includes(str(r.values.status)));
          return {
            value, label, count: rows.length,
            content: <PostTable key={value} queue={value === 'queue'} rows={rows} planner={p} onOpen={show} onDialog={(kind, ids) => setDialog({ kind, ids })} onChanged={reload} />,
          };
        })}
      />
      {open && <PostDrawer key={open} id={open} planner={p} onClose={() => show(null)} onEdit={(post, text) => setDialog({ kind: 'write', start: { post, text } })} onChanged={reload} />}
      {dialog?.kind === 'write' && (
        <Composer
          planner={p}
          start={dialog.start}
          onClose={close}
          onChecked={posts.reload}
          onDone={() => {
            show(null);
            done('Saved.')();
          }}
        />
      )}
      {dialog?.kind === 'quality' && (
        <QualityReport
          onClose={close}
          onChanged={reload}
          onOpen={(id) => {
            close();
            show(id);
          }}
        />
      )}
      {dialog?.kind === 'ideas' && <IdeasDialog onClose={close} onWrite={(idea) => setDialog({ kind: 'write', start: { title: idea.title, brief: idea.brief } })} />}
      {dialog?.kind === 'settings' && <SettingsDialog planner={p} onClose={close} onDone={done('Settings saved.')} />}
      {dialog?.kind === 'stop' && <StopDialog onClose={close} onDone={done('Publishing is stopped.')} />}
      {(dialog?.kind === 'schedule' || dialog?.kind === 'shift' || dialog?.kind === 'labels') && <BulkDialog action={dialog.kind} ids={dialog.ids} labels={p.settings.labels} onClose={close} onDone={done()} />}
    </Stack>
  );
}

const columnsOf = (colors: Record<string, string>): DataColumn<PostRow>[] => [
  { field: 'title', header: 'Post', hideable: false, value: (r) => str(r.values.title) },
  { field: 'network', header: 'Network', type: 'enum', options: Object.entries(NETWORKS).map(([value, label]) => ({ value, label })), value: (r) => r.values.network },
  { field: 'status', header: 'Status', type: 'enum', value: (r) => r.values.status, render: (r) => <Status value={r.values.status} /> },
  { field: 'scheduledAt', header: 'Planned for', type: 'datetime', value: (r) => r.values.scheduledAt },
  { field: 'labels', header: 'Labels', value: (r) => list(r.values.labels).join(', '), render: (r) => <Labels names={list(r.values.labels)} colors={colors} /> },
  { field: 'score', header: 'Quality', type: 'number', value: (r) => r.score ?? null, render: (r) => (r.score === undefined ? '—' : <ScoreRing score={r.score} label={r.stale ? 'Quality before the last change' : 'Quality'} />) },
  { field: 'engagement', header: 'Likes, comments and shares', type: 'number', value: engagement },
  { field: 'views', header: 'Views', type: 'number', value: (r) => num(r.values.views), hidden: true },
  { field: 'publishedAt', header: 'Published', type: 'datetime', value: (r) => r.values.publishedAt },
  { field: 'text', header: 'Text', hidden: true, value: (r) => str(r.values.text) },
  { field: 'error', header: 'Problem', value: (r) => str(r.values.error), hidden: true },
];

function PostTable({ rows, queue, planner, onOpen, onDialog, onChanged }: Readonly<{
  rows: PostRow[];
  queue: boolean;
  planner: Planner;
  onOpen: (id: string) => void;
  onDialog: (kind: 'schedule' | 'shift' | 'labels', ids: string[]) => void;
  onChanged: () => void;
}>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const status = useModule('posts').fields.find((f) => f.key === 'status')!.options!;
  const columns = useMemo(() => columnsOf(planner.settings.labelColors).map((c) => (c.field === 'status' ? { ...c, options: status } : c)), [status, planner.settings.labelColors]);
  const direct = planner.manager || !planner.settings.approvalRequired;
  const idsOf = (s: TableSelection<PostRow>) => (s as Extract<TableSelection<PostRow>, { kind: 'rows' }>).ids;
  const report = (r: BulkAnswer, what: string) => {
    (r.failed > 0 ? notifyWarning : notifySuccess)(bulkText(r, what));
    onChanged();
  };
  const now = (id: string, label: string, what: string, extra: Partial<BulkAction<PostRow>> = {}): BulkAction<PostRow> => ({
    id, label, scopes: ['rows'], ...extra, run: async (s) => report(await bulkPosts(org.slug, { ids: idsOf(s), action: id }), what),
  });
  const ask = (id: 'schedule' | 'shift' | 'labels', label: string): BulkAction<PostRow> => ({ id, label, scopes: ['rows'], run: (s) => onDialog(id, idsOf(s)) });
  const actions: BulkAction<PostRow>[] = [
    ...(direct ? [ask('schedule', 'Plan')] : []),
    ask('shift', 'Move'),
    ask('labels', 'Label'),
    { id: 'check', label: 'Check with AI', scopes: ['rows'], run: async (s) => report(await checkPosts(org.slug, idsOf(s)), 'checked') },
    now('approval', 'Send for approval', 'sent for approval'),
    ...(direct ? [{
      ...now('publish', 'Publish now', 'on the way'),
      run: async (s: TableSelection<PostRow>) => {
        if (!(await confirm({ title: `Publish ${s.count} now?`, message: 'Not every network lets you take it back from here.', confirmLabel: 'Publish' }))) return;
        report(await bulkPosts(org.slug, { ids: idsOf(s), action: 'publish' }), 'on the way');
      },
    }] : []),
    now('draft', 'Back to draft', 'back to draft'),
    now('copy', 'Copy', 'copied'),
    now('delete', 'Delete', 'deleted', { destructive: true, confirm: (n) => `Delete ${n} ${n === 1 ? 'post' : 'posts'}? What is out stays on its network.` }),
  ];
  return (
    <DataTable<PostRow>
      tableId="marketing-posts"
      ariaLabel="Social posts"
      columns={columns}
      rows={rows}
      getRowId={(r) => r.id}
      rowLabel={(r) => str(r.values.title)}
      onRowClick={(r) => onOpen(r.id)}
      rowTone={(r) => (r.values.status === 'failed' ? 'bad' : r.score !== undefined && r.score < planner.settings.minScore ? 'warn' : undefined)}
      defaultSort={queue ? { field: 'scheduledAt', dir: 'asc' } : undefined}
      bulkActions={actions}
      emptyText="No posts here."
    />
  );
}
