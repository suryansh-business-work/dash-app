/** Every step of the checks, and who opened a number or a file. */
import { formatDateTime, ScrollBox, useApi, useDebounced, usePortal } from '@dashapp/platform-ui';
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
import { Empty, Loading, Problem, text } from '../common.tsx';
import { logPath, type Lines } from './api.ts';
import { WHAT } from './words.tsx';

export function PaperLog() {
  const { org } = usePortal();
  const [look, setLook] = useState({ q: '', what: '', days: '30', page: 1 });
  const q = useDebounced(look.q, 300);
  const { data, error, reload } = useApi<Lines>(logPath(org.slug, { ...look, q, page: String(look.page) }));
  const set = (key: 'q' | 'what' | 'days') => text((v) => setLook((now) => ({ ...now, [key]: v, page: 1 })));
  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
        <TextField label="Search by address" value={look.q} onChange={set('q')} type="search" sx={{ flexGrow: 1 }} />
        <TextField select label="What happened" value={look.what} onChange={set('what')} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }} sx={{ minWidth: 220 }}>
          <MenuItem value="">Everything</MenuItem>
          {Object.entries(WHAT).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        <TextField select label="Days" value={look.days} onChange={set('days')} sx={{ minWidth: 140 }}>
          {['1', '7', '30', '90', '365'].map((d) => <MenuItem key={d} value={d}>{d === '1' ? 'Last day' : `Last ${d} days`}</MenuItem>)}
        </TextField>
      </Stack>
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : data.items.length === 0 ? <Empty>Nothing happened in these days.</Empty> : (
        <ScrollBox label="Log">
          <Table aria-label="Log" size="small">
            <TableHead><TableRow>{['When', 'Who', 'What', 'Document', 'Of', 'Text'].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
            <TableBody>
              {data.items.map((l) => (
                <TableRow key={l.id}>{[formatDateTime(l.at), l.by, WHAT[l.what], l.label, l.person, l.text].map((cell, i) => <TableCell key={i} sx={{ overflowWrap: 'anywhere' }}>{cell || '—'}</TableCell>)}</TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {data && data.total > data.pageSize && <Pagination count={Math.ceil(data.total / data.pageSize)} page={look.page} onChange={(_, page) => setLook((now) => ({ ...now, page }))} />}
    </Stack>
  );
}
