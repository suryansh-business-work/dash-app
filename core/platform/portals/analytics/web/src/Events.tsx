import { Card, DataTable, SectionHeader, StatusChip, usePortal, useApi, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type EventRow, type EventsAnswer } from './api.ts';
import { Explorer } from './Explorer.tsx';
import { formatFigure } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { PeriodBar, usePeriod } from './Period.tsx';
import { Loaded, Truncated } from './Shared.tsx';

/** Under this share of the period's people (%), an event is marked as rarely used. */
const RARE = 5;

const COLUMNS: Array<DataColumn<EventRow>> = [
  { field: 'name', header: 'Event', hideable: false },
  { field: 'count', header: 'Count', type: 'number' },
  { field: 'people', header: 'People', type: 'number' },
  {
    field: 'adoption',
    header: 'Used by',
    type: 'number',
    render: (e) => (
      <>
        {formatFigure(e.adoption, 'percent')}
        {e.adoption !== null && e.adoption < RARE && <> <StatusChip label="Rarely used" tone="warn" /></>}
      </>
    ),
  },
  { field: 'lastAt', header: 'Last sent', type: 'datetime' },
];

/** Events: every event name the apps sent, how often and by how many people; one name's trend; and every single event. */
export function Events({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [selected, setSelected] = useState('');
  const name = selected ? `&name=${encodeURIComponent(selected)}` : '';
  const state = useApi<EventsAnswer>(`${analyticsApi(org.slug, 'events')}?${query}${name}`);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Every event your apps send, by name. “Used by” is the share of the period’s people who did it." actions={<PeriodBar value={period} onChange={setPeriod} platforms />} />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <Card title="Event names">
              <DataTable<EventRow>
                tableId="analytics-event-names"
                ariaLabel="Event names"
                columns={COLUMNS}
                rows={d.events}
                getRowId={(e) => e.name}
                onRowClick={(e) => setSelected(e.name)}
                defaultSort={{ field: 'count', dir: 'desc' }}
                defaultPageSize={10}
                searchPlaceholder="Find an event"
                savedViews={false}
                emptyText="No events in this period."
              />
            </Card>
            {d.series ? (
              <>
                <PageChart
                  title={selected}
                  description="Sends and the people who sent them"
                  labels={d.series.buckets}
                  series={[{ key: 'count', label: 'Sends', data: d.series.counts }, { key: 'people', label: 'People', data: d.series.people }]}
                />
                <Button size="small" color="inherit" variant="outlined" onClick={() => setSelected('')} sx={{ alignSelf: 'flex-start' }}>Show every event</Button>
              </>
            ) : (
              <Typography variant="body2" color="text.secondary">Open an event to see its trend.</Typography>
            )}
          </Stack>
        )}
      </Loaded>
      <Explorer query={query} name={selected} />
    </Stack>
  );
}
