/** Points and leaderboards: who is where in a month or year, every line of the history, and what counts how much. */
import {
  canManage, Card, DataTable, formatDateTime, FormDialog, FormNumber, FormSelect, FormText, formatValue, notifySuccess, SectionHeader, UrlTabs, useApi, useParam, usePortal, useSchemaForm,
  type DataColumn, type TableQuery,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useCallback, useRef, useState } from 'react';
import { choices, Empty, Loading, plural, Problem, today } from '../common.tsx';
import { publicLink, type Place } from '../contests/api.ts';
import { giveSchema } from '../contests/schemas.ts';
import { Winners } from '../contests/Winners.tsx';
import { boardPath, givePoints, personPath, planPath, readHistory, SOURCES, type Board, type Line, type Person, type Plan, type Standing } from './api.ts';
import { PlanForm } from './PlanForm.tsx';

/** The month before a month, as YYYY-MM. */
export const monthBefore = (month: string): string => {
  const [year, m] = month.split('-').map(Number) as [number, number];
  return m === 1 ? `${year - 1}-12` : `${year}-${String(m - 1).padStart(2, '0')}`;
};
const PLACES: DataColumn<Place>[] = [
  { field: 'rank', header: 'Place', type: 'number', align: 'right', hideable: false },
  { field: 'name', header: 'Name', hideable: false, render: (p) => p.name || '—' },
  { field: 'who', header: 'Person' },
  { field: 'score', header: 'Points', type: 'number', align: 'right' },
  { field: 'reward', header: 'Reward', render: (p) => p.reward || '—' },
];

export function Points({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const plan = useApi<Plan>(planPath(org.slug));
  const [person, setPerson] = useState<string | null>(null);
  const p = plan.data;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Points for what people do, by the rules your organization sets, and who has the most of them." />
      {!p && (plan.error ? <Problem error={plan.error} retry={plan.reload} /> : <Loading />)}
      {p && (
        <UrlTabs
          label="Points pages"
          items={[
            { value: 'boards', label: 'Leaderboards', content: <Boards plan={p} onPerson={setPerson} /> },
            { value: 'history', label: 'History', content: <History boards={p.boards} manager={manager} onPerson={setPerson} /> },
            { value: 'rules', label: 'What counts', content: <PlanForm key={JSON.stringify(p)} plan={p} manager={manager} onSaved={plan.reload} /> },
          ]}
        />
      )}
      {person && <PersonDialog email={person} boards={p!.boards} onClose={() => setPerson(null)} />}
    </Stack>
  );
}

function Boards({ plan, onPerson }: Readonly<{ plan: Plan; onPerson: (who: string) => void }>) {
  const { org } = usePortal();
  const [picked, setPicked] = useParam('board');
  const [asked, setAsked] = useParam('period');
  const now = today();
  const board = plan.boards.find((b) => b.id === picked) ?? plan.boards[0]!;
  const period = asked ?? 'month';
  const page = useApi<Standing>(boardPath(org.slug, board.id, period));
  const last = monthBefore(now.slice(0, 7));
  const periods = [['month', 'This month'], [last, 'Last month'], ['year', 'This year'], [String(Number(now.slice(0, 4)) - 1), 'Last year'], ['all', 'All time']] as const;
  const other = !periods.some(([v]) => v === period);
  const d = page.data;
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={2} useFlexGap sx={{ flexWrap: 'wrap' }}>
        <TextField select label="Leaderboard" value={board.id} onChange={(e) => setPicked(e.target.value)} sx={{ minWidth: 200 }}>
          {plan.boards.map((b) => <MenuItem key={b.id} value={b.id}>{b.name}</MenuItem>)}
        </TextField>
        <TextField select label="Period" value={period} onChange={(e) => setAsked(e.target.value)} sx={{ minWidth: 200 }}>
          {periods.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
          {other && <MenuItem value={period}>{period}</MenuItem>}
        </TextField>
        <TextField type="month" label="Another month" value={/^\d{4}-\d{2}$/.test(period) ? period : ''} onChange={(e) => setAsked(e.target.value || null)} slotProps={{ inputLabel: { shrink: true }, htmlInput: { max: now.slice(0, 7) } }} sx={{ minWidth: 200 }} />
      </Stack>
      {board.public && <Typography variant="body2">Everybody sees it at <Link href={publicLink(org.slug, `board/${board.id}`)} target="_blank" rel="noopener">{publicLink(org.slug, `board/${board.id}`)}</Link></Typography>}
      {!d && (page.error ? <Problem error={page.error} retry={page.reload} /> : <Loading />)}
      {d && (
        <>
          <Typography variant="body2" color="text.secondary">
            {plural(d.people, 'person has', 'people have')} points{d.from && `, from ${formatDateTime(d.from)} to ${formatDateTime(d.until!)}`}. With equal points, who had them first is in front.
          </Typography>
          <DataTable tableId="points-board" ariaLabel={board.name} columns={PLACES} rows={d.rows} getRowId={(r) => r.who} rowLabel={(r) => r.name} onRowClick={(r) => onPerson(r.who)} emptyText="Nobody has points in this period yet." />
          {d.rewards.length > 0 && (
            <Card title="Rewards">
              {d.rewards.map((r) => <Typography key={`${r.from}-${r.title}`} variant="body2">{r.from === r.to ? `Place ${r.from}` : `Places ${r.from} to ${r.to}`}: {r.title}</Typography>)}
            </Card>
          )}
          {d.period !== 'all' && <Winners about={`board:${board.id}:${d.key}`} versions={d.versions} wait={d.over ? null : 'Winners are published once the period is over.'} onDone={page.reload} />}
        </>
      )}
    </Stack>
  );
}

const signed = (n: number) => `${n > 0 ? '+' : ''}${formatValue(n, 'number')}`;
const what = (l: Line) => [l.rule, l.label, l.undo && 'taken back', l.note].filter(Boolean).join(' · ');

function History({ boards, manager, onPerson }: Readonly<{ boards: Board[]; manager: boolean; onPerson: (who: string) => void }>) {
  const { org } = usePortal();
  const [board, setBoard] = useState('');
  const [source, setSource] = useState('');
  const [giving, setGiving] = useState(false);
  const refetch = useRef<(() => void) | null>(null);
  const fetchRows = useCallback(async (q: TableQuery, signal: AbortSignal) => {
    const sort = q.sort ? `${q.sort.dir === 'desc' ? '-' : ''}${q.sort.field}` : '';
    const { items, total } = await readHistory(org.slug, { board, source, q: q.search, page: String(q.page), size: String(q.pageSize), sort }, signal);
    return { rows: items, total };
  }, [org.slug, board, source]);
  const columns: DataColumn<Line>[] = [
    { field: 'at', header: 'When', type: 'datetime', filterable: false, hideable: false },
    { field: 'name', header: 'Name', sortable: false, filterable: false, render: (l) => l.name || l.person },
    { field: 'points', header: 'Points', type: 'number', align: 'right', filterable: false, render: (l) => signed(l.points) },
    { field: 'rule', header: 'What for', sortable: false, filterable: false, render: what, exportValue: what },
    { field: 'board', header: 'Leaderboard', sortable: false, filterable: false, value: (l) => boards.find((b) => b.id === l.board)?.name ?? l.board },
    { field: 'by', header: 'By', sortable: false, filterable: false, hidden: true },
  ];
  return (
    <Stack spacing={2}>
      <Typography variant="body2" color="text.secondary">Nothing in the history is ever changed: what is cancelled gets a second line that takes its points back.</Typography>
      <Stack direction="row" spacing={2} useFlexGap sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
        <TextField select label="Leaderboard" value={board} onChange={(e) => setBoard(e.target.value)} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }} sx={{ minWidth: 180 }}>
          <MenuItem value="">All</MenuItem>
          {boards.map((b) => <MenuItem key={b.id} value={b.id}>{b.name}</MenuItem>)}
        </TextField>
        <TextField select label="What for" value={source} onChange={(e) => setSource(e.target.value)} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }} sx={{ minWidth: 180 }}>
          <MenuItem value="">Everything</MenuItem>
          {choices({ ...SOURCES, manual: 'Given by hand' }).map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
        </TextField>
        {manager && <Button variant="contained" onClick={() => setGiving(true)}>Give points</Button>}
      </Stack>
      <DataTable tableId="points-history" ariaLabel="History" columns={columns} fetchRows={fetchRows} refetchRef={refetch} getRowId={(l) => l.id} onRowClick={(l) => onPerson(l.person)} emptyText="Nobody has got points yet." />
      {giving && (
        <GiveDialog
          boards={boards}
          onClose={() => setGiving(false)}
          onDone={() => {
            setGiving(false);
            refetch.current?.();
          }}
        />
      )}
    </Stack>
  );
}

function GiveDialog({ boards, onClose, onDone }: Readonly<{ boards: Board[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const [once] = useState(() => crypto.randomUUID());
  const form = useSchemaForm(giveSchema, {
    defaultValues: { board: boards[0]!.id, email: '', name: '', points: '', note: '' },
    onSubmit: async (v) => {
      const { balance } = await givePoints(org.slug, { ...v, once });
      notifySuccess(`Saved. They have ${plural(balance, 'point', 'points')} now.`);
      onDone();
    },
  });
  return (
    <FormDialog title="Give points" description="A number below zero takes points away. It is a line of its own in the history and cannot be deleted." submitLabel="Save" onClose={onClose} form={form}>
      <FormSelect name="board" label="Leaderboard" options={boards.map((b) => ({ value: b.id, label: b.name }))} />
      <FormText name="email" label="Email address" type="email" />
      <FormText name="name" label="Name (optional)" />
      <FormNumber name="points" label="Points" />
      <FormText name="note" label="What for" multiline />
    </FormDialog>
  );
}

function PersonDialog({ email, boards, onClose }: Readonly<{ email: string; boards: Board[]; onClose: () => void }>) {
  const { org } = usePortal();
  const page = useApi<Person>(personPath(org.slug, email));
  const d = page.data;
  const nameOf = (id: string) => boards.find((b) => b.id === id)?.name ?? id;
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="points-person">
      <DialogTitle id="points-person" sx={{ overflowWrap: 'anywhere' }}>{d?.name || email}</DialogTitle>
      <DialogContent>
        {!d && (page.error ? <Problem error={page.error} retry={page.reload} /> : <Loading />)}
        {d && (
          <Stack spacing={1.5}>
            <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{d.person}</Typography>
            {d.boards.map((b) => <Typography key={b.board}>{nameOf(b.board)}: <strong>{plural(b.balance, 'point', 'points')}</strong></Typography>)}
            {d.lines.length === 0 && <Empty>No lines yet.</Empty>}
            <Box component="ul" sx={{ listStyle: 'none', p: 0, m: 0 }}>
              {d.lines.map((l) => (
                <Box component="li" key={l.id} sx={{ display: 'flex', gap: 1.5, py: 0.75, borderTop: 1, borderColor: 'divider' }}>
                  <Typography variant="body2" sx={{ fontWeight: 650, minWidth: 56 }}>{signed(l.points)}</Typography>
                  <Typography variant="body2" sx={{ flexGrow: 1, overflowWrap: 'anywhere' }}>{what(l)}</Typography>
                  <Typography variant="caption" color="text.secondary">{formatDateTime(l.at)}</Typography>
                </Box>
              ))}
            </Box>
          </Stack>
        )}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
