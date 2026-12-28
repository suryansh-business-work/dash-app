/** One post in full: what it still needs, its figures next to the average, the AI's opinion, approvals and tasks. */
import { Card, DetailDrawer, formatDateTime, FormDate, FormDialog, FormStaff, FormText, KeyValues, PanelSection, ScoreRing, useApi, useConfirm, usePortal, useSchemaForm, type ConfirmOptions, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { list, num, str } from '../api.ts';
import { Loading, networkName, Problem, Status, useRun } from '../common.tsx';
import { handSchema, postedSchema } from '../schemas.ts';
import { actOn, analysePost, byHand, checkPosts, markPosted, postPath, type Analysis, type Check, type Kept, type Planner, type PostAction, type PostDetail } from './api.ts';
import { Shown } from './Composer.tsx';
import { Insights } from './Insights.tsx';
import { Labels } from './Labels.tsx';
import { FORMATS, mediaOf, WEEKDAYS } from './rules.ts';

const FIGURES: Record<string, string> = { views: 'Views', likes: 'Likes', comments: 'Comments', shares: 'Shares', engagement: 'Likes, comments and shares' };
const DONE: Record<PostAction, string> = {
  publish: 'The post is on its way.', draft: 'The post is a draft again.', approval: 'Sent for approval.', 'take-down': 'The network was asked to delete the post.', copy: 'Copied as a new draft.', delete: 'Post deleted.',
};

/** What is asked before something that cannot be taken back. */
function questionFor(action: PostAction, status: string, network: string): ConfirmOptions | null {
  if (action === 'publish') return { title: 'Publish this post now?', message: 'Not every network lets you take it back from here.', confirmLabel: 'Publish now' };
  if (action === 'take-down') return { title: `Delete this post on ${network}?`, message: 'Nobody sees it there any more, with its likes and comments. This cannot be undone.', confirmLabel: 'Delete at the network', destructive: true };
  if (action === 'delete') return { title: 'Delete this post?', message: status === 'published' ? 'It stays on the network; only this entry goes away.' : undefined, confirmLabel: 'Delete', destructive: true };
  return null;
}

type Props = Readonly<{
  id: string;
  planner: Planner;
  onClose: () => void;
  /** Opens the composer with this post, or with a better text for it. */
  onEdit: (post: PortalRecord, text?: string) => void;
  /** Something changed: the list has to load again. */
  onChanged: () => void;
}>;

export function PostDrawer({ id, planner, onClose, onEdit, onChanged }: Props) {
  const { org } = usePortal();
  const detail = useApi<PostDetail>(postPath(org.slug, id));
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const [dialog, setDialog] = useState<'hand' | 'posted' | null>(null);
  const d = detail.data;
  const v = d?.post.values ?? {};
  const status = str(v.status);

  const changed = () => {
    detail.reload();
    onChanged();
  };
  const work = async (what: () => Promise<unknown>, done: string) => {
    await run(what, done);
    changed();
  };
  const act = async (action: PostAction) => {
    const question = questionFor(action, status, networkName(v.network));
    if (question && !(await confirm(question))) return;
    if (!(await run(() => actOn(org.slug, id, action), DONE[action]))) return;
    if (action === 'delete') onClose();
    else detail.reload();
    onChanged();
  };
  const direct = planner.manager || !planner.settings.approvalRequired;
  const open = ['draft', 'scheduled', 'failed'].includes(status);
  const before = open || ['pending-approval', 'queued'].includes(status);
  const removable = planner.rules.some((r) => r.id === v.network && r.removable);
  const button = (action: PostAction, label: string, color: 'primary' | 'error' = 'primary') => <Button key={action} color={color} disabled={busy} onClick={() => void act(action)}>{label}</Button>;

  return (
    <>
      <DetailDrawer
        open
        onClose={onClose}
        width="md"
        title={str(v.title) || 'Post'}
        subtitle={d && networkName(v.network)}
        footer={d && (
          <>
            {(open || status === 'pending-approval') && <Button variant="contained" onClick={() => onEdit(d.post)}>Change</Button>}
            {open && direct && button('publish', status === 'failed' ? 'Try again' : 'Publish now')}
            {['draft', 'failed'].includes(status) && button('approval', 'Send for approval')}
            {['scheduled', 'queued', 'pending-approval'].includes(status) && button('draft', 'Back to draft')}
            {before && <Button onClick={() => setDialog('hand')}>Publish by hand</Button>}
            {open && <Button onClick={() => setDialog('posted')}>It is out already</Button>}
            {removable && direct && ['published', 'removing'].includes(status) && button('take-down', status === 'removing' ? 'Ask again to delete it' : 'Delete at the network', 'error')}
            {button('copy', 'Copy')}
            {!['queued', 'removing'].includes(status) && button('delete', 'Delete', 'error')}
          </>
        )}
      >
        {!d && (detail.error ? <Problem error={detail.error} retry={detail.reload} /> : <Loading />)}
        {d && (
          <Stack spacing={2}>
            <Notes detail={d} before={before} />
            <Written values={v} colors={planner.settings.labelColors} />
            <Figures detail={d} />
            {status === 'published' && <Insights path={`${postPath(org.slug, id)}/insights`} />}
            <Quality
              kept={d.check}
              busy={busy}
              onCheck={() => void work(async () => {
                const [r] = (await checkPosts(org.slug, [id])).results;
                if (!r?.ok) throw new Error(r?.message ?? 'The post could not be checked.');
              }, 'The post was checked.')}
              onUse={open ? (text) => onEdit(d.post, text) : undefined}
            />
            {status === 'published' && <Explained kept={d.analysis} busy={busy} onAnalyse={() => void work(() => analysePost(org.slug, id), 'The results are explained.')} />}
            <People title="Approvals" items={d.approvals} line={(a) => `${str(a.values.reviewer) || 'Anyone who may approve'}${str(a.values.note) ? `: ${str(a.values.note)}` : ''}`} />
            <People title="Tasks" items={d.tasks} line={(t) => `${str(t.values.assignee)}${str(t.values.dueDate) ? `, due ${str(t.values.dueDate)}` : ''}${str(t.values.note) ? `: ${str(t.values.note)}` : ''}`} />
          </Stack>
        )}
      </DetailDrawer>
      {dialog === 'hand' && <HandDialog id={id} onClose={() => setDialog(null)} onDone={() => { setDialog(null); changed(); }} />}
      {dialog === 'posted' && <PostedDialog id={id} onClose={() => setDialog(null)} onDone={() => { setDialog(null); changed(); }} />}
    </>
  );
}

/** What somebody has to know first: what went wrong, what is missing and what the network leaves out. */
function Notes({ detail: { post: { values: v }, problems, note }, before }: Readonly<{ detail: PostDetail; before: boolean }>) {
  const missing = Object.values(problems);
  return (
    <>
      {str(v.error) && <Alert severity={v.status === 'published' ? 'warning' : 'error'}>{str(v.error)}</Alert>}
      {before && missing.length > 0 && <Alert severity="warning">Before it can go out: {missing.join('. ')}.</Alert>}
      {before && note && <Alert severity="info">{note}.</Alert>}
      {v.status === 'removing' && <Alert severity="info">The network is asked to delete it. Open the post again in a moment to see the answer.</Alert>}
    </>
  );
}

function Written({ values: v, colors }: Readonly<{ values: PortalRecord['values']; colors: Record<string, string> }>) {
  const at = (k: string) => (str(v[k]) ? formatDateTime(str(v[k])) : null);
  const labels = list(v.labels);
  const media = mediaOf(str(v.mediaUrl), str(v.mediaUrls));
  return (
    <Stack spacing={1.5}>
      <div><Status value={v.status} /></div>
      {media.map((m, n) => <Shown key={m} address={m} name={media.length > 1 ? `Picture or video ${n + 1}` : undefined} />)}
      <Typography variant="body1" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(v.text) || 'No text.'}</Typography>
      {labels.length > 0 && <Labels names={labels} colors={colors} />}
      <KeyValues items={[['Format', FORMATS[str(v.format)] ?? null], ['First comment', str(v.firstComment) || null], ['What the picture shows', str(v.altText) || null], ['Made together with', list(v.collaborators).map((c) => `@${c}`).join(', ') || null], ['Planned for', at('scheduledAt')], ['Published', at('publishedAt')], ['Link in the post', str(v.link) || null]]} />
      {str(v.postUrl) && <div><Button href={str(v.postUrl)} target="_blank" rel="noreferrer">Open it on the network</Button></div>}
    </Stack>
  );
}

/** A figure next to the average of the network's other posts. */
function Figures({ detail: { facts } }: Readonly<{ detail: PostDetail }>) {
  const known = facts.figures.filter((f) => num(f.value) !== null);
  const when = facts.weekday === null ? '' : ` Out on a ${WEEKDAYS[facts.weekday - 1]} around ${facts.hour}:00.`;
  return (
    <PanelSection title="Figures">
      <Typography variant="body2" color="text.secondary">{facts.characters} characters, {facts.hashtags} hashtags.{when}</Typography>
      {known.length > 0 && (
        <Table aria-label="Figures">
          <TableHead><TableRow><TableCell>Figure</TableCell><TableCell align="right">This post</TableCell><TableCell align="right">Average of {facts.comparedWith} others</TableCell></TableRow></TableHead>
          <TableBody>
            {known.map((f) => (
              <TableRow key={f.key}><TableCell>{FIGURES[f.key]}</TableCell><TableCell align="right">{f.value}</TableCell><TableCell align="right">{f.average ?? '—'}</TableCell></TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </PanelSection>
  );
}

const Old = ({ kept }: Readonly<{ kept: Kept<unknown> }>) => (
  <Typography variant="body2" color="text.secondary">{formatDateTime(kept.at)}, asked by {kept.by}.{kept.stale ? ' The post changed since.' : ''}</Typography>
);

function Quality({ kept, busy, onCheck, onUse }: Readonly<{ kept: Kept<Check> | null; busy: boolean; onCheck: () => void; onUse?: (text: string) => void }>) {
  const r = kept?.report;
  return (
    <Card title="Quality check" action={<Button onClick={onCheck} disabled={busy}>{r ? 'Check again' : 'Check with AI'}</Button>}>
      {!r && <Typography variant="body2" color="text.secondary">The AI reads the post against your own list and gives it a score.</Typography>}
      {r && (
        <Stack spacing={1.5}>
          <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
            <ScoreRing score={r.score} size={56} label="Quality" />
            <Typography variant="body2">{r.summary}{r.low ? ' This is below the score you ask for.' : ''}</Typography>
          </Stack>
          <Stack component="ul" spacing={0.5} sx={{ m: 0, pl: 2.5 }}>
            {r.points.map((p) => <Typography key={p.parameter} component="li" variant="body2">{p.parameter}: {p.score} of 10. {p.reason}</Typography>)}
          </Stack>
          {r.betterText && (
            <>
              <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}><strong>A better text:</strong> {r.betterText}</Typography>
              {onUse && <div><Button variant="outlined" onClick={() => onUse(r.betterText)}>Use this text</Button></div>}
            </>
          )}
          <Old kept={kept} />
        </Stack>
      )}
    </Card>
  );
}

function Explained({ kept, busy, onAnalyse }: Readonly<{ kept: Kept<Analysis> | null; busy: boolean; onAnalyse: () => void }>) {
  const r = kept?.report;
  const part = (title: string, items: string[]): ReactNode => items.length > 0 && (
    <div>
      <Typography variant="subtitle2" component="h3">{title}</Typography>
      <Stack component="ul" spacing={0.5} sx={{ m: 0, pl: 2.5 }}>{items.map((x) => <Typography key={x} component="li" variant="body2">{x}</Typography>)}</Stack>
    </div>
  );
  return (
    <Card title="Why it did well or not" action={<Button onClick={onAnalyse} disabled={busy}>{r ? 'Explain again' : 'Explain with AI'}</Button>}>
      {r ? (
        <Stack spacing={1.5}>
          <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}><ScoreRing score={r.score} size={56} label="Result" /><Typography variant="body2">{r.summary}</Typography></Stack>
          {part('What worked', r.worked)}
          {part('What to change', r.improve)}
          {part('Try next', r.tryNext)}
          <Old kept={kept} />
        </Stack>
      ) : <Typography variant="body2" color="text.secondary">The AI compares this post with your others and says what to try next.</Typography>}
    </Card>
  );
}

function People({ title, items, line }: Readonly<{ title: string; items: PortalRecord[]; line: (r: PortalRecord) => string }>) {
  if (items.length === 0) return null;
  return (
    <PanelSection title={title}>
      <Stack spacing={1}>
        {items.map((r) => <Stack key={r.id} direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}><Status value={r.values.status} /><Typography variant="body2">{line(r)}</Typography></Stack>)}
      </Stack>
    </PanelSection>
  );
}

type DialogProps = Readonly<{ id: string; onClose: () => void; onDone: () => void }>;

function HandDialog({ id, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const form = useSchemaForm(handSchema, {
    defaultValues: { assignee: '', due: '', note: '' },
    onSubmit: async (values) => {
      await byHand(org.slug, id, values);
      onDone();
    },
  });
  return (
    <FormDialog
      title="Publish by hand"
      description="Somebody of the team posts it on the network. The post goes back to draft, so it does not go out twice."
      submitLabel="Give the task"
      onClose={onClose}
      form={form}
    >
      <FormStaff name="assignee" label="Who publishes it" />
      <FormDate name="due" label="Due day (optional)" />
      <FormText name="note" label="Note (optional)" multiline />
    </FormDialog>
  );
}

function PostedDialog({ id, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const form = useSchemaForm(postedSchema, {
    defaultValues: { url: '' },
    onSubmit: async ({ url }) => {
      await markPosted(org.slug, id, url);
      onDone();
    },
  });
  return (
    <FormDialog title="It is out already" description="Paste the post's link as proof. Its tasks are done with it." submitLabel="Mark as published" onClose={onClose} form={form}>
      <FormText name="url" label="Link of the post" placeholder="https://" />
    </FormDialog>
  );
}
