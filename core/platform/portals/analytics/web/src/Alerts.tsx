import { canManage, Card, errorMessage, moduleApi, request, ScrollBox, SectionHeader, sectionPath, StatusChip, usePortal, useApi, type PortalRecord, type RecordPage, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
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
import { Link as RouterLink } from 'react-router-dom';
import { analyticsApi, type AlertState, type CheckAnswer } from './api.ts';
import { when } from './format.ts';
import { Loaded, Records, useModule } from './Shared.tsx';
import { OWN_FIGURE } from './Watch.tsx';

const CONDITIONS: Record<string, string> = { above: 'is above', below: 'is below', 'rises-by': 'rises by %', 'falls-by': 'falls by %' };
const ERRORS: Record<string, string> = {
  'tile-gone': 'That figure is no longer on its dashboard.',
  'no-comparison': 'There is no earlier figure to compare with.',
  'load-failed': 'The dashboard could not be read.',
  'bad-condition': 'The condition is not one this check knows.',
};

export function statusOf(state: AlertState | undefined, active: boolean): { label: string; tone: Tone } {
  if (!active) return { label: 'Paused', tone: 'neutral' };
  switch (state?.status) {
    case 'triggered':
      return { label: 'Tripped', tone: 'bad' };
    case 'ok':
      return { label: 'OK', tone: 'good' };
    case 'error':
      return { label: 'Cannot check', tone: 'warn' };
    default:
      return { label: 'Not checked yet', tone: 'neutral' };
  }
}

/** Alerts: a figure on a dashboard watched every hour, with a mail to its recipients when it crosses the line. */
export function Alerts({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const module = useModule('alerts');
  const tileLabel = (key: unknown) => module?.fields.find((f) => f.key === 'tile')?.options?.find((o) => o.value === key)?.label ?? String(key ?? '');
  const alerts = useApi<RecordPage>(`${moduleApi(org.slug, 'alerts')}?pageSize=100`);
  const states = useApi<Record<string, AlertState>>(analyticsApi(org.slug, 'alerts/state'));
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<{ severity: 'success' | 'error' | 'info'; text: string } | null>(null);

  const checkNow = async (a: PortalRecord) => {
    setBusy(a.id);
    setNote(null);
    try {
      const out = await request<CheckAnswer>(analyticsApi(org.slug, `alerts/${encodeURIComponent(a.id)}/check`), { method: 'POST' });
      const name = String(a.values.name ?? 'The alert');
      if (out.status === 'triggered') setNote({ severity: 'info', text: `${name} tripped${out.notified ? ' and its recipients were told' : ''}.` });
      else if (out.status === 'ok') setNote({ severity: 'success', text: `${name} is under its line.` });
      else setNote({ severity: 'error', text: ERRORS[out.error ?? ''] ?? 'The alert could not be checked.' });
    } catch (error) {
      setNote({ severity: 'error', text: errorMessage(error) });
    } finally {
      setBusy(null);
      states.reload();
    }
  };

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Every active alert is checked once an hour. A tripped alert tells its recipients by mail or in a Slack channel at once, then once a day while it stays tripped." />
      <Card title="How they stand">
        <Stack spacing={1.5}>
          {note && <Alert severity={note.severity} onClose={() => setNote(null)}>{note.text}</Alert>}
          <Loaded state={alerts}>
            {(page) => page.items.length === 0 ? (
              <Typography variant="body2" color="text.secondary">No alerts yet. Add one below.</Typography>
            ) : (
              <ScrollBox label="Alerts">
                <Table size="small" aria-label="Alerts">
                  <TableHead>
                    <TableRow><TableCell>Alert</TableCell><TableCell>Watches</TableCell><TableCell>Status</TableCell><TableCell>Last checked</TableCell><TableCell /></TableRow>
                  </TableHead>
                  <TableBody>
                    {page.items.map((a) => {
                      const state = states.data?.[a.id];
                      const status = statusOf(state, a.values.active !== false);
                      return (
                        <TableRow key={a.id}>
                          <TableCell>{String(a.values.name ?? '')}</TableCell>
                          <TableCell>
                            {tileLabel(a.values.tile)} {CONDITIONS[String(a.values.condition)] ?? ''} {String(a.values.threshold ?? '')}
                            <Typography variant="caption" component="div" color="text.secondary">over the last {String(a.values.days ?? 7)} days</Typography>
                            {a.values.tile === OWN_FIGURE && <Link component={RouterLink} variant="caption" to={`${sectionPath(org.slug, 'dashboards')}?id=${encodeURIComponent(String(a.values.figure).split('/')[0]!)}`}>Open its dashboard</Link>}
                          </TableCell>
                          <TableCell>
                            <StatusChip label={status.label} tone={status.tone} />
                            {state?.status === 'error' && state.error && <Typography variant="caption" component="div" color="text.secondary">{ERRORS[state.error] ?? state.error}</Typography>}
                          </TableCell>
                          <TableCell>{when(state?.checkedAt)}</TableCell>
                          <TableCell align="right">
                            {manager && <Button size="small" color="inherit" disabled={busy === a.id} onClick={() => void checkNow(a)}>{busy === a.id ? 'Checking…' : 'Check now'}</Button>}
                          </TableCell>
                        </TableRow>
                      );
                    })}
                  </TableBody>
                </Table>
              </ScrollBox>
            )}
          </Loaded>
        </Stack>
      </Card>
      <Records id="alerts" title="Alert settings" />
    </Stack>
  );
}
