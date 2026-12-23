/** Competitors: how the organization does next to them, the list, what to do about it, new ones to add, and the settings. */
import {
  canManage, Card, DataTable, formatDateTime, formatValue, ScoreRing, SectionHeader, Stat, StatusChip, UrlTabs, useApi, useParam, usePortal, type DataColumn, type TabItem,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, plural, Problem, Status } from '../common.tsx';
import { boardPath, PART_NAMES, PARTS, type Board, type Competitor } from './api.ts';
import { CompetitorPage } from './CompetitorPage.tsx';
import { CompetitorDialog } from './dialogs.tsx';
import { Found } from './Found.tsx';
import { LookupDialog } from './Lookup.tsx';
import { Settings } from './Settings.tsx';
import { Suggestions } from './Suggestions.tsx';

export const score = (n: number | null): string => (n === null ? '—' : String(Math.round(n)));

/** "Blue: 10% more followers". */
export function changeText(c: Board['changes'][number]): string {
  if (c.kind === 'rating') return `${c.name}: rating went from ${c.from} to ${c.to}`;
  const n = c.value!;
  if (c.kind === 'pages') return `${c.name}: ${plural(n, 'new page', 'new pages')} on its website`;
  return `${c.name}: ${Math.abs(n)}% ${n > 0 ? 'more' : 'fewer'} followers`;
}

export function Competitors({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const board = useApi<Board>(boardPath(org.slug));
  const [open, setOpen] = useParam('competitor');
  const [adding, setAdding] = useState<'own' | 'other' | null>(null);
  const [looking, setLooking] = useState(false);

  const { data, reload } = board;
  if (open) {
    return (
      <CompetitorPage
        id={open}
        onBack={() => {
          setOpen(null);
          reload();
        }}
      />
    );
  }
  const tabs: TabItem[] = data ? [
    { value: 'compare', label: 'Comparison', content: <Comparison board={data} onOpen={setOpen} onAdd={manager ? () => setAdding('own') : undefined} /> },
    { value: 'list', label: 'All competitors', count: data.items.length, content: <List board={data} onOpen={setOpen} /> },
    { value: 'suggestions', label: 'Suggestions', count: data.openSuggestions, content: <Suggestions onChanged={reload} /> },
    ...(manager ? [
      { value: 'find', label: 'Find new ones', content: <Found onAdded={reload} /> },
      { value: 'settings', label: 'Settings', content: <Settings onSaved={reload} /> },
    ] : []),
  ] : [];

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Who you compete with, how you do next to them, and what to do about it. Figures come from your connected searches and from what you write down."
        actions={manager && (
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button variant="outlined" color="inherit" onClick={() => setLooking(true)}>Look up a public profile</Button>
            <Button variant="contained" onClick={() => setAdding('other')}>Add a competitor</Button>
          </Stack>
        )}
      />
      {!data && (board.error ? <Problem error={board.error} retry={reload} /> : <Loading />)}
      {data && <UrlTabs label="Competitor pages" items={tabs} />}
      {looking && <LookupDialog onClose={() => setLooking(false)} />}
      {adding && (
        <CompetitorDialog
          competitor={null}
          own={adding === 'own'}
          onClose={() => setAdding(null)}
          onDone={(c) => {
            setAdding(null);
            setOpen(c.id);
          }}
        />
      )}
    </Stack>
  );
}

function Comparison({ board, onOpen, onAdd }: Readonly<{ board: Board; onOpen: (id: string) => void; onAdd?: () => void }>) {
  const own = board.items.find((c) => c.own);
  const ranked = board.items.filter((c) => c.rank !== null);
  if (board.items.length === 0) return <Empty>No competitors yet. An owner or admin adds one, or finds some with a search.</Empty>;
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: 2 }}>
        <Stat label="Competitors" value={board.items.filter((c) => !c.own && c.status !== 'archived').length} />
        <Stat label="Your score" value={score(own?.score ?? null)} />
        <Stat label="Your rank" value={own?.rank ? `${own.rank} of ${ranked.length}` : '—'} />
        <Stat label="Open suggestions" value={board.openSuggestions} />
        <Stat label="Last refresh" value={board.refreshedAt ? formatDateTime(board.refreshedAt) : 'Never'} />
      </Box>
      {!own && onAdd && (
        <Card title="Compare with yourself">
          <Typography variant="body2" sx={{ mb: 1 }}>Add your own business. Its social figures come from this portal by themselves.</Typography>
          <Button variant="outlined" color="inherit" onClick={onAdd}>Add your own business</Button>
        </Card>
      )}
      <Card title="Who does best">
        {ranked.length === 0 && <Empty>No figures yet. Open a competitor to refresh it or to write its figures down.</Empty>}
        <Stack component="ol" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {ranked.slice(0, 10).map((c) => (
            <Box key={c.id} component="li" sx={{ display: 'flex', gap: 1.5, alignItems: 'center' }}>
              <Typography sx={{ width: 24, fontVariantNumeric: 'tabular-nums' }}>{c.rank}</Typography>
              <ScoreRing score={c.score} label={`Score of ${c.name}`} />
              <Link component="button" type="button" onClick={() => onOpen(c.id)} sx={{ textAlign: 'left' }}>{c.name}</Link>
              {c.own && <StatusChip label="You" tone="info" />}
            </Box>
          ))}
        </Stack>
      </Card>
      <Card title="Part by part">
        <Box sx={{ overflowX: 'auto' }}>
          <Table size="small" aria-label="Scores part by part">
            <TableHead>
              <TableRow><TableCell>Part</TableCell><TableCell align="right">You</TableCell><TableCell align="right">Average</TableCell><TableCell align="right">Best</TableCell><TableCell>Who is best</TableCell></TableRow>
            </TableHead>
            <TableBody>
              {board.parts.map((p) => (
                <TableRow key={p.id}>
                  <TableCell>{p.label}</TableCell><TableCell align="right">{score(p.own)}</TableCell><TableCell align="right">{score(p.average)}</TableCell>
                  <TableCell align="right">{score(p.best)}</TableCell><TableCell>{p.bestName ?? '—'}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </Box>
        <Typography variant="caption" color="text.secondary">Scores go from 0 to 100. A dash means there is no figure yet; it does not count against anybody.</Typography>
      </Card>
      <Card title="What changed in 30 days">
        {board.changes.length === 0 && <Empty>Nothing yet.</Empty>}
        <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
          {board.changes.map((c) => <li key={`${c.id}-${c.kind}`}><Typography variant="body2">{changeText(c)}</Typography></li>)}
        </Box>
      </Card>
    </Stack>
  );
}

const STATUSES = [{ value: 'active', label: 'Active' }, { value: 'paused', label: 'Paused' }, { value: 'archived', label: 'Archived' }];
const COLUMNS: DataColumn<Competitor>[] = [
  { field: 'name', header: 'Name', hideable: false },
  { field: 'status', header: 'Status', type: 'enum', options: STATUSES, render: (c) => <Status value={c.status} /> },
  { field: 'category', header: 'Category' },
  { field: 'place', header: 'Place', hidden: true },
  { field: 'score', header: 'Score', type: 'number', align: 'right', render: (c) => score(c.score) },
  ...PARTS.map((p): DataColumn<Competitor> => ({ field: `parts.${p}`, header: PART_NAMES[p], type: 'number', align: 'right', render: (c) => score(c.parts[p]) })),
  { field: 'facts.followers', header: 'Followers', type: 'number', align: 'right', render: (c) => formatValue(c.facts.followers, 'number', undefined, true) },
  { field: 'facts.rating', header: 'Rating', type: 'number', align: 'right' },
  { field: 'refreshedAt', header: 'Refreshed', type: 'datetime' },
];

function List({ board, onOpen }: Readonly<{ board: Board; onOpen: (id: string) => void }>) {
  return (
    <DataTable tableId="competitors" ariaLabel="Competitors" columns={COLUMNS} rows={board.items} getRowId={(c) => c.id} rowLabel={(c) => c.name} onRowClick={(c) => onOpen(c.id)} emptyText="No competitors match." />
  );
}
