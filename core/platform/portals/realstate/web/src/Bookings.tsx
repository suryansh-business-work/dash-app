/** Bookings: booking a unit on a cost sheet with the token, then allotment, agreement, registration, possession and keys,
 * with its dues, receipts, demand letters and cancellation. */
import {
  Card, DownloadButton, Form, FormDate, FormDialog, FormNumber, FormSelect, FormSubmit, FormText, KeyValues, listQuery, moduleApi, rules, Stat, useApi, usePortal,
  useSchemaForm, withQuery, y, type InferType, type PortalRecord, type RecordPage,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Booking } from './api.ts';
import { act, Choice, Line, Lines, Loaded, money, Page, send, useDesk, useOptions } from './common.tsx';
import { MoneyFields, moneyDefaults, moneySchema } from './money.tsx';

export const bookSchema = moneySchema.shape({ quote: y.string().required('Choose the cost sheet.'), applicant2: rules.text(120) });

function NewBooking() {
  const desk = useDesk('bookings');
  const quotes = useOptions('quotes', 'number');
  const form = useSchemaForm(bookSchema, {
    defaultValues: { ...moneyDefaults(), quote: desk.query.get('quote') ?? '', applicant2: '' },
    onSubmit: async ({ quote, applicant2, ...token }: InferType<typeof bookSchema>) => {
      const b = await send<Booking>('POST', desk.api('book'), { quote, applicant2, token });
      desk.go(`/${b.record.id}`);
    },
  });
  return (
    <Page title="Book a unit" description="The unit is taken, the dues of the payment plan are made and the buyer gets a message." actions={<Button onClick={() => desk.go('')}>Back</Button>}>
      <Card>
        <Form form={form} label="Book a unit">
          <FormSelect name="quote" label="Cost sheet" options={quotes} required />
          <FormText name="applicant2" label="Second applicant" />
          <Typography variant="subtitle2">Token received</Typography>
          <MoneyFields />
          <Box><FormSubmit>Book</FormSubmit></Box>
        </Form>
      </Card>
    </Page>
  );
}

type Act = { step: string; title: string; number?: string; keys?: boolean; reason?: boolean; danger?: boolean };
const NEXT: Record<string, Act[]> = {
  booked: [{ step: 'allot', title: 'Allot', number: 'Allotment number' }],
  allotted: [{ step: 'agreement', title: 'Agreement signed' }],
  agreement: [{ step: 'register', title: 'Registered', number: 'Sale deed number' }, { step: 'possession', title: 'Offer possession' }],
  registered: [{ step: 'possession', title: 'Offer possession' }],
  possession: [{ step: 'handover', title: 'Hand over the keys', keys: true }],
};
const CANCEL: Act = { step: 'cancel', title: 'Cancel the booking', reason: true, danger: true };

export const actSchema = y.object({
  on: rules.day(),
  number: rules.text(60),
  keysTo: rules.text(120),
  reason: rules.text(300),
  forfeitPercent: y.number().transform((v, typed) => (typed === '' ? undefined : v)).typeError('Enter a number').min(0, 'Use 0 to 100').max(100, 'Use 0 to 100').optional(),
});

function StepDialog({ id, a, onClose, done }: Readonly<{ id: string; a: Act; onClose: () => void; done: () => void }>) {
  const desk = useDesk('bookings');
  const form = useSchemaForm(actSchema, {
    defaultValues: { on: '', number: '', keysTo: '', reason: '', forfeitPercent: '' },
    onSubmit: async (v: InferType<typeof actSchema>) => {
      await send('POST', desk.api(`bookings/${id}/${a.step}`), v);
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={a.title} submitLabel={a.title} danger={a.danger} onClose={onClose}>
      {!a.reason && <FormDate name="on" label="On" hint="Today when empty" />}
      {a.number && <FormText name="number" label={a.number} />}
      {a.keys && <FormText name="keysTo" label="Keys handed to" required />}
      {a.reason && <FormText name="reason" label="Why" required />}
      {a.reason && <FormNumber name="forfeitPercent" label="Percent of the agreement value kept" hint="Empty for the project's rule" />}
    </FormDialog>
  );
}

function MoneyDialog({ booking, refund, onClose, done }: Readonly<{ booking: string; refund: boolean; onClose: () => void; done: () => void }>) {
  const desk = useDesk('bookings');
  const form = useSchemaForm(moneySchema, {
    defaultValues: moneyDefaults(),
    onSubmit: async (v: InferType<typeof moneySchema>) => {
      await send('POST', refund ? desk.api(`bookings/${booking}/refund`) : desk.api('receipts'), { ...v, booking });
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={refund ? 'Give money back' : 'Record a payment'} submitLabel={refund ? 'Give back' : 'Record'} onClose={onClose}>
      <MoneyFields tds={!refund} />
    </FormDialog>
  );
}

export const waiveSchema = y.object({ reason: y.string().trim().required('Say why it is waived.').max(300) });

function WaiveDialog({ due, onClose, done }: Readonly<{ due: PortalRecord; onClose: () => void; done: () => void }>) {
  const desk = useDesk('bookings');
  const form = useSchemaForm(waiveSchema, {
    defaultValues: { reason: '' },
    onSubmit: async (v: InferType<typeof waiveSchema>) => {
      await send('POST', desk.api(`dues/${due.id}/waive`), v);
      done();
      onClose();
    },
  });
  return <FormDialog form={form} title={`Waive ${String(due.values.title)}`} submitLabel="Waive" danger onClose={onClose}><FormText name="reason" label="Why" required /></FormDialog>;
}

function Dues({ b, reload }: Readonly<{ b: Booking; reload: () => void }>) {
  const desk = useDesk('bookings');
  const [waiving, setWaiving] = useState<PortalRecord | null>(null);
  const open = (s: string) => ['upcoming', 'due', 'partly-paid'].includes(s);
  return (
    <>
    <Lines title="Dues" empty="No dues.">
      {b.dues.map((d) => {
        const v = d.values as Record<string, string | number>;
        return (
          <Line
            key={d.id} main={`${v.title} · ${money(Number(v.total))}`}
            detail={[v.dueOn && `due ${v.dueOn}`, Number(v.paid) > 0 && `${money(Number(v.paid))} paid`, Number(v.balance) > 0 && `${money(Number(v.balance))} left`, v.demandNumber].filter(Boolean).join(' · ')}
            end={(
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <Choice module="dues" value={String(v.status)} />
                {open(String(v.status)) && <Button size="small" onClick={() => void act(() => send('POST', desk.api(`dues/${d.id}/demand`)), 'The demand letter is sent.').then(reload)}>Demand</Button>}
                {open(String(v.status)) && desk.boss && <Button size="small" onClick={() => setWaiving(d)}>Waive</Button>}
                {v.demandNumber && <DownloadButton size="small" path={desk.api(`dues/${d.id}/pdf`)} fileName={`${v.demandNumber}.pdf`}>Letter</DownloadButton>}
              </Stack>
            )}
          />
        );
      })}
    </Lines>
    {waiving && <WaiveDialog due={waiving} onClose={() => setWaiving(null)} done={reload} />}
    </>
  );
}

function Receipts({ b, reload }: Readonly<{ b: Booking; reload: () => void }>) {
  const desk = useDesk('bookings');
  const step = (id: string, s: string, done: string) => void act(() => send('POST', desk.api(`receipts/${id}/${s}`)), done).then(reload);
  return (
    <Lines title="Receipts" empty="Nothing received yet.">
      {b.receipts.map((r) => {
        const v = r.values as Record<string, string | number>;
        const status = String(v.status);
        return (
          <Line
            key={r.id} main={`${v.number} · ${money(Number(v.amount))}`} detail={[v.receivedOn, String(v.mode).toUpperCase(), v.reference].filter(Boolean).join(' · ')}
            end={(
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}>
                <Choice module="receipts" value={status} />
                {status === 'received' && <Button size="small" onClick={() => step(r.id, 'clear', 'Marked cleared.')}>Cleared</Button>}
                {['received', 'cleared'].includes(status) && <Button size="small" color="error" onClick={() => step(r.id, 'bounce', 'Marked bounced. The dues are open again.')}>Bounced</Button>}
                <DownloadButton size="small" path={desk.api(`receipts/${r.id}/pdf`)} fileName={`${v.number}.pdf`}>PDF</DownloadButton>
              </Stack>
            )}
          />
        );
      })}
    </Lines>
  );
}

function BookingPage({ id }: Readonly<{ id: string }>) {
  const desk = useDesk('bookings');
  const state = useApi<Booking>(desk.api(`bookings/${id}`));
  const [step, setStep] = useState<Act | null>(null);
  const [paying, setPaying] = useState<'pay' | 'refund' | null>(null);
  return (
    <Loaded state={state}>
      {(b) => {
        const v = b.record.values as Record<string, string | number>;
        const status = String(v.status);
        const live = !['cancelled', 'handed-over'].includes(status);
        return (
          <Page
            title={`Booking ${v.number}`} description={[b.unit && `Unit ${b.unit.name}`, b.project?.name, b.buyer?.name].filter(Boolean).join(' · ')}
            actions={<Button onClick={() => desk.go('')}>Back</Button>}
          >
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
              <Choice module="bookings" value={status} />
              {(NEXT[status] ?? []).map((a) => <Button key={a.step} variant="contained" color="inherit" onClick={() => setStep(a)}>{a.title}</Button>)}
              {live && <Button onClick={() => setPaying('pay')}>Record a payment</Button>}
              {v.allotmentNumber && <DownloadButton path={desk.api(`bookings/${id}/allotment.pdf`)} fileName={`${v.number}-allotment.pdf`}>Allotment letter</DownloadButton>}
              {status === 'cancelled' && Number(v.refundDue) > 0 && desk.boss && <Button onClick={() => setPaying('refund')}>Give money back</Button>}
              {v.brokerageStatus === 'due' && desk.boss && <Button onClick={() => void act(() => send('POST', desk.api(`bookings/${id}/brokerage-paid`), {}), 'Brokerage marked paid.').then(state.reload)}>Brokerage paid</Button>}
              {live && desk.boss && <Button color="error" onClick={() => setStep(CANCEL)}>Cancel</Button>}
            </Stack>
            <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))' }}>
              <Stat label="Agreement value" value={money(Number(v.agreementValue))} />
              <Stat label="All in" value={money(Number(v.total))} />
              <Stat label="Received" value={money(Number(v.collected))} />
              <Stat label="Demanded, not paid" value={money(Number(v.outstanding))} />
              {Number(v.refundDue) > 0 && <Stat label="To give back" value={money(Number(v.refundDue))} />}
            </Box>
            <Card title="Details">
              <KeyValues items={[
                ['Buyer', b.buyer ? [b.buyer.name, b.buyer.phone, b.buyer.email].filter(Boolean).join(' · ') : '—'],
                ['Payment plan', b.plan?.name ?? '—'], ['Channel partner', b.partner?.name ?? 'Direct'],
                ['Brokerage', `${money(Number(v.brokerage ?? 0))} (${String(v.brokerageStatus ?? 'none')})`],
                ['Allotment', v.allotmentNumber ? `${v.allotmentNumber} on ${b.detail.allottedOn}` : '—'], ['Registration', v.registrationNumber ? `${v.registrationNumber} on ${b.detail.registeredOn}` : '—'],
                ['Home loan', v.loanStatus && v.loanStatus !== 'none' ? [v.loanStatus, v.loanBank].filter(Boolean).join(' · ') : 'None'], ['Keys', b.detail.keysTo || '—'],
              ]} />
            </Card>
            <Dues b={b} reload={state.reload} />
            <Receipts b={b} reload={state.reload} />
            <Lines title="History" empty="Nothing yet.">
              {[...b.detail.log].reverse().map((l) => <Line key={l.at + l.what} main={l.what} detail={`${l.at.slice(0, 16).replace('T', ' ')} · ${l.by}`} />)}
            </Lines>
            {step && <StepDialog id={id} a={step} onClose={() => setStep(null)} done={state.reload} />}
            {paying && <MoneyDialog booking={id} refund={paying === 'refund'} onClose={() => setPaying(null)} done={state.reload} />}
          </Page>
        );
      }}
    </Loaded>
  );
}

function List({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('bookings');
  const { org } = usePortal();
  const state = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'bookings'), listQuery({ pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  return (
    <Page title={title} actions={<Button variant="contained" color="inherit" onClick={() => desk.go('/new')}>Book a unit</Button>}>
      <Loaded state={state}>
        {(page) => (
          <Lines title="Latest bookings" empty="No bookings yet.">
            {page.items.map((r) => (
              <Line
                key={r.id} main={<Link component="button" onClick={() => desk.go(`/${r.id}`)}>{String(r.values.number)}</Link>}
                detail={`${String(r.values.bookedOn)} · ${money(Number(r.values.total))} · ${money(Number(r.values.collected))} received`} end={<Choice module="bookings" value={String(r.values.status)} />}
              />
            ))}
          </Lines>
        )}
      </Loaded>
    </Page>
  );
}

export function Bookings({ title }: Readonly<{ title: string }>) {
  const { parts } = useDesk('bookings');
  if (parts[0] === 'new') return <NewBooking />;
  return parts[0] ? <BookingPage id={parts[0]} /> : <List title={title} />;
}
