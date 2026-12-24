/** Connected apps: what works with the portals now, whose it is, and a way to stop it. Owners and admins see everybody's. */
import {
  Empty, errorMessage, KeyValues, Loading, notifyError, notifySuccess, Problem, ScrollBox, SectionHeader, t, useApi, useConfirm, useDebounced, usePortal,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TablePagination from '@mui/material/TablePagination';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, endConnection, portalName, type Connection, type ConnectionPage, type ConnectInfo } from './api.ts';
import { AccessChip, ConnectionStatus, ListFilters, ListState, when } from './parts.tsx';

const SIZE = 25;

type Props = Readonly<{ kind: Connection['kind']; empty: string; label: string }>;

/** The table behind "Connected apps" and "Personal tokens". */
export function ConnectionTable({ kind, empty, label }: Props) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [q, setQ] = useState('');
  const [status, setStatus] = useState('active');
  const [mine, setMine] = useState(false);
  const [page, setPage] = useState(0);
  const [open, setOpen] = useState<Connection | null>(null);
  const search = useDebounced(q.trim());
  const list = useApi<ConnectionPage>(api(org.slug, 'connections', { q: search, 'f.status': status, 'f.kind': kind, mine: mine ? 1 : '', page: page + 1, pageSize: SIZE }));
  const portals = useApi<ConnectInfo>(api(org.slug, 'connect')).data?.portals;
  const all = list.data?.all ?? false;
  const items = list.data?.items ?? [];
  const filter = (change: () => void) => { change(); setPage(0); };
  const names = (c: Connection) => c.portals.map((p) => portalName(portals, p)).join(', ');

  const stop = async (c: Connection) => {
    const yes = await confirm({
      title: t('Stop “{{name}}”?', { name: c.name }),
      message: t('It loses its access within seconds, in every portal. To use it again, it has to be connected again.'),
      confirmLabel: t('Stop it'),
      destructive: true,
    });
    if (!yes) return;
    try {
      await endConnection(org.slug, c.id);
      notifySuccess(t('“{{name}}” no longer has access.', { name: c.name }));
      setOpen(null);
    } catch (e) {
      notifyError(errorMessage(e));
    }
    list.reload();
  };

  return (
    <Stack spacing={1.5}>
      <ListFilters
        q={q} onQ={(v) => filter(() => setQ(v))} status={status} onStatus={(v) => filter(() => setStatus(v))} width={130} all={all} mine={mine} onMine={(v) => filter(() => setMine(v))}
        statuses={[['active', 'Active'], ['expired', 'Expired'], ['revoked', 'Removed'], ['', 'All']]}
      />
      <ListState loading={list.loading} loaded={Boolean(list.data)} error={list.error} reload={list.reload} count={items.length} empty={search || status !== 'active' ? t('Nothing matches.') : empty} />
      {items.length > 0 && (
        <Box sx={{ overflowX: 'auto' }}>
          <ScrollBox label={label}>
            <Table size="small" aria-label={label}>
              <TableHead>
                <TableRow>
                  <TableCell>{t('Name')}</TableCell>
                  {all && <TableCell>{t('Person')}</TableCell>}
                  <TableCell>{t('Portals')}</TableCell>
                  <TableCell>{t('May')}</TableCell>
                  <TableCell>{t('Last used')}</TableCell>
                  <TableCell>{t('Works until')}</TableCell>
                  <TableCell>{t('Status')}</TableCell>
                  <TableCell />
                </TableRow>
              </TableHead>
              <TableBody>
                {items.map((c) => (
                  <TableRow key={c.id}>
                    <TableCell sx={{ fontWeight: 600 }}>{c.name}</TableCell>
                    {all && <TableCell>{c.person}</TableCell>}
                    <TableCell>{names(c)}</TableCell>
                    <TableCell><AccessChip access={c.access} /></TableCell>
                    <TableCell>{when(c.lastUsedAt)}</TableCell>
                    <TableCell>{when(c.expiresAt)}</TableCell>
                    <TableCell><ConnectionStatus status={c.status} /></TableCell>
                    <TableCell sx={{ whiteSpace: 'nowrap', textAlign: 'right' }}>
                      <Button size="small" color="inherit" aria-label={t('Details of {{name}}', { name: c.name })} onClick={() => setOpen(c)}>{t('Details')}</Button>
                      {c.status === 'active' && <Button size="small" color="error" aria-label={t('Stop {{name}}', { name: c.name })} onClick={() => void stop(c)}>{t('Stop')}</Button>}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
          <TablePagination component="div" count={list.data!.total} page={page} rowsPerPage={SIZE} rowsPerPageOptions={[SIZE]} onPageChange={(_, next) => setPage(next)} />
        </Box>
      )}
      {open && (
        <Dialog open onClose={() => setOpen(null)} fullWidth maxWidth="sm" aria-labelledby="connection-title">
          <DialogTitle id="connection-title">{open.name}</DialogTitle>
          <DialogContent dividers>
            <KeyValues items={[
              [t('Person'), open.person],
              [t('Kind'), open.kind === 'app' ? t('AI app') : t('Personal token')],
              [t('Portals'), names(open)],
              [t('May'), <AccessChip key="may" access={open.access} />],
              [t('Connected'), when(open.createdAt)],
              [t('Last used'), when(open.lastUsedAt)],
              [t('Works until'), when(open.expiresAt)],
              [t('Status'), <ConnectionStatus key="status" status={open.status} />],
              ...(open.returnsTo ? [[t('Signs in through'), open.returnsTo] as [string, string]] : []),
              ...(open.endedBy ? [[t('Ended by'), open.endedBy] as [string, string]] : []),
              ...(open.endedWhy ? [[t('Why it ended'), open.endedWhy] as [string, string]] : []),
            ]} />
            {open.kind === 'app' && <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 1.5, mb: 0 }}>{t('The app chose its own name. “Signs in through” shows where its answers go.')}</Typography>}
          </DialogContent>
          <DialogActions>
            {open.status === 'active' && <Button color="error" onClick={() => void stop(open)}>{t('Stop')}</Button>}
            <Button variant="contained" color="inherit" onClick={() => setOpen(null)}>{t('Close')}</Button>
          </DialogActions>
        </Dialog>
      )}
    </Stack>
  );
}

export function Connections({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={t('AI apps that were allowed to work in {{org}}. Stop any you do not know or no longer use.', { org: org.name })} />
      <ConnectionTable kind="app" label={t('Connected apps')} empty={t('No AI app is connected yet.')} />
    </Stack>
  );
}
