/** Dispatch: deliveries that wait or are on their way, those closed in the last twelve hours, and who rides. */
import { Card, formatMoney, Loaded, moment, Page, Rows, Side, Stat, StatusChip, useApi, useDesk, usePolling, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import type { Board } from './api.ts';
import { Choice, num, text } from './common.tsx';
import { JobView } from './JobView.tsx';
import { NewJob } from './NewJob.tsx';

function Table({ label, empty, rows, onOpen }: Readonly<{ label: string; empty: string; rows: PortalRecord[]; onOpen: (j: PortalRecord) => void }>) {
  return (
    <Rows
      label={label} empty={empty} rows={rows} id={(j) => j.id} onOpen={onOpen}
      columns={[
        { label: 'Number', cell: (j) => text(j, 'number') }, { label: 'Since', cell: (j) => moment(j.createdAt) }, { label: 'For', cell: (j) => [text(j, 'customerName'), text(j, 'reference')].filter(Boolean).join(', ') },
        { label: 'Rider', cell: (j) => text(j, 'riderName') }, { label: 'Stops', cell: (j) => `${num(j, 'stopsDone')} of ${num(j, 'stops')}` },
        { label: 'Status', cell: (j) => <Stack direction="row" spacing={0.5}><Choice value={j.values.status} />{j.values.late === true && <StatusChip label="Late" tone="bad" />}</Stack> },
        { label: 'Distance', cell: (j) => `${num(j, 'km')} km`, end: true }, { label: 'To collect', cell: (j) => formatMoney(num(j, 'cod')), end: true },
      ]}
    />
  );
}

function List({ title }: Readonly<{ title: string }>) {
  const { api, go, open } = useDesk('jobs');
  const state = useApi<Board>(api('board'));
  usePolling(state.reload, { intervalMs: 10_000 });
  const see = (j: PortalRecord) => go(`/${j.id}`);
  return (
    <Page title={title} description="Deliveries of your restaurants, of apps you connected and of your team come here." actions={<Button variant="contained" onClick={() => go('/new')}>New delivery</Button>}>
      <Loaded state={state}>
        {(b) => (
          <>
            <Side columns={3}>
              <Stat label="Without a rider" value={b.live.filter((j) => ['new', 'offered'].includes(text(j, 'status'))).length} />
              <Stat label="On the way" value={b.live.filter((j) => j.values.status === 'picked-up').length} />
              <Stat label="Riders on duty" value={b.riders.filter((r) => r.duty === 'on').length} />
            </Side>
            <Card title="Under way"><Table label="Under way" empty="No deliveries now." rows={b.live} onOpen={see} /></Card>
            <Card title="Riders">
              <Rows
                label="Riders" empty="No riders yet. Add them under Riders, with the email they sign in with." rows={b.riders} id={(r) => r.id} onOpen={(r) => open('settlements', `?rider=${r.id}`)}
                columns={[
                  { label: 'Name', cell: (r) => r.name }, { label: 'Vehicle', cell: (r) => <Choice module="riders" field="vehicle" value={r.vehicle} /> }, { label: 'Duty', cell: (r) => <Choice module="riders" field="duty" value={r.duty} /> },
                  { label: 'Seen', cell: (r) => (r.seenAt ? moment(r.seenAt) : '') }, { label: 'Jobs now', cell: (r) => r.jobs, end: true }, { label: 'Cash held', cell: (r) => formatMoney(r.cash), end: true },
                ]}
              />
            </Card>
            <Card title="Closed lately"><Table label="Closed lately" empty="Nothing closed yet." rows={b.done} onOpen={see} /></Card>
          </>
        )}
      </Loaded>
    </Page>
  );
}

export function Jobs({ title }: Readonly<{ title: string }>) {
  const { parts: [id] } = useDesk('jobs');
  if (id === 'new') return <NewJob />;
  return id ? <JobView key={id} id={id} /> : <List title={title} />;
}
