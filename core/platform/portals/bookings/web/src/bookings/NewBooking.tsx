/** Booking for somebody who called or stands at the desk. */
import {
  ApiError, Card, Form, FormNumber, FormPhone, FormRadio, FormSelect, FormSubmit, FormText, notifySuccess, rules, useApi, useConfirm, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import type { Booking, Crew, EventPage, Quote } from '../api.ts';
import { emails, free, length, lengthOptions, money, Page, send, Side, useDesk, useOptions } from '../common.tsx';
import { FormInvites } from '../FormInvites.tsx';
import { Price, useQuote } from '../quote.tsx';
import { FormSlots } from '../SlotPicker.tsx';

const needed = (of: string, why: string) => y.string().default('').when('kind', ([kind], s) => (kind === of ? s.required(why) : s));
export const newBookingSchema = y.object({
  kind: y.string().required(),
  service: needed('service', 'Choose a service.'),
  start: needed('service', 'Choose a time.'),
  event: needed('event', 'Choose an event.'),
  ticketType: y.string().default(''),
  minutes: y.string().default(''),
  with: y.string().default(''),
  guests: rules.whole(1, 100),
  name: rules.text(200).required('Who is it for?'),
  email: rules.email().required('The confirmation goes to this address.'),
  phone: rules.phone(),
  note: rules.text(2000),
  coupon: rules.text(40),
  invites: rules.text(4000),
});

/** The people of a service somebody may ask for. */
export function usePeople(service: string) {
  const { api } = useDesk();
  const crew = useApi<Crew>(service ? api(`services/${service}/crew`) : null);
  const all = useOptions('resources', { kind: 'person', active: 'true' });
  return service ? all.filter((p) => crew.data?.people.includes(p.value)) : [];
}

/** The kinds of ticket of an event; the team may also give away those that are not on sale. */
export function useTickets(event: string) {
  const { api } = useDesk();
  const { data } = useApi<EventPage>(event ? api(`events/${event}`) : null);
  return (event && data ? data.plan.types : []).map((t) => ({ value: t.id, label: `${t.name}, ${free(t.price)}` }));
}

/** Minutes to choose from, for a service that is booked by the hour. */
function useLengths(service: string) {
  const { api } = useDesk();
  const { data } = useApi<{ lengths: number[] }>(service ? api(`services/${service}/lengths`) : null);
  return (service && data?.lengths) || [];
}

export function NewBooking() {
  const { api, go } = useDesk();
  const confirm = useConfirm();
  const services = useOptions('services', { active: 'true' });
  const events = useOptions('events', { status: 'published' });
  const book = (wish: object, overlapOk = false) => send<Booking>('POST', api('book'), { ...wish, overlapOk });
  const form = useSchemaForm(newBookingSchema, {
    defaultValues: { kind: 'service', service: '', start: '', event: '', ticketType: '', minutes: '', with: '', guests: '1', name: '', email: '', phone: '', note: '', coupon: '', invites: '' },
    onSubmit: async ({ kind, service, start, event, ticketType: ticket, minutes: long, with: person, invites, ...rest }) => {
      const who = { ...rest, invites: emails(invites) };
      const wish = kind === 'event' ? { event, ticketType: ticket, ...who } : { service, start, minutes: Number(long), with: person, ...who };
      let made: Booking;
      try {
        made = await book(wish);
      } catch (error) {
        const clash = error instanceof ApiError && (error.body as { overlap?: { what: string } } | null)?.overlap;
        if (!clash || !await confirm({ title: 'Book all the same?', message: `They have ${clash.what} at that time.`, confirmLabel: 'Book' })) throw error;
        made = await book(wish, true);
      }
      notifySuccess(`${made.record.values.number as string} is booked. They get a message.`);
      go(`/${made.record.id}`);
    },
  });
  const { kind, service, event, ticketType, start, minutes, guests, with: person, coupon } = form.watch();
  const staff = usePeople(kind === 'service' ? service : '');
  const tickets = useTickets(kind === 'event' ? event : '');
  const lengths = useLengths(kind === 'service' ? service : '');
  const of = kind === 'event' ? event && (tickets.length === 0 || ticketType) && { event, ticketType } : service && start && { service, start, minutes: Number(minutes), with: person };
  const answer = useQuote((wish) => send<Quote>('POST', api('quote'), wish), of && Number(guests) >= 1 ? { ...of, guests: Number(guests), coupon } : null);
  const again = () => form.setValue('start', '');
  return (
    <Page title="New booking" description="It is confirmed at once, and they get a message with a link to change it." actions={<Button color="inherit" onClick={() => go('')}>Back to the list</Button>}>
      <Form form={form} label="New booking">
        <Card title="What">
          <Stack spacing={2}>
            <FormRadio name="kind" label="What do they book?" row options={[{ value: 'service', label: 'A service' }, { value: 'event', label: 'A place at an event' }]} />
            <Side columns={3}>
              {kind === 'event'
                ? <FormSelect name="event" label="Event" required options={events} onChange={() => form.setValue('ticketType', '')} />
                : <FormSelect name="service" label="Service" required options={services} onChange={() => { again(); form.setValue('with', ''); form.setValue('minutes', ''); }} />}
              {tickets.length > 0 && <FormSelect name="ticketType" label="Ticket" required options={tickets} />}
              {lengths.length > 0 && <FormSelect name="minutes" label="How long" none={length(lengths[0]!)} options={lengthOptions(lengths.slice(1))} onChange={again} />}
              <FormNumber name="guests" label="How many people" required onChange={again} />
              {staff.length > 0 && <FormSelect name="with" label="With" none="Whoever is free" options={staff} onChange={again} />}
            </Side>
            {kind === 'service' && service && (
              <FormSlots
                key={service} name="start" details money={money}
                path={(from) => api(`services/${service}/slots`, { from, days: 7, guests: Math.max(1, Number(guests) || 1), with: person, minutes })}
              />
            )}
          </Stack>
        </Card>
        <Card title="Who">
          <Stack spacing={2}>
            <Side>
              <FormText name="name" label="Name" required autoComplete="off" />
              <FormText name="email" label="Email" required type="email" autoComplete="off" />
              <FormPhone name="phone" label="Phone" />
              <FormText name="coupon" label="Coupon" hint={answer?.coupon} />
            </Side>
            <FormText name="note" label="Note" multiline minRows={2} hint="The visitor can read it." />
            <FormInvites />
            <Price answer={answer} money={money} />
          </Stack>
        </Card>
        <div><FormSubmit busyLabel="Booking…">Book</FormSubmit></div>
      </Form>
    </Page>
  );
}
