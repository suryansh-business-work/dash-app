import { Card, ScrollBox, SectionHeader, useDebounced, usePortal, useApi } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type UsersAnswer } from './api.ts';
import { personLabel, when } from './format.ts';
import { PeriodBar, usePeriod } from './Period.tsx';
import { Profile } from './Person.tsx';
import { Loaded, Truncated } from './Shared.tsx';

/** Users: the people and signed-out devices the apps saw, and each one's time and latest steps. */
export function Users({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [search, setSearch] = useState('');
  const q = useDebounced(search.trim(), 300);
  const [open, setOpen] = useState<string | null>(null);
  const state = useApi<UsersAnswer>(`${analyticsApi(org.slug, 'users')}?${query}${q ? `&q=${encodeURIComponent(q)}` : ''}`);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="People by the id your app signs them in with; visitors by their device until they sign in." actions={<PeriodBar value={period} onChange={setPeriod} platforms />} />
      <TextField size="small" label="Find a person" helperText="By id, or by name, email or phone number when your organization keeps them." value={search} onChange={(e) => setSearch(e.target.value)} sx={{ maxWidth: 360 }} />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <Card title={d.total > d.users.length ? `The latest ${d.users.length} of ${d.total.toLocaleString()}` : `${d.total.toLocaleString()} people`}>
              {d.users.length === 0 ? (
                <Typography variant="body2" color="text.secondary">{q ? 'Nobody matches.' : 'Nobody in this period.'}</Typography>
              ) : (
                <ScrollBox label="People">
                  <Table size="small" aria-label="People">
                    <TableHead>
                      <TableRow><TableCell>Who</TableCell><TableCell align="right">Events</TableCell><TableCell align="right">Sessions</TableCell><TableCell>First seen</TableCell><TableCell>Last seen</TableCell><TableCell>Platform</TableCell></TableRow>
                    </TableHead>
                    <TableBody>
                      {d.users.map((u) => (
                        <TableRow key={u.actor} hover>
                          <TableCell><Button size="small" color="inherit" sx={{ textTransform: 'none' }} onClick={() => setOpen(u.actor)}>{u.known?.name || personLabel(u.actor)}</Button>{u.known && <Typography variant="caption" component="div" color="text.secondary" sx={{ px: 0.625 }}>{[u.known.name && personLabel(u.actor), u.known.email, u.known.phone].filter(Boolean).join(' · ')}</Typography>}</TableCell>
                          <TableCell align="right">{u.events.toLocaleString()}</TableCell>
                          <TableCell align="right">{u.sessions.toLocaleString()}</TableCell>
                          <TableCell>{when(u.firstSeenAt)}</TableCell>
                          <TableCell>{when(u.lastSeenAt)}</TableCell>
                          <TableCell>{u.lastPlatform || '—'}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </ScrollBox>
              )}
            </Card>
          </Stack>
        )}
      </Loaded>
      {open && <Profile actor={open} onClose={() => setOpen(null)} onDeleted={state.reload} />}
    </Stack>
  );
}
