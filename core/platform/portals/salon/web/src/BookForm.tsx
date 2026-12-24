/** A new appointment: who comes, what is done and by whom, and one of the times when all of it fits; or a walk-in, now. */
import {
  act, Card, errorMessage, Form, FormDate, FormPhone, FormRadio, FormRecordInput, FormRows, FormSelect, FormSubmit, FormSwitch, FormText, formatMoney, rules, send, Side, useDebounced, useDesk, useFormScope,
  useOptions, useSchemaForm, y, type Field,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import type { AppointmentPage, Slots } from './api.ts';
import { clock } from './common.tsx';

const WHO = [{ value: 'known', label: 'A client we know' }, { value: 'new', label: 'A new client' }];
export const CLIENT: Field = { key: 'client', label: 'Client', type: 'ref', module: 'clients', required: true, help: 'Type a name or a phone number.' };

type Wish = { service: string; staff: string; together: boolean };
const newWish = (): Wish => ({ service: '', staff: '', together: false });

export const bookSchema = y.object({
  who: y.string().required(),
  client: y.string().default('').when('who', { is: 'known', then: (s) => s.required('Find the client, or add a new one.') }),
  name: rules.text(200).when('who', { is: 'new', then: (s) => s.required('Write the client’s name.') }),
  phone: rules.phone().when('who', { is: 'new', then: (s) => s.required('A phone number finds them next time.') }),
  email: rules.email(),
  branch: y.string().required('Choose the branch.'),
  services: y.array(y.object({ service: y.string().required('Choose a service.'), staff: y.string().default(''), together: y.boolean().default(false) })).min(1, 'Add a service.').required(),
  walkIn: y.boolean().required(),
  day: rules.day().when('walkIn', { is: false, then: (s) => s.required('Choose the day.') }),
  startsAt: y.string().default('').when('walkIn', { is: false, then: (s) => s.required('Choose a time.') }),
  notes: rules.text(2000),
});

/** The free times for what is chosen, asked again whenever it changes. */
function useSlots(wish: object | null) {
  const { api } = useDesk('diary');
  const body = useDebounced(wish ? JSON.stringify(wish) : '', 300);
  const [answer, setAnswer] = useState<{ body: string; slots?: Slots; problem?: string } | null>(null);
  useEffect(() => {
    if (!body) return undefined;
    let current = true;
    const tell = (next: { slots?: Slots; problem?: string }) => { if (current) setAnswer({ body, ...next }); };
    send<Slots>('POST', api('slots'), JSON.parse(body)).then((slots) => tell({ slots }), (error: unknown) => tell({ problem: errorMessage(error) }));
    return () => { current = false; };
  }, [body]);
  return body && answer?.body === body ? answer : null;
}

function Times({ wish }: Readonly<{ wish: object | null }>) {
  const form = useFormScope();
  const answer = useSlots(wish);
  const chosen = form.watch('startsAt') as string;
  if (!answer) return <Typography variant="body2" color="text.secondary">Choose the branch, the day and the services to see the free times.</Typography>;
  if (!answer.slots) return <Alert severity="warning">{answer.problem}</Alert>;
  const { times } = answer.slots;
  const slot = times.find((t) => t.startsAt === chosen);
  return (
    <Stack spacing={1.5}>
      {times.length === 0 && <Alert severity="info">Nothing is free on this day. Try another day or anyone who is free.</Alert>}
      <Stack direction="row" role="group" aria-label="Free times" sx={{ gap: 1, flexWrap: 'wrap' }}>
        {times.map((t) => (
          <Button key={t.startsAt} size="small" variant={t === slot ? 'contained' : 'outlined'} color={t === slot ? 'primary' : 'inherit'} aria-pressed={t === slot} onClick={() => form.setValue('startsAt', t.startsAt, { shouldValidate: true })}>
            {clock(t.startsAt)}
          </Button>
        ))}
      </Stack>
      {slot && <Typography role="status">{clock(slot.startsAt)} to {clock(slot.endsAt)} with {slot.staff.join(', ')}: {formatMoney(slot.total)}</Typography>}
    </Stack>
  );
}

export function BookForm({ branch, day, onDone }: Readonly<{ branch: string; day: string; onDone: (id: string) => void }>) {
  const { api } = useDesk('diary');
  const branches = useOptions('branches');
  const services = useOptions('services', 'name', { active: 'true' });
  const form = useSchemaForm(bookSchema, {
    defaultValues: { who: 'known', client: '', name: '', phone: '', email: '', branch, services: [newWish()], walkIn: false, day, startsAt: '', notes: '' },
    onSubmit: async (v) => {
      const who = v.who === 'known' ? { client: v.client } : { newClient: { name: v.name, phone: v.phone, email: v.email } };
      const body = { ...who, branch: v.branch, services: v.services, walkIn: v.walkIn, startsAt: v.walkIn ? '' : v.startsAt, notes: v.notes };
      await act(async () => onDone((await send<AppointmentPage>('POST', api('appointments'), body)).appointment.id), 'The appointment is booked.');
    },
  });
  const v = form.watch() as { who: string; branch: string; day: string; walkIn: boolean; services: Wish[] };
  const staff = useOptions('staff', 'name', { active: 'true', branch: v.branch });
  const wish = !v.walkIn && v.branch && v.day && v.services.every((s) => s.service) ? { branch: v.branch, day: v.day, services: v.services } : null;
  return (
    <Form form={form} label="New appointment">
      <Card title="Client">
        <Stack spacing={2}>
          <FormRadio name="who" label="Who comes" options={WHO} row />
          {v.who === 'known' ? <FormRecordInput field={CLIENT} /> : (
            <Side columns={3}>
              <FormText name="name" label="Name" required />
              <FormPhone name="phone" label="Phone" required />
              <FormText name="email" label="Email" type="email" />
            </Side>
          )}
        </Stack>
      </Card>
      <Card title="Services">
        <Stack spacing={2}>
          <FormSelect name="branch" label="Branch" required options={branches} />
          <FormRows<Wish> name="services" label="Service" min={1} max={12} addLabel="Add a service" newRow={newWish}>
            {(nameOf, index) => (
              <Side>
                <FormSelect name={nameOf('service')} label="Service" required options={services} />
                <FormSelect name={nameOf('staff')} label="Team member" none="Anyone who is free" options={staff} />
                {index > 0 && <FormSwitch name={nameOf('together')} label="At the same time as the service before" />}
              </Side>
            )}
          </FormRows>
        </Stack>
      </Card>
      <Card title="When">
        <Stack spacing={2}>
          <FormSwitch name="walkIn" label="Walk-in: the client is here now" />
          {!v.walkIn && <FormDate name="day" label="Day" required />}
          {!v.walkIn && <Times wish={wish} />}
          <FormText name="notes" label="Notes" multiline minRows={2} />
        </Stack>
      </Card>
      <Box><FormSubmit busyLabel="Booking…">Book</FormSubmit></Box>
    </Form>
  );
}
