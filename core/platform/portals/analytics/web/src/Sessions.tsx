import { Card, DataTable, KeyValues, request, ScrollBox, SectionHeader, StatusChip, usePortal, useApi, type DataColumn, type TableQuery } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import { useCallback, useRef, useState } from 'react';
import { analyticsApi, type SessionAnswer, type SessionItem, type SessionsAnswer } from './api.ts';
import { ExportButton } from './Exports.tsx';
import { describeEvent, formatDuration, originLabel, personLabel, when } from './format.ts';
import { PeriodBar, usePeriod } from './Period.tsx';
import { Profile } from './Person.tsx';
import { Loaded } from './Shared.tsx';
import { TestCase } from './TestCase.tsx';

const joined = (parts: string[]) => parts.filter(Boolean).join(' · ');

function SessionDialog({ id, onClose, onPerson }: Readonly<{ id: string; onClose: () => void; onPerson: (actor: string) => void }>) {
  const { org } = usePortal();
  const [repeat, setRepeat] = useState(false);
  const state = useApi<SessionAnswer>(analyticsApi(org.slug, `sessions/${encodeURIComponent(id)}`));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="session-title">
      <DialogTitle id="session-title">Session</DialogTitle>
      <DialogContent dividers>
        <Loaded state={state}>
          {(d) => (
            <Stack spacing={2}>
              <KeyValues
                columns={3}
                items={[
                  ['Who', <Button key="who" size="small" color="inherit" sx={{ textTransform: 'none' }} onClick={() => onPerson(d.session.actor)}>{personLabel(d.session.actor)}</Button>],
                  ['Started', when(d.session.startedAt)],
                  ['Time in front', formatDuration(d.session.timeMs)],
                  ['Platform', `${d.session.platform || '—'} ${d.session.appVersion}`.trim()],
                  ['Entry screen', d.session.entryScreen],
                  ['Exit screen', d.session.exitScreen],
                  ['Came from', joined([originLabel('channel', d.session.channel), d.session.source, d.session.campaign])],
                  ['Device', joined([originLabel('device', d.session.deviceType), d.session.os, d.session.browser])],
                  ['Country', originLabel('country', d.session.country)],
                ]}
              />
              <Button size="small" color="inherit" variant="outlined" sx={{ alignSelf: 'flex-start' }} aria-expanded={repeat} onClick={() => setRepeat(!repeat)}>{repeat ? 'Back to the timeline' : 'Make a test case'}</Button>
              {repeat ? <TestCase visit={d} /> : <ScrollBox label="Timeline">
                <Table size="small" aria-label="Timeline">
                  <TableBody>
                    {d.events.map((e, i) => (
                      <TableRow key={`${e.at}-${i}`}>
                        <TableCell sx={{ whiteSpace: 'nowrap' }}>{when(e.at)}</TableCell>
                        <TableCell>{describeEvent(e)}</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>}
            </Stack>
          )}
        </Loaded>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

const PROBLEMS = [
  ['', 'Every visit'],
  ['any', 'Any problem'],
  ['errors', 'Errors'],
  ['frustration', 'Frustration'],
] as const;

const count = (n: number, tone: 'bad' | 'warn') => (n > 0 ? <StatusChip label={String(n)} tone={tone} /> : '0');

const COLUMNS = ([
  { field: 'startedAt', header: 'Started', type: 'datetime', hideable: false },
  { field: 'actor', header: 'Who', value: (s) => personLabel(s.actor) },
  { field: 'channel', header: 'Came from', value: (s) => originLabel('channel', s.channel) },
  { field: 'country', header: 'Country', value: (s) => originLabel('country', s.country) },
  { field: 'platform', header: 'Platform', value: (s) => s.platform || '—' },
  { field: 'timeMs', header: 'Time', type: 'number', render: (s) => formatDuration(s.timeMs) },
  { field: 'screenViews', header: 'Screens', type: 'number' },
  { field: 'errors', header: 'Errors', type: 'number', render: (s) => count(s.errors, 'bad') },
  { field: 'frustrations', header: 'Frustration', type: 'number', render: (s) => count(s.frustrations, 'warn') },
  { field: 'path', header: 'Path', value: (s) => `${s.entryScreen || '—'} → ${s.exitScreen || '—'}` },
] satisfies Array<DataColumn<SessionItem>>).map((c): DataColumn<SessionItem> => ({ ...c, sortable: false, filterable: false }));

/** Sessions: each visit, newest first, with its path through the app; or only the ones where something went wrong. */
export function Sessions({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [problem, setProblem] = useState('');
  const [open, setOpen] = useState<string | null>(null);
  const [person, setPerson] = useState<string | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const fetchRows = useCallback(async (q: TableQuery, signal: AbortSignal) => {
    const page = new URLSearchParams({ page: String(q.page), pageSize: String(q.pageSize), problem });
    const d = await request<SessionsAnswer>(`${analyticsApi(org.slug, 'sessions')}?${query}&${page.toString()}`, { signal });
    return { rows: d.sessions, total: d.total };
  }, [org.slug, query, problem]);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Each visit, newest first. Open one to follow it screen by screen." actions={<PeriodBar value={period} onChange={setPeriod} platforms />} />
      <Card title="Visits" action={<ExportButton what="sessions" query={`${query}&problem=${problem}`} />}>
        <DataTable<SessionItem>
          tableId="analytics-sessions"
          ariaLabel="Sessions"
          columns={COLUMNS}
          fetchRows={fetchRows}
          getRowId={(s) => s.sessionId}
          rowLabel={(s) => `the session started ${when(s.startedAt)}`}
          onRowClick={(s) => setOpen(s.sessionId)}
          searchable={false}
          savedViews={false}
          exportFormats={[]}
          refetchRef={reload}
          emptyText={problem ? 'No visit had this problem.' : 'No sessions in this period.'}
          toolbarActions={(
            <TextField select size="small" label="Show" value={problem} onChange={(e) => setProblem(e.target.value)} sx={{ minWidth: 150 }} slotProps={{ inputLabel: { shrink: true }, select: { displayEmpty: true } }}>
              {PROBLEMS.map(([key, label]) => <MenuItem key={key} value={key}>{label}</MenuItem>)}
            </TextField>
          )}
        />
      </Card>
      {open && <SessionDialog id={open} onClose={() => setOpen(null)} onPerson={(actor) => { setOpen(null); setPerson(actor); }} />}
      {person && <Profile actor={person} onClose={() => setPerson(null)} onDeleted={() => reload.current?.()} />}
    </Stack>
  );
}
