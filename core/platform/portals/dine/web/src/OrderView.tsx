/** One order: its dishes and tickets, what happens next, more dishes, and its money. */
import {
  act, Card, Form, formatMoney, FormDialog, FormMoney, FormSelect, FormSubmit, FormText, KeyValues, Loaded, moment, Page, refTitle, Rows, rules, send, Side, useApi, useConfirm, useDesk, useOptions, usePolling, useSchemaForm, y, type PortalRecord,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { OrderPage } from './api.ts';
import { Chosen, lines, MenuList, type Picked } from './Basket.tsx';
import { Choice, METHODS } from './common.tsx';
import { useMenu } from './NewOrder.tsx';

const LIVE = ['placed', 'accepted', 'preparing', 'ready', 'out', 'served'];
const COOKING = ['accepted', 'preparing', 'ready', 'served'];

type Does = (what: string, body: object, done: string) => Promise<boolean>;
type Part = Readonly<{ page: OrderPage; does: Does }>;
const num = (r: PortalRecord, key: string) => Number(r.values[key]);

export const reasonSchema = y.object({ reason: rules.text(200).required('Say why.') });

function CancelDialog({ does, onClose }: Readonly<{ does: Does; onClose: () => void }>) {
  const form = useSchemaForm(reasonSchema, { defaultValues: { reason: '' }, onSubmit: async ({ reason }) => { if (await does('status', { status: 'cancelled', reason }, 'The order is cancelled.')) onClose(); } });
  return <FormDialog title="Cancel this order?" description="A guest who ordered by phone gets the reason." form={form} submitLabel="Cancel the order" danger onClose={onClose}><FormText name="reason" label="Why" required /></FormDialog>;
}

export const moveSchema = y.object({ table: y.string().required('Choose the table.') });

function MoveDialog({ page, does, onClose }: Part & { onClose: () => void }) {
  const v = page.order.values;
  const tables = useOptions('tables', 'name', { active: 'true', branch: String(v.branch) }).filter((o) => o.value !== v.table);
  const form = useSchemaForm(moveSchema, { defaultValues: { table: '' }, onSubmit: async (m) => { if (await does('move', m, 'They sit there now.')) onClose(); } });
  return <FormDialog title="Move to another table" form={form} submitLabel="Move" onClose={onClose}><FormSelect name="table" label="Table" required options={tables} /></FormDialog>;
}

/** What can happen next with an order (`orders.rs`, `step`). */
export function nextSteps(kind: string, status: string): Array<{ status: string; label: string }> {
  const all = [
    { status: 'served', label: 'It is served', fits: kind === 'dine-in' && ['preparing', 'ready'].includes(status) },
    { status: 'out', label: 'The rider has it', fits: kind === 'delivery' && status === 'ready' },
    { status: 'completed', label: kind === 'takeaway' ? 'It is picked up' : 'It is finished', fits: ['ready', 'out', 'served'].includes(status) },
  ];
  return all.filter((s) => s.fits);
}

function Actions({ page, does }: Part) {
  const [open, setOpen] = useState<'cancel' | 'move' | null>(null);
  const v = page.order.values;
  const close = () => setOpen(null);
  return (
    <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
      {v.status === 'placed' && <Button variant="contained" onClick={() => void does('accept', {}, 'The kitchen has it.')}>Accept</Button>}
      {nextSteps(String(v.kind), String(v.status)).map((s) => <Button key={s.status} variant="outlined" color="inherit" onClick={() => void does('status', { status: s.status }, 'Saved.')}>{s.label}</Button>)}
      {v.kind === 'dine-in' && <Button variant="outlined" color="inherit" onClick={() => setOpen('move')}>Move to another table</Button>}
      <Button color="error" onClick={() => setOpen('cancel')}>Cancel the order</Button>
      {open === 'cancel' && <CancelDialog does={does} onClose={close} />}
      {open === 'move' && <MoveDialog page={page} does={does} onClose={close} />}
    </Stack>
  );
}

function More({ page, does }: Part) {
  const { org } = useDesk('orders');
  const [picked, setPicked] = useState<Picked[]>([]);
  const menu = useMenu(org, String(page.order.values.branch), String(page.order.values.kind));
  const add = async () => { if (await does('add', { lines: lines(picked) }, 'The kitchen has it.')) setPicked([]); };
  return (
    <Stack spacing={2}>
      {picked.length > 0 && <Card title="To add"><Chosen picked={picked} onChange={setPicked} /><Button variant="contained" sx={{ mt: 1.5 }} onClick={() => void add()}>Send to the kitchen</Button></Card>}
      <Loaded state={menu}>{(m) => <MenuList categories={m.categories} org={org} onAdd={(p) => setPicked([...picked, p])} />}</Loaded>
    </Stack>
  );
}

export const moneySchema = y.object({ amount: rules.money().required('Enter an amount.'), method: y.string().required() });
export const discountSchema = y.object({ amount: rules.money().required('Enter an amount.') });

function Money({ label, amount, submit, onSubmit }: Readonly<{ label: string; amount: number; submit: string; onSubmit: (v: { amount: number; method: string }) => Promise<unknown> }>) {
  const form = useSchemaForm(moneySchema, { defaultValues: { amount: String(amount), method: 'cash' }, onSubmit: async (v) => { await onSubmit(v as { amount: number; method: string }); } });
  return (
    <Form form={form} label={label}>
      <Side><FormMoney name="amount" label={label} required /><FormSelect name="method" label="How" required options={METHODS} /></Side>
      <Box><FormSubmit>{submit}</FormSubmit></Box>
    </Form>
  );
}

function Discount({ page, does }: Part) {
  const form = useSchemaForm(discountSchema, { defaultValues: { amount: String(num(page.order, 'discount') || '') }, onSubmit: async (v) => { await does('discount', v, 'The bill is new.'); } });
  return <Form form={form} label="Discount"><FormMoney name="amount" label="Discount" required /><Box><FormSubmit>Give it</FormSubmit></Box></Form>;
}

function Bill({ page, does, boss, live }: Part & { boss: boolean; live: boolean }) {
  const o = page.order;
  const v = o.values;
  const due = num(o, 'due');
  const paid = num(o, 'paid');
  return (
    <Card title="Bill" action={<Choice field="payment" value={v.payment} />}>
      <Stack spacing={2.5}>
        <KeyValues items={[
          ['Dishes', formatMoney(num(o, 'subtotal'))], ['Discount', formatMoney(num(o, 'discount'))], ['Tax', formatMoney(num(o, 'tax'))], ['Packing and delivery', formatMoney(num(o, 'fee'))],
          ['Total', formatMoney(num(o, 'total'))], ['Paid', formatMoney(paid)],
          ...page.payments.map((p): [string, string] => [moment(p.createdAt), `${p.values.status === 'returned' ? 'Given back' : 'Received'} ${formatMoney(num(p, 'amount'))} by ${String(p.values.method)}`]),
        ]} />
        {live && due > 0 && <Money key={due} label="Amount" amount={due} submit={`Take ${v.payment === 'due' ? 'the' : 'this'} payment`} onSubmit={(m) => does('pay', m, 'The payment is saved.')} />}
        {live && boss && <Discount page={page} does={does} />}
        {boss && v.payment === 'refund' && <Money key={`back-${paid}`} label="Give back" amount={paid} submit="It is given back" onSubmit={(m) => does('give-back', m, 'Written down.')} />}
      </Stack>
    </Card>
  );
}

function One({ page, reload }: Readonly<{ page: OrderPage; reload: () => void }>) {
  const { api, boss, go } = useDesk('orders');
  const confirm = useConfirm();
  const o = page.order;
  const v = o.values;
  const live = LIVE.includes(String(v.status));
  const does: Does = async (what, body, done) => {
    const worked = await act(() => send('POST', api(`orders/${o.id}/${what}`), body), done);
    if (worked) reload();
    return worked;
  };
  const off = async (line: PortalRecord) => {
    if (await confirm({ title: `Take off ${String(line.values.what)}?`, message: 'The kitchen stops making it.', confirmLabel: 'Take it off', destructive: true })) await does('take-off', { line: line.id }, 'It is off the order.');
  };
  const place = refTitle(o, 'table');
  return (
    <Page title={`Order ${String(v.number)}`} description={[refTitle(o, 'branch'), place && `Table ${place}`, moment(o.createdAt)].filter(Boolean).join(', ')} actions={<Button color="inherit" onClick={() => go('')}>All orders</Button>}>
      <Stack direction="row" spacing={1}><Choice value={v.status} /><Choice field="kind" value={v.kind} /></Stack>
      {live && <Actions page={page} does={does} />}
      <Side>
        <Stack spacing={2}>
          <Card title="Dishes">
            <Rows
              label="Dishes" empty="" rows={page.lines} id={(l) => l.id}
              columns={[
                { label: 'Dish', cell: (l) => [`${String(l.values.quantity)} × ${String(l.values.what)}`, l.values.options, l.values.note].filter(Boolean).join(', ') },
                { label: 'Total', cell: (l) => formatMoney(num(l, 'total')), end: true },
                { label: '', end: true, cell: (l) => (live && page.lines.length > 1 ? <Button size="small" color="error" aria-label={`Take off ${String(l.values.what)}`} onClick={() => void off(l)}>Take off</Button> : null) },
              ]}
            />
            {v.note ? <Typography variant="body2" sx={{ mt: 1.5 }}>{String(v.note)}</Typography> : null}
            {v.cancelReason ? <Typography variant="body2" sx={{ mt: 1.5 }}>Cancelled: {String(v.cancelReason)}</Typography> : null}
          </Card>
          <Card title="Guest">
            <KeyValues items={[
              ['Name', String(v.guestName ?? '')], ['Phone', String(v.guestPhone ?? '')], ['Deliver to', String(v.address ?? '')], ['Rider', [v.rider, v.riderPhone].filter(Boolean).join(', ')],
              ['Follow it', v.trackUrl ? <Link key="track" href={String(v.trackUrl)} target="_blank" rel="noreferrer">Open the map</Link> : ''], ['Rated', v.rating ? `${String(v.rating)} of 5 ${String(v.ratingNote ?? '')}` : ''],
            ]} />
          </Card>
          <Rows
            label="Kitchen tickets" empty="No kitchen tickets." rows={page.tickets} id={(k) => k.id}
            columns={[{ label: 'Ticket', cell: (k) => String(k.values.number) }, { label: 'Station', cell: (k) => <Choice module="tickets" field="station" value={k.values.station} /> }, { label: 'Status', cell: (k) => <Choice module="tickets" value={k.values.status} /> }]}
          />
        </Stack>
        <Bill page={page} does={does} boss={boss} live={live} />
      </Side>
      {COOKING.includes(String(v.status)) && <More page={page} does={does} />}
    </Page>
  );
}

export function OrderView({ id }: Readonly<{ id: string }>) {
  const state = useApi<OrderPage>(useDesk('orders').api(`orders/${id}`));
  usePolling(state.reload, { intervalMs: 20_000 });
  return <Loaded state={state}>{(page) => <One page={page} reload={state.reload} />}</Loaded>;
}
