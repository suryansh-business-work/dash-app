/** Pickups and deliveries: plan a branch's day among its riders, see each trip's stops in order, send it off or cancel it. */
import {
  Card, Form, FormCheckboxes, FormDate, FormSelect, FormSubmit, KeyValues, notifySuccess, rules, StatusChip, useApi, useConfirm, useSchemaForm, y, type InferType,
} from '@dashapp/platform-ui';
import ArrowBack from '@mui/icons-material/ArrowBack';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { Planned, TripPage } from '../api.ts';
import { attempt, Choice, Loaded, money, Page, Rows, send, Side, today, useDesk, useOptions, useRecords } from '../common.tsx';

const STOP = { open: ['To do', 'info'], done: ['Done', 'good'], failed: ['Failed', 'bad'] } as const;

export const planSchema = y.object({
  branch: y.string().required('Choose the branch.'),
  date: rules.day().required('Choose the day.'),
  riders: y.array(y.string().required()).default([]),
});

function Trips({ branch, date }: Readonly<{ branch: string; date: string }>) {
  const { go } = useDesk('dispatch');
  const trips = useRecords('trips', { branch, date });
  return (
    <Rows
      label="Trips" empty="No trips for this day yet." rows={trips.items} id={(t) => t.id} onOpen={(t) => go(`/${t.id}`)}
      columns={[
        { label: 'Rider', cell: (t) => String(t.values.rider) },
        { label: 'Status', cell: (t) => <Choice module="trips" field="status" value={t.values.status} /> },
        { label: 'Stops', cell: (t) => `${String(t.values.doneStops)} of ${String(t.values.stops)} done` },
        { label: 'Distance', cell: (t) => `${String(t.values.km)} km, ${String(t.values.minutes)} min`, end: true },
      ]}
    />
  );
}

function PlanDay() {
  const { api } = useDesk('dispatch');
  const branches = useOptions('branches');
  const riders = useRecords('staff', { role: 'rider', active: 'true' }).items.map((r) => ({ value: String(r.values.email), label: String(r.values.name) }));
  const [planned, setPlanned] = useState<Planned | null>(null);
  const [tick, setTick] = useState(0);
  const form = useSchemaForm(planSchema, {
    defaultValues: { branch: '', date: today(), riders: [] as string[] },
    onSubmit: async (v: InferType<typeof planSchema>) => {
      const answer = await send<Planned>('POST', api('trips/plan'), v);
      setPlanned(answer);
      setTick(tick + 1);
      notifySuccess(answer.trips.length === 1 ? '1 trip planned.' : `${answer.trips.length} trips planned.`);
    },
  });
  const [branch, date] = form.watch(['branch', 'date']);
  return (
    <Side>
      <Card title="Plan a day">
        <Form form={form} label="Plan a day">
          <FormSelect name="branch" label="Branch" required options={branches} />
          <FormDate name="date" label="Day" required />
          <FormCheckboxes name="riders" label="Riders" options={riders} hint="Leave all empty for every rider of the branch on duty." />
          {planned && planned.unplaced.length > 0 && (
            <Alert severity="warning">Not planned: {planned.unplaced.map((u) => `${u.number} (${u.why})`).join(', ')}.</Alert>
          )}
          <FormSubmit busyLabel="Planning…">Plan</FormSubmit>
        </Form>
      </Card>
      <Card title="Trips of the day">{branch ? <Trips key={`${branch}${date}${tick}`} branch={branch} date={date} /> : 'Choose a branch to see its trips.'}</Card>
    </Side>
  );
}

function Trip({ page, reload }: Readonly<{ page: TripPage; reload: () => void }>) {
  const { api, go } = useDesk('dispatch');
  const confirm = useConfirm();
  const t = page.trip;
  const planned = t.values.status === 'planned';
  const start = () => void attempt(() => send('POST', api(`trips/${t.id}/start`)), 'The trip has set off.').then((ok) => ok && reload());
  const cancel = async () => {
    if (!await confirm({ title: 'Cancel this trip?', message: 'Its orders can be planned again.', confirmLabel: 'Cancel the trip', destructive: true })) return;
    if (await attempt(() => send('POST', api(`trips/${t.id}/cancel`)), 'The trip is cancelled.')) reload();
  };
  return (
    <Page title={String(t.values.label)} actions={<Button color="inherit" startIcon={<ArrowBack />} onClick={() => go('')}>All trips</Button>}>
      {planned && (
        <Stack direction="row" sx={{ gap: 1 }}>
          <Button variant="contained" color="inherit" onClick={start}>Set off</Button>
          <Button variant="outlined" color="error" onClick={() => void cancel()}>Cancel the trip</Button>
        </Stack>
      )}
      <Card title="Trip">
        <KeyValues items={[
          ['Rider', String(t.values.rider)], ['Status', <Choice key="s" module="trips" field="status" value={t.values.status} />], ['Day', String(t.values.date)],
          ['Distance', `${String(t.values.km)} km`], ['Time', `${String(t.values.minutes)} minutes`], ['Route', String(t.values.route ?? '')],
        ]} />
      </Card>
      <Card title="Stops">
        <Rows
          label="Stops" empty="No stops." rows={page.stops} id={(s) => s.id}
          columns={[
            { label: '#', cell: (s) => s.seq + 1 },
            { label: 'What', cell: (s) => (s.kind === 'pickup' ? 'Pickup' : 'Delivery') },
            { label: 'Order', cell: (s) => s.number },
            { label: 'Customer', cell: (s) => [s.name, s.phone].filter(Boolean).join(', ') },
            { label: 'Address', cell: (s) => s.address },
            { label: 'To collect', cell: (s) => money(s.due), end: true },
            { label: 'Status', cell: (s) => <StatusChip label={STOP[s.status as keyof typeof STOP][0]} tone={STOP[s.status as keyof typeof STOP][1]} /> },
          ]}
        />
      </Card>
    </Page>
  );
}

function TripView({ id }: Readonly<{ id: string }>) {
  const { api } = useDesk('dispatch');
  const state = useApi<TripPage>(api(`trips/${id}`));
  return <Loaded state={state}>{(page) => <Trip page={page} reload={state.reload} />}</Loaded>;
}

export function Dispatch({ title }: Readonly<{ title: string }>) {
  const { parts } = useDesk('dispatch');
  if (parts[0]) return <TripView id={parts[0]} />;
  return <Page title={title} description="Booked pickups and ready home deliveries of a day, shared among the riders and put in the shortest order."><PlanDay /></Page>;
}
