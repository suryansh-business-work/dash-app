/** Appointments: the latest ones, and one with its services, what happens next, moving it, and its bill. */
import {
  act, Card, Form, FormDateTime, FormDialog, FormMoney, FormSelect, formatMoney, FormSubmit, FormSwitch, FormText, KeyValues, Loaded, Page, Rows, rules, send, Side, useApi, useConfirm, useDebounced, useDesk,
  useOptions, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import type { AppointmentPage, Quote } from './api.ts';
import { Choice, clock, METHODS, moment, refTitle, useRecords } from './common.tsx';

const OPEN = ['booked', 'confirmed', 'arrived', 'in-service'];
/** What can happen next, in the order it does (`diary.rs`). */
const NEXT = [{ status: 'confirmed', label: 'Client confirmed' }, { status: 'arrived', label: 'Client is here' }, { status: 'in-service', label: 'Start' }];
const COVERED: Readonly<Record<string, string>> = { package: 'By package', membership: 'Member price' };

function List({ title }: Readonly<{ title: string }>) {
  const { go } = useDesk('appointments');
  const { items } = useRecords('appointments', 'startsAt');
  return (
    <Page title={title} description="The last hundred by their time. Open one to change it or make its bill.">
      <Rows
        label="Appointments" empty="No appointments yet." rows={items} id={(a) => a.id} onOpen={(a) => go(`/${a.id}`)}
        columns={[
          { label: 'Number', cell: (a) => String(a.values.number) },
          { label: 'When', cell: (a) => moment(String(a.values.startsAt)) },
          { label: 'Client', cell: (a) => String(a.values.clientName) },
          { label: 'Services', cell: (a) => String(a.values.what) },
          { label: 'Branch', cell: (a) => refTitle(a, 'branch') },
          { label: 'Status', cell: (a) => <Choice value={a.values.status} /> },
          { label: 'Total', cell: (a) => formatMoney(Number(a.values.total)), end: true },
        ]}
      />
    </Page>
  );
}

type PartProps = Readonly<{ page: AppointmentPage; reload: () => void }>;

export const moveSchema = y.object({ startsAt: y.string().required('Choose a time.'), staff: y.array(y.string().required('Choose who does it.')).required() });

/** `2026-12-24T18:30` in the browser's zone, as a date and time input holds a moment. */
function typed(iso: string): string {
  const at = new Date(iso);
  return new Date(at.getTime() - at.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

function MoveDialog({ page, reload, onClose }: PartProps & { onClose: () => void }) {
  const { api } = useDesk('appointments');
  const a = page.appointment;
  const staff = useOptions('staff', 'name', { active: 'true', branch: a.values.branch });
  const form = useSchemaForm(moveSchema, {
    defaultValues: { startsAt: typed(a.values.startsAt), staff: page.lines.map((l) => l.staff) },
    onSubmit: async (v) => {
      await send('POST', api(`appointments/${a.id}/move`), { startsAt: new Date(v.startsAt).toISOString(), staff: Object.fromEntries(page.lines.map((l, i) => [l.id, v.staff[i]])) });
      onClose();
      reload();
    },
  });
  return (
    <FormDialog title="Move the appointment" form={form} submitLabel="Move" onClose={onClose}>
      <FormDateTime name="startsAt" label="Starts at" required />
      {page.lines.map((l, i) => <FormSelect key={l.id} name={`staff.${i}`} label={l.what} required options={staff} />)}
    </FormDialog>
  );
}

function Actions({ page, reload }: PartProps) {
  const { api } = useDesk('appointments');
  const confirm = useConfirm();
  const [moving, setMoving] = useState(false);
  const { id, values } = page.appointment;
  const say = async (status: string, done: string) => { if (await act(() => send('POST', api(`appointments/${id}/status`), { status }), done)) reload(); };
  const end = async (status: string, title: string, done: string) => { if (await confirm({ title, message: `${values.number}, ${values.clientName}`, confirmLabel: 'Yes', destructive: true })) await say(status, done); };
  return (
    <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
      {NEXT.filter((n) => OPEN.indexOf(n.status) > OPEN.indexOf(values.status)).map((n) => (
        <Button key={n.status} variant="outlined" color="inherit" onClick={() => void say(n.status, 'Saved.')}>{n.label}</Button>
      ))}
      <Button variant="outlined" color="inherit" onClick={() => setMoving(true)}>Move or change people</Button>
      <Button color="error" onClick={() => void end('no-show', 'Did the client not come?', 'Noted.')}>Did not come</Button>
      <Button color="error" onClick={() => void end('cancelled', 'Cancel this appointment?', 'The appointment is cancelled.')}>Cancel the appointment</Button>
      {moving && <MoveDialog page={page} reload={reload} onClose={() => setMoving(false)} />}
    </Stack>
  );
}

export const billSchema = y.object({ discount: rules.money(), tip: rules.money(), usePackages: y.boolean().required(), amount: rules.money(), method: y.string().required() });
type BillIn = { discount?: unknown; tip?: unknown; usePackages: boolean };
const billOf = (v: BillIn) => ({ discount: Number(v.discount) || 0, tip: Number(v.tip) || 0, usePackages: v.usePackages });

function Bill({ page, reload }: PartProps) {
  const { api, boss } = useDesk('appointments');
  const { id } = page.appointment;
  const [quote, setQuote] = useState<Quote | null>(null);
  const form = useSchemaForm(billSchema, {
    defaultValues: { discount: '', tip: '', usePackages: true, amount: '', method: 'cash' },
    onSubmit: async (v) => {
      const payments = v.amount ? [{ amount: v.amount, method: v.method }] : [];
      if (await act(() => send('POST', api(`appointments/${id}/checkout`), { ...billOf(v), payments }), 'The visit is finished.')) reload();
    },
  });
  const body = useDebounced(JSON.stringify(billOf(form.watch() as BillIn)), 300);
  useEffect(() => {
    let current = true;
    const show = (q: Quote | null) => { if (current) setQuote(q); };
    // A discount that is too large: the server says so when the bill is finished.
    send<Quote>('POST', api(`appointments/${id}/quote`), JSON.parse(body)).then(show, () => show(null));
    return () => { current = false; };
  }, [body, id]);
  return (
    <Card title="Bill">
      <Form form={form} label="Bill">
        {quote && (
          <>
            <Rows
              label="Bill lines" empty="" rows={quote.lines} id={(l) => l.id}
              columns={[
                { label: 'Service', cell: (l) => l.what }, { label: '', cell: (l) => COVERED[l.covered] ?? '' },
                { label: 'Price', cell: (l) => formatMoney(l.price), end: true }, { label: 'To pay', cell: (l) => formatMoney(l.net), end: true },
              ]}
            />
            <Typography role="status" sx={{ fontWeight: 650, fontSize: '1.25rem' }}>To pay: {formatMoney(quote.total)}</Typography>
          </>
        )}
        <FormSwitch name="usePackages" label="Use the client’s packages" />
        <Side>
          {boss && <FormMoney name="discount" label="Discount" />}
          <FormMoney name="tip" label="Tip" />
          <FormMoney name="amount" label="Paid now" />
          <FormSelect name="method" label="Paid by" required options={METHODS} />
        </Side>
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <FormSubmit busyLabel="Finishing…">Finish the visit</FormSubmit>
          {quote && <Button color="inherit" onClick={() => form.setValue('amount', String(quote.total))}>All of it is paid</Button>}
        </Stack>
      </Form>
    </Card>
  );
}

export const paySchema = y.object({ amount: rules.money().required('Enter an amount.'), method: y.string().required() });

function Pay({ page, reload }: PartProps) {
  const { api } = useDesk('appointments');
  const { id, values } = page.appointment;
  const form = useSchemaForm(paySchema, {
    defaultValues: { amount: String(values.due), method: 'cash' },
    onSubmit: async (v) => { if (await act(() => send('POST', api(`appointments/${id}/pay`), v), 'The payment is saved.')) reload(); },
  });
  return (
    <Card title={`Still due: ${formatMoney(values.due)}`}>
      <Form form={form} label="Payment">
        <Side><FormMoney name="amount" label="Amount" required /><FormSelect name="method" label="Paid by" required options={METHODS} /></Side>
        <Box><FormSubmit>Save the payment</FormSubmit></Box>
      </Form>
    </Card>
  );
}

function One({ page, reload }: PartProps) {
  const { open, go } = useDesk('appointments');
  const v = page.appointment.values;
  const live = OPEN.includes(v.status);
  return (
    <Page
      title={`${v.number} ${v.clientName}`} description={`${moment(v.startsAt)} to ${clock(v.endsAt)}`}
      actions={<><Button color="inherit" onClick={() => open('clients', `?client=${v.client}`)}>The client</Button><Button color="inherit" onClick={() => go('')}>All appointments</Button></>}
    >
      <Box><Choice value={v.status} /></Box>
      {live && <Actions page={page} reload={reload} />}
      <Side>
        <Card title="Services">
          <Rows
            label="Services" empty="" rows={page.lines} id={(l) => l.id}
            columns={[
              { label: 'Time', cell: (l) => `${clock(l.startsAt)} to ${clock(l.endsAt)}` }, { label: 'Service', cell: (l) => l.what }, { label: 'Who', cell: (l) => l.staffName },
              { label: 'Price', cell: (l) => formatMoney(l.price), end: true },
            ]}
          />
          {v.notes && <Typography variant="body2" sx={{ mt: 1.5 }}>{v.notes}</Typography>}
          {v.cancelReason && <Typography variant="body2" sx={{ mt: 1.5 }}>Cancelled: {v.cancelReason}</Typography>}
        </Card>
        {live && <Bill page={page} reload={reload} />}
        {v.status === 'done' && (
          <Stack spacing={2}>
            <Card title="Bill">
              <KeyValues items={[
                ['Subtotal', formatMoney(v.subtotal)], ['Discount', formatMoney(v.discount)], ['Tip', formatMoney(v.tip)], ['Total', formatMoney(v.total)], ['Paid', formatMoney(v.paid)],
                ['Payment', <Choice key="payment" field="payment" value={v.payment} />], ...page.payments.map((p): [string, string] => [moment(p.at), `${formatMoney(p.amount)} by ${p.method}`]),
              ]} />
            </Card>
            {v.due > 0 && <Pay key={v.due} page={page} reload={reload} />}
          </Stack>
        )}
      </Side>
    </Page>
  );
}

function Opened({ id }: Readonly<{ id: string }>) {
  const { api } = useDesk('appointments');
  const state = useApi<AppointmentPage>(api(`appointments/${id}`));
  return <Loaded state={state}>{(page) => <One page={page} reload={state.reload} />}</Loaded>;
}

export function Appointments({ title }: Readonly<{ title: string }>) {
  const [id] = useDesk('appointments').parts;
  return id ? <Opened key={id} id={id} /> : <List title={title} />;
}
