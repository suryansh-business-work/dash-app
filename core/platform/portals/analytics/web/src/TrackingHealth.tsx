import {
  canManage, Card, check, type DataColumn, DataTable, FormDialog, FormText, notifySuccess, request, rules, ScrollBox, SectionHeader, sectionPath, Stat, StatusChip, type Tone,
  useApi, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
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
import { useMemo, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { analyticsApi, type Count, type EventName, type HealthAnswer, type SourceHealth } from './api.ts';
import { when } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { CountList, grid, halves, Loaded } from './Shared.tsx';

const STATES: Record<SourceHealth['state'], [string, Tone]> = {
  ok: ['Sending', 'good'],
  quiet: ['Quiet for a day or more', 'warn'],
  waiting: ['Nothing received yet', 'info'],
  paused: ['Paused', 'neutral'],
};

/** Why an event was answered and not kept, or a batch was turned away. */
const REASONS: Record<string, string> = {
  off: 'Tracking is turned off',
  asked: 'The visitor’s browser asks not to be tracked',
  robot: 'Sent by a robot',
  excluded: 'On your list of what to leave out',
  sampled: 'The visitor is not in the sample',
  unusable: 'Too old, or about nobody',
  paused: 'The source is paused or deleted',
  domain: 'Sent from another website',
  invalid: 'The batch had mistakes',
};

const reason = (key: string) => REASONS[key] ?? key;

const ranked = (counts: Record<string, number>): Count[] => Object.entries(counts).map(([key, count]) => ({ key, count })).sort((a, b) => b.count - a.count);
const total = (counts: Record<string, number>) => Object.values(counts).reduce((sum, n) => sum + n, 0);

function Sources({ sources }: Readonly<{ sources: SourceHealth[] }>) {
  const versions = sources.flatMap((s) => s.versions.map((v) => ({ ...v, source: s })));
  return (
    <>
      <Card title="Sources">
        <ScrollBox label="Sources">
          <Table size="small" aria-label="Sources">
            <TableHead>
              <TableRow><TableCell>Source</TableCell><TableCell>State</TableCell><TableCell>Last event</TableCell><TableCell align="right">Kept</TableCell><TableCell align="right">Left out</TableCell><TableCell align="right">Turned away</TableCell></TableRow>
            </TableHead>
            <TableBody>
              {sources.map((s) => (
                <TableRow key={s.id}>
                  <TableCell>{s.name}<Typography variant="caption" component="div" color="text.secondary">{s.kind}</Typography></TableCell>
                  <TableCell><StatusChip label={STATES[s.state][0]} tone={STATES[s.state][1]} /></TableCell>
                  <TableCell>{when(s.lastAt)}</TableCell>
                  <TableCell align="right">{s.accepted.toLocaleString()}</TableCell>
                  <TableCell align="right">{total(s.left).toLocaleString()}</TableCell>
                  <TableCell align="right">{total(s.refused).toLocaleString()}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      </Card>
      {versions.length > 0 && (
        <Card title="App versions">
          <ScrollBox label="App versions">
            <Table size="small" aria-label="App versions">
              <TableHead>
                <TableRow><TableCell>Source</TableCell><TableCell>Version</TableCell><TableCell align="right">Sessions</TableCell><TableCell align="right">Events</TableCell><TableCell align="right">Errors</TableCell><TableCell>Last seen</TableCell></TableRow>
              </TableHead>
              <TableBody>
                {versions.map((v) => (
                  <TableRow key={`${v.source.id}|${v.version}`}>
                    <TableCell>{v.source.name}</TableCell>
                    <TableCell>{v.version || 'Not given'}</TableCell>
                    <TableCell align="right">{v.sessions.toLocaleString()}</TableCell>
                    <TableCell align="right">{v.events.toLocaleString()}</TableCell>
                    <TableCell align="right">{v.errors.toLocaleString()}</TableCell>
                    <TableCell>{when(v.lastAt)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        </Card>
      )}
    </>
  );
}

const descriptionSchema = y.object({ description: rules.text(300) });

function DescribeDialog({ event, onClose, onSaved }: Readonly<{ event: EventName; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(descriptionSchema, {
    defaultValues: { description: event.description },
    onSubmit: async (body) => {
      await request(analyticsApi(org.slug, `event-names/${encodeURIComponent(event.name)}`), { method: 'PUT', body });
      notifySuccess('Description saved.');
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog title={`What ${event.name} means`} form={form} onClose={onClose}>
      <FormText name="description" label="Description" hint="When it is sent and what it counts, for everybody who reads the figures." autoFocus multiline minRows={2} />
    </FormDialog>
  );
}

/** Every event name ever received, with what it means: the list to check before sending a new one. */
function EventNames() {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const state = useApi<{ names: EventName[] }>(analyticsApi(org.slug, 'event-names'));
  const [editing, setEditing] = useState<EventName | null>(null);
  const columns = useMemo<Array<DataColumn<EventName>>>(() => [
    { field: 'name', header: 'Event', hideable: false },
    { field: 'description', header: 'Meaning', value: (e) => e.description || '—' },
    { field: 'count', header: 'Last 30 days', type: 'number' },
    { field: 'firstAt', header: 'First seen', type: 'datetime' },
    { field: 'lastAt', header: 'Last seen', type: 'datetime' },
    {
      field: 'use',
      header: 'Use',
      filterable: false,
      value: (e) => [e.goal && 'Goal', e.excluded && 'Left out'].filter(Boolean).join(', '),
    },
    ...(manager ? [{ field: 'edit', header: '', type: 'actions' as const, render: (e: EventName) => <Button size="small" color="inherit" aria-label={`Describe ${e.name}`} onClick={() => setEditing(e)}>Describe</Button> }] : []),
  ], [manager]);
  return (
    <Card title="Event names">
      <Loaded state={state}>
        {(d) => (
          <DataTable<EventName>
            tableId="analytics-event-register"
            ariaLabel="Event names"
            columns={columns}
            rows={d.names}
            getRowId={(e) => e.name}
            defaultSort={{ field: 'name', dir: 'asc' }}
            searchPlaceholder="Find an event"
            savedViews={false}
            emptyText="No events received yet."
          />
        )}
      </Loaded>
      {editing && <DescribeDialog event={editing} onClose={() => setEditing(null)} onSaved={state.reload} />}
    </Card>
  );
}

/** Tracking health: whether each source still sends, what was kept, left out and turned away, and every event name. */
export function TrackingHealth({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const state = useApi<HealthAnswer>(`${analyticsApi(org.slug, 'tracking-health')}?${query}`);
  const setup = <Link component={RouterLink} to={sectionPath(org.slug, 'tracking')}>Tracking setup</Link>;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Whether your apps and websites still send, and what became of it." actions={<PeriodBar value={period} onChange={setPeriod} />} />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            {!d.collecting && <Alert severity="warning">Tracking is turned off: nothing new is kept. Turn it on in {setup}.</Alert>}
            {d.sources.length === 0 && <Alert severity="info">No sources yet. Add one in {setup}.</Alert>}
            {d.measured ? (
              <>
                <Box sx={grid}>
                  <Stat label="Kept" value={d.total.accepted.toLocaleString()} hint="Events" />
                  <Stat label="Left out" value={total(d.total.left).toLocaleString()} hint="Events not kept by your settings or by rule" />
                  <Stat label="Turned away" value={total(d.total.refused).toLocaleString()} hint="Batches refused" />
                  <Stat label="Sent twice" value={d.total.duplicates.toLocaleString()} hint="Events counted once" />
                </Box>
                <PageChart title="Events a day" labels={d.days} series={[{ key: 'kept', label: 'Kept', data: d.accepted }, { key: 'left', label: 'Left out', data: d.left }, { key: 'refused', label: 'Batches turned away', data: d.refused }]} />
                <Box sx={halves}>
                  <CountList title="Why events were left out" counts={ranked(d.total.left)} empty="Nothing was left out." label={reason} />
                  <CountList title="Why batches were turned away" counts={ranked(d.total.refused)} empty="Nothing was turned away." label={reason} />
                </Box>
              </>
            ) : (
              <Typography variant="body2" color="text.secondary">No data yet: nothing was received in this period.</Typography>
            )}
            {d.sources.length > 0 && <Sources sources={d.sources} />}
          </Stack>
        )}
      </Loaded>
      <EventNames />
    </Stack>
  );
}
