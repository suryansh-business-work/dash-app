/** Reservations: the coming ones and what became of each, and a new one at a time when a table is free. */
import {
  act, Card, dayOf, Form, FormDate, FormNumber, FormPhone, FormSelect, FormSubmit, FormText, moment, Page, refTitle, Rows, rules, send, Side, useApi, useConfirm, useDesk, useOptions, useRecords, useSchemaForm, y, type PortalRecord,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { Free } from './api.ts';
import { Choice } from './common.tsx';

const many = 'Use 1 to 500.';
export const reserveSchema = y.object({
  branch: y.string().required('Choose the restaurant.'), day: rules.day().required('Choose the day.'), guests: rules.whole(1, 500, many).required(many), startsAt: y.string().required('Choose a time.'),
  name: rules.text(100).required('Enter the name of the guest.'), phone: rules.phone().required('Enter a full phone number.'), email: rules.email(), note: rules.text(500),
});

function NewReservation({ onMade }: Readonly<{ onMade: () => void }>) {
  const { api } = useDesk('reservations');
  const branches = useOptions('branches', 'name', { active: 'true' });
  const form = useSchemaForm(reserveSchema, {
    defaultValues: { branch: '', day: dayOf(new Date()), guests: '2', startsAt: '', name: '', phone: '', email: '', note: '' },
    onSubmit: async ({ day, ...v }) => { if (await act(() => send('POST', api('reservations'), v), `The table is kept on ${day}.`)) onMade(); },
  });
  const [branch, day, guests] = form.watch(['branch', 'day', 'guests']) as string[];
  const free = useApi<Free>(branch && day && Number(guests) > 0 ? api('free', { branch, day, guests: guests! }) : null);
  const times = (free.data?.times ?? []).map((t) => ({ value: t.at, label: t.time }));
  const again = () => form.setValue('startsAt', '');
  return (
    <Card title="New reservation">
      <Form form={form} label="New reservation">
        <Side>
          <FormSelect name="branch" label="Restaurant" required options={branches} onChange={again} />
          <FormDate name="day" label="Day" required />
          <FormNumber name="guests" label="Guests" required />
          <FormSelect name="startsAt" label="Time" required options={times} />
          <FormText name="name" label="Name" required />
          <FormPhone name="phone" label="Phone" required />
          <FormText name="email" label="Email" />
          <FormText name="note" label="Note" />
        </Side>
        {free.data && times.length === 0 && <Alert severity="info">No table is free on this day.</Alert>}
        <FormSubmit>Keep a table</FormSubmit>
      </Form>
    </Card>
  );
}

export function Reservations({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk('reservations');
  const confirm = useConfirm();
  const { items, reload } = useRecords('reservations', 'startsAt');
  const [made, setMade] = useState(0);
  const say = async (r: PortalRecord, status: string, done: string) => { if (await act(() => send('POST', api(`reservations/${r.id}`), { status }), done)) reload(); };
  const cancel = async (r: PortalRecord) => {
    if (await confirm({ title: 'Cancel this reservation?', message: `${String(r.values.name)} gets a message.`, confirmLabel: 'Cancel it', destructive: true })) await say(r, 'cancelled', 'It is cancelled.');
  };
  return (
    <Page title={title} description="Guests also book in the app; the smallest free table is kept for them.">
      <NewReservation key={made} onMade={() => { setMade(made + 1); reload(); }} />
      <Card title="Reservations">
        <Rows
          label="Reservations" empty="No reservations yet." rows={items} id={(r) => r.id}
          columns={[
            { label: 'When', cell: (r) => moment(String(r.values.startsAt)) }, { label: 'Name', cell: (r) => String(r.values.name) }, { label: 'Phone', cell: (r) => String(r.values.phone) },
            { label: 'Guests', cell: (r) => String(r.values.guests) }, { label: 'Table', cell: (r) => refTitle(r, 'table') }, { label: 'Status', cell: (r) => <Choice module="reservations" value={r.values.status} /> },
            {
              label: '', end: true, cell: (r) => (r.values.status === 'booked' ? (
                <Stack direction="row" sx={{ gap: 0.5, justifyContent: 'flex-end' }}>
                  <Button size="small" onClick={() => void say(r, 'seated', 'They are seated.')}>Seated</Button>
                  <Button size="small" color="inherit" onClick={() => void say(r, 'no-show', 'Noted.')}>Did not come</Button>
                  <Button size="small" color="error" onClick={() => void cancel(r)}>Cancel</Button>
                </Stack>
              ) : null),
            },
          ]}
        />
      </Card>
    </Page>
  );
}
