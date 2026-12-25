/** Where everybody is: riders on duty, and the stops still to come. */
import { Card, Empty, Loaded, Page, Rows, moment, useApi, useDesk, usePolling } from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';
import type { LiveMap as Map } from './api.ts';
import { Plan, type Point } from './Plan.tsx';

export const points = (m: Map): Point[] => [
  ...m.stops.map((s): Point => ({ id: s.id, label: s.name, kind: s.kind === 'pickup' ? 'pickup' : 'drop', lat: s.lat, lng: s.lng })),
  ...m.riders.map((r): Point => ({ id: r.id, label: r.name, kind: 'rider', lat: r.lat!, lng: r.lng! })),
];

export function LiveMap({ title }: Readonly<{ title: string }>) {
  const { api, open } = useDesk('map');
  const state = useApi<Map>(api('map'));
  usePolling(state.reload, { intervalMs: 10_000 });
  return (
    <Page title={title} description="Riders are circles, stops are squares. Press one to see it on Google Maps.">
      <Loaded state={state}>
        {(m) => {
          const all = points(m);
          if (all.length === 0) return <Empty>Nobody is on duty, and no stop with a place is open.</Empty>;
          return (
            <>
              <Card><Plan label="Map" points={all} /></Card>
              <Card title="Riders on duty">
                <Rows
                  label="Riders on duty" empty="Nobody is on duty." rows={m.riders} id={(r) => r.id}
                  columns={[{ label: 'Name', cell: (r) => r.name }, { label: 'Phone', cell: (r) => r.phone }, { label: 'Seen', cell: (r) => moment(r.seenAt) }, { label: 'Jobs now', cell: (r) => r.jobs, end: true }]}
                />
              </Card>
              {m.stops.length > 0 && (
                <Card title="Stops to come">
                  <Rows label="Stops to come" empty="" rows={m.stops} id={(s) => s.id} onOpen={(s) => open('jobs', `/${s.job}`)} columns={[{ label: 'Where', cell: (s) => <Typography variant="body2">{s.name}</Typography> }, { label: 'What', cell: (s) => (s.kind === 'pickup' ? 'Pick up' : 'Deliver') }]} />
                </Card>
              )}
            </>
          );
        }}
      </Loaded>
    </Page>
  );
}
