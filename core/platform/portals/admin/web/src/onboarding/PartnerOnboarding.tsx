/** Partners joining: the requests of people outside, how it goes, and what the organization asks of them. */
import { formatDateTime, OpenRow, ScrollBox, SectionHeader, StatusChip, UrlTabs, useApi, useDebounced, useParam, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { Empty, Loading, Problem, text, useManager } from '../common.tsx';
import { queuePath, type Kind, type Queue } from './api.ts';
import { Joining } from './Joining.tsx';
import { PartnerSettings } from './PartnerSettings.tsx';
import { ReviewDialog } from './Review.tsx';
import { KINDS, Status } from './status.tsx';

export function PartnerOnboarding({ title }: Readonly<{ title: string }>) {
  const manager = useManager();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="People outside your organization apply, send documents and ask here. They use pages of the Client portal; you answer on this one." />
      {manager ? (
        <UrlTabs
          label="Partner onboarding"
          items={[
            { value: 'requests', label: 'Requests', content: <Requests /> },
            { value: 'figures', label: 'How it goes', content: <Joining /> },
            { value: 'settings', label: 'What you ask', content: <PartnerSettings /> },
          ]}
        />
      ) : <Alert severity="info">Only organization owners and admins see what applicants told about themselves.</Alert>}
    </Stack>
  );
}

const STATES = { todo: 'Waits for you', waiting: 'Waits for them', done: 'Done' };

function Requests() {
  const { org } = usePortal();
  const [kind, setKind] = useState('');
  const [state, setState] = useState('todo');
  const [q, setQ] = useState('');
  const [page, setPage] = useState(1);
  const [open, setOpen] = useParam('request');
  const words = useDebounced(q, 300);
  const { data, error, reload } = useApi<Queue>(queuePath(org.slug, { kind, state, q: words, page: String(page) }));
  const first = (set: (v: string) => void) => text((v) => { set(v); setPage(1); });
  const waits = (k: Kind) => (data?.todo[k] ? ` (${data.todo[k]})` : '');
  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
        <TextField label="Search" value={q} onChange={first(setQ)} type="search" sx={{ flexGrow: 1 }} />
        <TextField select label="Kind" value={kind} onChange={first(setKind)} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }} sx={{ minWidth: 180 }}>
          <MenuItem value="">Everything</MenuItem>
          {(Object.keys(KINDS) as Kind[]).map((k) => <MenuItem key={k} value={k}>{KINDS[k]}{waits(k)}</MenuItem>)}
        </TextField>
        <TextField select label="State" value={state} onChange={first(setState)} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }} sx={{ minWidth: 180 }}>
          <MenuItem value="">All</MenuItem>
          {Object.entries(STATES).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
      </Stack>
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : data.items.length === 0 ? <Empty>No requests here.</Empty> : (
        <ScrollBox label="Requests">
          <Table aria-label="Requests">
            <TableHead><TableRow>{['Request', 'Kind', 'From', 'State', 'Since', 'Looked after by'].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
            <TableBody>
              {data.items.map((c) => (
                <OpenRow key={c.id} onOpen={() => setOpen(c.id)} aria-label={`Open ${c.number} ${c.title}`}>
                  <TableCell>{c.number} {c.title}</TableCell>
                  <TableCell>{KINDS[c.kind]}</TableCell>
                  <TableCell>{c.email}</TableCell>
                  <TableCell><Status of={c.status} />{c.late && <StatusChip label="Late" tone="bad" />}</TableCell>
                  <TableCell>{formatDateTime(c.since)}</TableCell>
                  <TableCell>{c.owner || '—'}</TableCell>
                </OpenRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {data && data.total > data.pageSize && <Pagination count={Math.ceil(data.total / data.pageSize)} page={page} onChange={(_, next) => setPage(next)} />}
      {open && <ReviewDialog id={open} onClose={() => { setOpen(null); reload(); }} onOpen={setOpen} />}
    </Stack>
  );
}
