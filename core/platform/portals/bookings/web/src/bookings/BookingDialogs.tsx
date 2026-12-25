/** What the team does with one booking, each in a dialog of its own. */
import { FormDialog, FormMoney, FormPhone, FormSelect, FormText, notifySuccess, rules, useChoices, useSchemaForm, y, type InferType, MoreFields, t } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import type { AnySchema } from '@dashapp/platform-ui';
import { useState } from 'react';
import type { Booking } from '../api.ts';
import { emails, money, send, useDesk, useOptions } from '../common.tsx';
import { FormInvites } from '../FormInvites.tsx';
import { FormSlots } from '../SlotPicker.tsx';
import { usePeople, useTickets } from './NewBooking.tsx';

export type DialogProps = Readonly<{ b: Booking; onClose: () => void; onDone: (b: Booking) => void }>;

/** A form that takes one step of the booking (`POST …/bookings/:id/:step`) and shows the booking after it. */
function useStep<S extends AnySchema, V extends Record<string, unknown>>({ b, onDone, onClose }: DialogProps, step: string, done: string, schema: S, defaultValues: V, body: (v: InferType<S>) => object = (v) => v as object) {
  const { api } = useDesk();
  return useSchemaForm(schema, {
    defaultValues,
    onSubmit: async (values) => {
      onDone(await send<Booking>(step ? 'POST' : 'PUT', api(`bookings/${b.record.id}${step && `/${step}`}`), body(values as InferType<S>)));
      notifySuccess(done);
      onClose();
    },
  });
}

export function CancelBooking(props: DialogProps) {
  const { b, onClose } = props;
  const { boss } = useDesk();
  const reasons = useChoices('bookings', 'cancelReason').offered();
  const schema = y.object({ reason: y.string().default(''), note: rules.text(1000), refund: rules.money().required('Enter 0 to give nothing back.').max(b.kept, `They paid ${money(b.kept)}.`) });
  const form = useStep(props, 'cancel', 'The booking is cancelled.', schema, { reason: '', note: '', refund: String(b.kept) },
    ({ refund, ...rest }) => (refund === b.kept ? rest : { ...rest, refund }));
  return (
    <FormDialog title="Cancel this booking?" description="The visitor gets a message and the place is free again." submitLabel="Cancel booking" busyLabel="Cancelling…" danger form={form} onClose={onClose}>
      <FormSelect name="reason" label="Reason" none="No reason" options={reasons} />
      <FormText name="note" label="What the visitor is told" multiline minRows={2} />
      {b.kept > 0 && <FormMoney name="refund" label="Give back" disabled={!boss} hint={boss ? `They paid ${money(b.kept)}. Their rules give ${money(b.back)} back.` : 'All of it. Owners and admins can choose another amount.'} />}
    </FormDialog>
  );
}

/** Says no to a request, from the booking or from the list of its event. */
export function DeclineRequest({ id, onClose, onDone }: Omit<DialogProps, 'b'> & Readonly<{ id: string }>) {
  const { api } = useDesk();
  const form = useSchemaForm(y.object({ note: rules.text(1000) }), {
    defaultValues: { note: '' },
    onSubmit: async (body) => {
      onDone(await send<Booking>('POST', api(`bookings/${id}/decline`), body));
      notifySuccess('The request is declined.');
      onClose();
    },
  });
  return (
    <FormDialog title="Decline this request?" description="They get a message, the places are free again, and what they paid goes back." submitLabel="Decline" busyLabel="Declining…" danger form={form} onClose={onClose}>
      <FormText name="note" label="What the visitor is told" multiline minRows={2} />
    </FormDialog>
  );
}

/** The money of a UPI payment was found in the bank account. */
export function ConfirmUpi(props: DialogProps) {
  const { b, onClose } = props;
  // Kept, because the answer shows no waiting payment any more.
  const [claim] = useState(() => b.claims.find((c) => c.status === 'waiting')!);
  const schema = y.object({ amount: rules.money().required('Enter an amount.').moreThan(0, 'Enter an amount above 0.') });
  const form = useStep(props, 'upi-confirm', 'The payment is confirmed.', schema, { amount: String(claim.amount) });
  return (
    <FormDialog title="Did the money arrive?" description={`Look for the reference ${claim.reference} in your bank account first. The visitor typed it; it proves nothing by itself.`} submitLabel="It arrived" busyLabel="Confirming…" form={form} onClose={onClose}>
      <FormMoney name="amount" label="Amount that arrived" required />
    </FormDialog>
  );
}

export function RejectUpi(props: DialogProps) {
  const form = useStep(props, 'upi-reject', 'The visitor is told.', y.object({ note: rules.text(500) }), { note: '' });
  return (
    <FormDialog title="Is the payment not there?" description="The visitor gets a message and can give another reference." submitLabel="Not found" busyLabel="Sending…" danger form={form} onClose={props.onClose}>
      <FormText name="note" label="What the visitor is told" multiline minRows={2} />
    </FormDialog>
  );
}

export function MoveBooking(props: DialogProps) {
  const { b, onClose } = props;
  const { api } = useDesk();
  const { service, event, guests, startsAt, endsAt } = b.record.values as { service?: string; event?: string; guests: number; startsAt: string; endsAt: string };
  // It keeps its length, also where visitors choose one.
  const minutes = (Date.parse(endsAt) - Date.parse(startsAt)) / 60_000;
  const events = useOptions('events', { status: 'published' }).filter((e) => e.value !== event);
  const staff = usePeople(service ?? '');
  const schema = event ? y.object({ event: y.string().required('Choose an event.'), ticketType: y.string().default('') }) : y.object({ start: y.string().required('Choose a time.'), with: y.string().default('') });
  const form = useStep(props, 'move', 'The booking is moved.', schema, { start: '', with: '', event: '', ticketType: '' });
  const [person, to] = form.watch(['with', 'event']);
  const tickets = useTickets(to);
  return (
    <FormDialog title="Move this booking" description="The price stays. The visitor gets a message and can then cancel for free." submitLabel="Move" busyLabel="Moving…" maxWidth="md" form={form} onClose={onClose}>
      {event ? (
        <>
          <FormSelect name="event" label="To this event" required options={events} onChange={() => form.setValue('ticketType', '')} />
          {tickets.length > 0 && <FormSelect name="ticketType" label="Ticket" none="The same one, or one with the same price" options={tickets} />}
        </>
      ) : (
        <>
          {staff.length > 0 && <FormSelect name="with" label="With" none="Whoever is free" options={staff} onChange={() => form.setValue('start', '')} />}
          <FormSlots name="start" money={money} path={(from) => api(`services/${service}/slots`, { from, days: 7, guests, with: person, minutes })} />
        </>
      )}
    </FormDialog>
  );
}

/** A member asks whether money may be given back; owners and admins find it in the approvals of Admin. */
export function AskRefund(props: DialogProps) {
  const { b, onClose } = props;
  const schema = y.object({
    amount: rules.money().required('Enter an amount.').moreThan(0, 'Enter an amount above 0.').max(b.kept, `They paid ${money(b.kept)}.`), note: rules.text(1000).required('Say why they should get it back.'),
  });
  const form = useStep(props, 'ask-refund', 'The request is sent.', schema, { amount: String(b.kept), note: '' });
  return (
    <FormDialog title="Ask to give money back" description="Owners and admins decide in the Admin portal. After a yes you can give it back here." submitLabel="Ask" busyLabel="Sending…" form={form} onClose={onClose}>
      <FormMoney name="amount" label="Amount" required />
      <FormText name="note" label="Why" required multiline minRows={2} />
    </FormDialog>
  );
}

/** What came out of the visit. Other portals hear of it. */
export function DecideResult(props: DialogProps) {
  const { b, onClose } = props;
  const results = useChoices('outcomes', 'result').offered();
  const schema = y.object({
    reason: y.string().required('Choose a result.'), note: rules.text(2000).when('reason', { is: 'denied', then: (s) => s.required('Say why.') }),
  });
  const form = useStep(props, 'decide', 'The result is saved.', schema, { reason: b.outcome?.result ?? '', note: b.outcome?.note ?? '' });
  return (
    <FormDialog title="Result of the visit" description="Say yes or no to the person who came. They do not get a message by themselves; write to them under Messages." form={form} onClose={onClose}>
      <FormSelect name="reason" label="Result" required options={results} />
      <FormText name="note" label="Why" multiline minRows={2} hint="Needed for a no." />
    </FormDialog>
  );
}

/** Money that came in, or that is given back. */
export function MoneyDialog({ back, ...props }: DialogProps & { back: boolean }) {
  const { b, onClose } = props;
  const methods = useChoices('payments', 'method');
  const { price, refundDue } = b.record.values as { price: number; refundDue: number };
  const { boss } = useDesk();
  const amount = back ? (boss ? refundDue || b.kept : b.ask!.amount) : Math.max(0, price - b.kept);
  const schema = y.object({ amount: rules.money().required('Enter an amount.').moreThan(0, 'Enter an amount above 0.'), method: y.string().required('Choose how.'), reference: rules.text(200), note: rules.text(500) });
  const form = useStep(props, back ? 'refund' : 'pay', back ? 'The refund is written down.' : 'The payment is written down.', schema, { amount: String(amount), method: methods.initial('cash'), reference: '', note: '' });
  return (
    <FormDialog
      title={back ? 'Give money back' : 'Payment received'} form={form} onClose={onClose}
      description={back ? 'Pay it back first, then write it down here. Finance hears of it.' : 'Finance hears of it, and the visitor gets a message.'}
    >
      <FormMoney name="amount" label="Amount" required />
      <FormSelect name="method" label="How" required options={methods.offered()} />
      <FormText name="reference" label="Reference" hint="Number at the bank or payment provider." />
      <FormText name="note" label="Note" />
    </FormDialog>
  );
}

export function EditBooking(props: DialogProps) {
  const { b, onClose } = props;
  const v = b.record.values as { name: string; phone?: string; teamNote?: string };
  const schema = y.object({
    name: rules.text(200).required('Who is it for?'), phone: rules.phone(), teamNote: rules.text(4000), names: y.array(y.object({ name: rules.text(200) })).required(), link: rules.url(), invites: rules.text(4000),
  });
  const form = useStep(props, '', 'Saved.', schema, { name: v.name, phone: v.phone ?? '', teamNote: v.teamNote ?? '', link: b.link, invites: b.invites.join('\n'), names: b.guests.map((g) => ({ name: g.name })) },
    ({ names, invites, ...rest }) => ({ ...rest, ...(b.invitesMost > 0 && { invites: emails(invites) }), names: names.map((n: { name: string }) => n.name) }));
  return (
    <FormDialog title="Change the booking" form={form} onClose={onClose}>
      <FormText name="name" label="Name" required />
      <FormPhone name="phone" label="Phone" />
      {(b.guests.length > 1 || b.invitesMost > 0) && (
        <MoreFields title={t('Guests')}>
          <Stack spacing={2}>
            {b.guests.length > 1 && b.guests.map((g, i) => <FormText key={g.code} name={`names.${i}.name`} label={`Name on ticket ${i + 1}`} />)}
            {b.invitesMost > 0 && <FormInvites most={b.invitesMost} />}
          </Stack>
        </MoreFields>
      )}
      <MoreFields title={t('Link and team note')}>
        <Stack spacing={2}>
          <FormText name="link" label="Link to join online" type="url" hint="With a new link they get a message." />
          <FormText name="teamNote" label="Note of the team" multiline minRows={2} hint="Visitors never see it." />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
