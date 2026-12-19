/** One contest: how it stands, who takes part, its winners, and the page people open. */
import {
  canManage, Card, DataTable, DetailHero, formatDateTime, FormDialog, FormText, KeyValues, notifySuccess, QrCode, sectionPath, StatTile, StatusChip, UrlTabs, useApi, useConfirm,
  usePortal, useSchemaForm, type DataColumn,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { SubmitDialog } from '../campaigns/dialogs.tsx';
import { Empty, Loading, Problem, Status, useRun } from '../common.tsx';
import {
  act, askContest, contestPath, entriesPath, inputOf, KINDS, publicLink, RESULTS, REVEAL, saveTemplate, shownState, takeOut, TIES, WINS, type Contest, type Detail, type Entry, type Place,
} from './api.ts';
import { ContestDialog } from './ContestDialog.tsx';
import { Counts } from './Counts.tsx';
import { outSchema, templateNameSchema } from './schemas.ts';
import { Winners } from './Winners.tsx';

/** What somebody can do with a contest, in the order of the buttons: [label, what it said, why to ask first]. */
const ACTIONS: Record<string, [string, string, string?]> = {
  start: ['Open', 'It opens on its day.'], resume: ['Go on', 'It goes on.'], pause: ['Pause', 'Paused.'], recall: ['Back to draft', 'It is a draft again.'],
  end: ['End', 'Ended.', 'Nobody can enter or answer any more, and it cannot be opened again.'],
  cancel: ['Cancel contest', 'Cancelled.', 'Its page goes away, and it cannot be opened again.'], archive: ['Archive', 'Archived.'],
};

/** "Opens 1 Dec 2026, closes 5 Jan 2027". */
export const datesText = (c: Pick<Contest, 'startsAt' | 'endsAt'>) =>
  `${c.startsAt ? `Opens ${formatDateTime(c.startsAt)}` : 'Open once it is started'}, ${c.endsAt ? `closes ${formatDateTime(c.endsAt)}` : 'until somebody ends it'}`;

const STANDING: DataColumn<Place>[] = [
  { field: 'rank', header: 'Place', type: 'number', align: 'right', hideable: false },
  { field: 'name', header: 'Name', hideable: false },
  { field: 'email', header: 'Email' },
  { field: 'score', header: 'Points', type: 'number', align: 'right' },
];

export function ContestPage({ id, onOpen, onBack }: Readonly<{ id: string; onOpen: (id: string) => void; onBack: () => void }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const page = useApi<Detail>(contestPath(org.slug, id));
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const [dialog, setDialog] = useState<'edit' | 'ask' | 'template' | null>(null);
  const d = page.data;
  const back = <Box><Button color="inherit" onClick={onBack}>Back to the contests</Button></Box>;
  if (!d) return <Stack spacing={1.5}>{back}{page.error ? <Problem error={page.error} retry={page.reload} /> : <Loading />}</Stack>;
  const c = d.contest;
  const draft = c.state === 'draft';
  const waits = c.state === 'waiting';
  const people = ['score', 'draw'].includes(c.winner);
  const reread = () => {
    setDialog(null);
    page.reload();
  };
  const go = async (action: string) => {
    const [label, done, why] = ACTIONS[action]!;
    if (why && !(await confirm({ title: `${label}: ${c.name}?`, message: why, confirmLabel: label, destructive: true }))) return;
    if (await run(() => act(org.slug, id, action), done)) page.reload();
  };
  const copy = () => run(async () => onOpen((await act(org.slug, id, 'copy')).id), 'Copied as a draft.');
  const remove = async () => {
    if (!(await confirm({ title: `Delete ${c.name}?`, message: 'Its entries and published winners go too. Points people got stay.', confirmLabel: 'Delete', destructive: true }))) return;
    if (await run(() => act(org.slug, id, 'remove'), 'Contest deleted.')) onBack();
  };
  const button = (label: string, work: () => void, color: 'inherit' | 'error' = 'inherit') => (
    <Button key={label} color={color} variant="outlined" disabled={busy} onClick={work}>{label}</Button>
  );
  const closed: Record<string, string | null> = { ended: null, archived: 'It is archived.', cancelled: 'A cancelled contest has no winners.' };
  const wait = c.state in closed ? closed[c.state]! : 'End the contest before its winners are published.';

  return (
    <Stack spacing={1.5}>
      {back}
      <DetailHero
        title={c.name}
        subtitle={datesText(c)}
        chips={<><Status value={shownState(c.state)} /><StatusChip label={KINDS[c.kind]!} /></>}
        actions={(
          <>
            {manager && c.can.includes('start') && <Button variant="contained" disabled={busy} onClick={() => void go('start')}>{waits ? 'Approve and open' : 'Open'}</Button>}
            {draft && button('Ask for approval', () => setDialog('ask'))}
            {manager && Object.keys(ACTIONS).filter((a) => a !== 'start' && c.can.includes(a)).map((a) => button(ACTIONS[a]![0], () => void go(a)))}
            {(draft || (manager && !waits && c.published === null)) && button('Edit', () => setDialog('edit'))}
            {button('Copy', () => void copy())}
            {button('Keep as a template', () => setDialog('template'))}
            {manager && !['live', 'paused', 'waiting'].includes(c.state) && button('Delete', () => void remove(), 'error')}
          </>
        )}
        stats={(
          <>
            <StatTile label="People" value={d.people.in} hint="With a confirmed address" />
            <StatTile label="Done" value={d.people.done} />
            <StatTile label="Not confirmed" value={d.people.unconfirmed} hint="Forgotten after a day" />
            {d.people.inDraw !== null && <StatTile label="In the draw" value={d.people.inDraw} />}
            {d.people.out > 0 && <StatTile label="Taken out" value={d.people.out} />}
          </>
        )}
      />
      {waits && (
        <Alert severity="info" action={<Button color="inherit" size="small" component={Link} to={sectionPath(org.slug, 'approvals')}>Open the approvals</Button>}>
          It waits for an owner or admin and cannot change until then. Whoever asked can take the request back.
        </Alert>
      )}
      <UrlTabs
        label="Contest details"
        items={[
          {
            value: 'results', label: 'Results', content: (
              <Stack spacing={2}>
                {c.winner !== 'none' && <Winners about={`contest:${id}`} versions={d.versions} wait={wait} onDone={page.reload} />}
                {c.winner === 'score' && <DataTable tableId="contest-standing" ariaLabel="The best so far" columns={STANDING} rows={d.standing} getRowId={(p) => p.who} emptyText="Nobody has answered yet." savedViews={false} />}
                {d.figures.map((f) => <Card key={f.question} title={f.text}><Counts figure={f} stars={c.kind === 'rating' ? c.scale : 0} /></Card>)}
              </Stack>
            ),
          },
          { value: 'people', label: 'People', count: d.people.in, content: <People contest={c} manager={manager} onChanged={page.reload} /> },
          { value: 'page', label: 'Page', content: <PublicPage contest={c} people={people} /> },
        ]}
      />
      {dialog === 'edit' && <ContestDialog contest={c} onClose={() => setDialog(null)} onDone={reread} />}
      {dialog === 'ask' && <SubmitDialog what="The contest" approving="Approving it opens it on its day." send={(reviewer, note) => askContest(org.slug, id, reviewer, note)} onClose={() => setDialog(null)} onDone={reread} />}
      {dialog === 'template' && <TemplateDialog contest={c} onClose={() => setDialog(null)} />}
    </Stack>
  );
}

function TemplateDialog({ contest, onClose }: Readonly<{ contest: Contest; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(templateNameSchema, {
    defaultValues: { name: contest.name },
    onSubmit: async ({ name }) => {
      await saveTemplate(org.slug, '', name, inputOf(contest));
      notifySuccess('Kept as a template.');
      onClose();
    },
  });
  return (
    <FormDialog title="Keep as a template" description="Everything but the dates, to start new contests from." submitLabel="Keep" onClose={onClose} form={form}>
      <FormText name="name" label="Name of the template" />
    </FormDialog>
  );
}

const minutes = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
const ENTRIES: DataColumn<Entry>[] = [
  { field: 'name', header: 'Name', hideable: false },
  { field: 'email', header: 'Email' },
  { field: 'shown', header: 'Others see', hidden: true },
  { field: 'score', header: 'Points', type: 'number', align: 'right' },
  { field: 'done', header: 'Done', type: 'boolean' },
  { field: 'seconds', header: 'Time needed', type: 'number', align: 'right', render: (e) => minutes(e.seconds) },
  { field: 'answeredAt', header: 'Last answer', type: 'datetime' },
  { field: 'news', header: 'Wants news', type: 'boolean' },
  { field: 'out', header: 'Taken out', render: (e) => e.out || '—' },
];

function People({ contest, manager, onChanged }: Readonly<{ contest: Contest; manager: boolean; onChanged: () => void }>) {
  const { org } = usePortal();
  const list = useApi<{ items: Entry[]; total: number }>(entriesPath(org.slug, contest.id));
  const [open, setOpen] = useState<Entry | null>(null);
  const [outing, setOuting] = useState<Entry | null>(null);
  const [busy, run] = useRun();
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  const changed = () => {
    setOpen(null);
    setOuting(null);
    list.reload();
    onChanged();
  };
  const back = async (e: Entry) => {
    if (await run(() => takeOut(org.slug, contest.id, e.id, ''), 'Back in.')) changed();
  };
  return (
    <Stack spacing={2}>
      {list.data.total > list.data.items.length && <Alert severity="info">The best {list.data.items.length} of {list.data.total} people are shown.</Alert>}
      <DataTable tableId="contest-entries" ariaLabel="People" columns={ENTRIES} rows={list.data.items} getRowId={(e) => e.id} rowLabel={(e) => e.name} rowTone={(e) => (e.out ? 'bad' : undefined)} onRowClick={setOpen} emptyText="Nobody has entered yet." />
      {open && (
        <Card title={open.name} action={<Button color="inherit" onClick={() => setOpen(null)}>Close</Button>}>
          <Stack spacing={1.5}>
            <KeyValues items={[['Email', open.email], ['Others see', open.shown], ['Agreed to', open.consent], ['Entered', open.startedAt && formatDateTime(open.startedAt)]]} />
            {open.answers.length === 0 && <Empty>No answers yet.</Empty>}
            {open.answers.map((a) => (
              <Typography key={a.question} variant="body2">{a.question} <strong>{a.said}</strong>{contest.kind === 'quiz' && (a.right ? ' (right)' : ' (wrong)')}</Typography>
            ))}
            {manager && (open.out
              ? <div><Button variant="outlined" color="inherit" disabled={busy} onClick={() => void back(open)}>Put back in</Button></div>
              : <div><Button variant="outlined" color="error" onClick={() => setOuting(open)}>Take out</Button></div>)}
          </Stack>
        </Card>
      )}
      {outing && <OutDialog contest={contest.id} entry={outing} onClose={() => setOuting(null)} onDone={changed} />}
    </Stack>
  );
}

function OutDialog({ contest, entry, onClose, onDone }: Readonly<{ contest: string; entry: Entry; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(outSchema, {
    defaultValues: { why: '' },
    onSubmit: async ({ why }) => {
      await takeOut(org.slug, contest, entry.id, why);
      notifySuccess('Taken out.');
      onDone();
    },
  });
  return (
    <FormDialog title={`Take ${entry.name} out?`} description="They are not ranked, counted or drawn any more and cannot answer. What they said stays on file. Published winners change only with a correction." submitLabel="Take out" danger onClose={onClose} form={form}>
      <FormText name="why" label="Why" multiline />
    </FormDialog>
  );
}

function PublicPage({ contest: c, people }: Readonly<{ contest: Contest; people: boolean }>) {
  const { org } = usePortal();
  const link = publicLink(org.slug, c.id);
  const [, run] = useRun();
  const shows = ['scheduled', 'live', 'paused', 'ended'].includes(c.state);
  return (
    <Card title="The page people open">
      <Stack spacing={2}>
        {!shows && <Alert severity="info">Nobody sees the page while the contest is {c.state === 'waiting' ? 'waiting for approval' : c.state}.</Alert>}
        <Stack direction="row" spacing={2} useFlexGap sx={{ flexWrap: 'wrap', alignItems: 'flex-start' }}>
          <QrCode text={link} size={140} label="QR code of the page" />
          <Stack spacing={1} sx={{ minWidth: 0 }}>
            <Typography sx={{ overflowWrap: 'anywhere' }}>{link}</Typography>
            <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
              <Button variant="outlined" color="inherit" onClick={() => void run(() => navigator.clipboard.writeText(link), 'Copied.')}>Copy link</Button>
              <Button href={link} target="_blank" rel="noopener">Open the page</Button>
            </Stack>
          </Stack>
        </Stack>
        <KeyValues
          items={[
            ['Who wins', WINS[c.kind]![c.winner]!], ['Places that win', c.winner === 'none' ? null : c.winners], ['Equal points', c.winner === 'score' ? TIES[c.tie]! : null],
            ['Counts and best places', RESULTS[c.results]!], ['Right answers', c.kind === 'quiz' ? REVEAL[c.reveal]! : null], ['Addresses', c.checkEmail ? 'Confirmed with a code' : 'Not checked'],
            ['Most people', c.maxEntries || 'No limit'], ['Public list', c.listed ? 'Shown' : 'Only with the link'], ['Winners', people && c.tellWinners ? 'Told by email' : 'Not told by email'],
          ]}
        />
      </Stack>
    </Card>
  );
}
