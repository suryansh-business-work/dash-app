/** Collections: what is due and overdue by age, escrow per project, the biggest defaulters and the latest money in. */
import { Card, FormDialog, FormSelect, Stat, useApi, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { Collections as Facts } from './api.ts';
import { act, Choice, Line, Lines, Loaded, money, Page, send, Side, useDesk, useOptions, useProject } from './common.tsx';
import { MoneyFields, moneyDefaults, moneySchema } from './money.tsx';

export const receiveSchema = moneySchema.shape({
  to: y.string().oneOf(['booking', 'lease']).default('booking'),
  booking: y.string().default('').when('to', { is: 'booking', then: (s) => s.required('Choose the booking.') }),
  lease: y.string().default('').when('to', { is: 'lease', then: (s) => s.required('Choose the lease.') }),
});

function Receive({ onClose, done }: Readonly<{ onClose: () => void; done: () => void }>) {
  const desk = useDesk('collections');
  const bookings = useOptions('bookings', 'number');
  const leases = useOptions('leases', 'tenant');
  const form = useSchemaForm(receiveSchema, {
    defaultValues: { ...moneyDefaults(), to: 'booking', booking: '', lease: '' },
    onSubmit: async ({ to, booking, lease, ...v }: InferType<typeof receiveSchema>) => {
      await send('POST', desk.api('receipts'), to === 'booking' ? { ...v, booking } : { ...v, lease });
      done();
      onClose();
    },
  });
  const to = form.watch('to');
  return (
    <FormDialog form={form} title="Record money received" submitLabel="Record" onClose={onClose} maxWidth="md">
      <Side>
        <FormSelect name="to" label="For" options={[{ value: 'booking', label: 'A booking' }, { value: 'lease', label: 'Rent of a lease' }]} />
        {to === 'booking' ? <FormSelect name="booking" label="Booking" options={bookings} required /> : <FormSelect name="lease" label="Lease" options={leases} required />}
      </Side>
      <MoneyFields />
    </FormDialog>
  );
}

function Board({ d }: Readonly<{ d: Facts }>) {
  const desk = useDesk('collections');
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))' }}>
        <Stat label="Due now" value={money(d.dueNow)} />
        <Stat label="Overdue" value={money(d.overdue)} />
        <Stat label="Due in 30 days" value={money(d.next30)} />
        <Stat label="Received this month" value={money(d.collectedThisMonth)} />
        <Stat label="Ready to demand" value={d.toDemand} hint="Letters the clock sends" />
      </Box>
      <Side>
        <Lines title="Overdue by age" empty="Nothing is overdue.">
          {d.buckets.filter((b) => b.amount > 0).map((b) => <Line key={b.days} main={`${b.days} days`} end={money(b.amount)} />)}
        </Lines>
        <Lines title="RERA escrow" empty="No money received yet.">
          {d.escrow.map((e) => (
            <Line key={e.project} main={e.name} detail={`${money(e.inEscrow)} of ${money(e.required)} needed, of ${money(e.collected)} received`} end={e.short > 0 ? `${money(e.short)} short` : 'In order'} />
          ))}
        </Lines>
        <Lines title="Biggest defaulters" empty="Nobody is late.">
          {d.defaulters.map((x) => (
            <Line
              key={x.booking} main={<Link component="button" onClick={() => desk.open('bookings', `/${x.booking}`)}>{x.number}</Link>}
              detail={`${x.buyer} · ${x.days} days late`} end={money(x.overdue)}
            />
          ))}
        </Lines>
        <Lines title="Latest receipts" empty="Nothing received yet.">
          {d.recent.map((r) => (
            <Line key={r.id} main={`${String(r.values.number)} · ${money(Number(r.values.amount))}`} detail={String(r.values.receivedOn)} end={<Choice module="receipts" value={String(r.values.status)} />} />
          ))}
        </Lines>
      </Side>
    </Stack>
  );
}

export function Collections({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('collections');
  const { project, picker } = useProject('collections', true);
  const state = useApi<Facts>(desk.api('collections', { project }));
  const [receiving, setReceiving] = useState(false);
  const run = () => void act(() => send('POST', desk.api('clock/run')), 'Demands, reminders and rent are up to date.').then(state.reload);
  return (
    <Page
      title={title} description="Demand letters and reminders go out by themselves; late payments carry interest at the project's rate."
      actions={(
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {picker}
          {desk.boss && <Button onClick={run}>Run now</Button>}
          <Button variant="contained" color="inherit" onClick={() => setReceiving(true)}>Record money</Button>
        </Stack>
      )}
    >
      <Loaded state={state}>{(d) => <Board d={d} />}</Loaded>
      {receiving && <Receive onClose={() => setReceiving(false)} done={state.reload} />}
      <Card><Button onClick={() => desk.open('dues')}>All dues</Button><Button onClick={() => desk.open('receipts')}>All receipts</Button></Card>
    </Page>
  );
}
