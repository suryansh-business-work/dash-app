/** The people of a launched campaign by what they did, one person's story, the CSV, and keeping a group as an audience. */
import { DetailDrawer, formatDateTime, formatMoney, ScrollBox, StatusChip, useApi, useDebounced, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, Problem } from '../common.tsx';
import { csvPath, eventsPath, recipientsPath, type Happening, type People, type Person } from './api.ts';
import { KeepDialog } from './dialogs.tsx';
import { Pager, personState } from './parts.tsx';
import { PersonHistory } from './PersonHistory.tsx';

const GROUPS: Record<string, string> = {
  all: 'Everyone', waiting: 'Waiting', reached: 'Sent', delivered: 'Delivered', opened: 'Opened', 'not-opened': 'Did not open', clicked: 'Clicked', replied: 'Replied', converted: 'Brought a result',
  unsubscribed: 'Unsubscribed', failed: 'Failed', skipped: 'Left out', cancelled: 'Cancelled',
};
const HAPPENED: Record<string, string> = {
  listed: 'Put on the list', queued: 'Handed over for sending', sent: 'Sent', delivered: 'Delivered', open: 'Opened it', 'machine-open': 'Loaded by a mail app (not counted)',
  click: 'Pressed a link', replied: 'Wrote back', unsubscribed: 'Unsubscribed',
};

type Props = Readonly<{ campaign: string; name: string; counts: Record<string, number>; onOpen: (id: string) => void }>;

export function Recipients({ campaign, name, counts, onOpen }: Props) {
  const { org } = usePortal();
  const [which, setWhich] = useState('all');
  const [q, setQ] = useState('');
  const [page, setPage] = useState(1);
  const [person, setPerson] = useState<Person | null>(null);
  const [keeping, setKeeping] = useState(false);
  const search = useDebounced(q.trim(), 300);
  const people = useApi<People>(recipientsPath(org.slug, campaign, which, search, page));
  if (!people.data) return people.error ? <Problem error={people.error} retry={people.reload} /> : <Loading />;
  const { items, total, page: at, pageSize } = people.data;

  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: { sm: 'center' } }}>
        <TextField select label="Show" value={which} onChange={(e) => { setWhich(e.target.value); setPage(1); }} size="small" sx={{ minWidth: 200 }}>
          {Object.entries(GROUPS).map(([k, l]) => <MenuItem key={k} value={k}>{l} ({counts[k]})</MenuItem>)}
        </TextField>
        <TextField label="Search people" value={q} onChange={(e) => { setQ(e.target.value); setPage(1); }} size="small" sx={{ flexGrow: 1 }} />
        <Button component="a" href={csvPath(org.slug, campaign, which)} download>Download CSV</Button>
        <Button onClick={() => setKeeping(true)} disabled={total === 0}>Keep as audience</Button>
      </Stack>
      {items.length === 0 ? <Empty>Nobody here.</Empty> : (
        <ScrollBox label="People of this campaign">
          <Table size="small" aria-label="People of this campaign">
            <TableHead>
              <TableRow><TableCell>Person</TableCell><TableCell>State</TableCell><TableCell>Sent</TableCell><TableCell align="right">Opens</TableCell><TableCell align="right">Clicks</TableCell><TableCell align="right">Revenue</TableCell><TableCell /></TableRow>
            </TableHead>
            <TableBody>
              {items.map((p) => (
                <TableRow key={p.id} hover>
                  <TableCell>{p.name}<Typography variant="caption" color="text.secondary" component="div">{p.email ?? p.phone}</Typography></TableCell>
                  <TableCell><StatusChip {...personState(p)} />{p.reason && <Typography variant="caption" color="text.secondary" component="div">{p.reason}</Typography>}</TableCell>
                  <TableCell>{p.sentAt ? formatDateTime(p.sentAt) : '—'}</TableCell>
                  <TableCell align="right">{p.opens}</TableCell>
                  <TableCell align="right">{p.clicks}</TableCell>
                  <TableCell align="right">{p.conversions > 0 ? formatMoney(p.revenue) : '—'}</TableCell>
                  <TableCell align="right"><Button size="small" onClick={() => setPerson(p)}>Story</Button></TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      <Pager page={at} pageSize={pageSize} total={total} onPage={setPage} />
      {person && <Story person={person} onClose={() => setPerson(null)} onOpen={onOpen} />}
      {keeping && <KeepDialog campaign={campaign} which={which} suggestion={`${name}: ${GROUPS[which]}`} onClose={() => setKeeping(false)} />}
    </Stack>
  );
}

function Story({ person, onClose, onOpen }: Readonly<{ person: Person; onClose: () => void; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const events = useApi<{ items: Happening[] }>(eventsPath(org.slug, person.id));
  return (
    <DetailDrawer open onClose={onClose} title={person.name} subtitle={person.email ?? person.phone}>
      <Stack spacing={2}>
        {events.error && <Problem error={events.error} retry={events.reload} />}
        <div>
          {events.data?.items.map((e) => (
            <Typography key={`${e.at}-${e.kind}`} variant="body2" sx={{ py: 0.5, overflowWrap: 'anywhere' }}>
              {formatDateTime(e.at)} · {HAPPENED[e.kind]}{e.detail && `: ${e.detail}`}{e.device && ` (${e.device})`}
            </Typography>
          ))}
        </div>
        <PersonHistory contact={person.contact} onOpen={onOpen} />
      </Stack>
    </DetailDrawer>
  );
}
