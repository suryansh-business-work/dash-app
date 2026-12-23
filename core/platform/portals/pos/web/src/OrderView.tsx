/**
 * One food order: its lines with sizes, extras and notes for the kitchen, sending them to the kitchen, its status, a
 * guest's order to accept or decline, splitting it by items between guests, merging another bill into it, and billing.
 */
import {
  Card, FormCheckboxes, FormDialog, FormNumber, FormSelect, FormText, listQuery, moduleApi, notifySuccess, rules, sectionPath, StatusChip, useApi, usePortal,
  useSchemaForm, useWatch, withQuery, y, type InferType, type RecordPage,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import type { Catalog, Menu, Order, OrderLine, Pay } from './api.ts';
import { PayDialog } from './Dialogs.tsx';
import { Line, Lines, Loaded, money, Page, Picker, send, useDesk } from './common.tsx';
import { tone } from './food.ts';

export const addSchema = y.object({
  item: y.string().required('Choose the item.'),
  variant: y.string().default(''),
  modifiers: y.array(y.string().required()).default([]),
  qty: y.number().typeError('Enter a number').moreThan(0, 'Enter 1 or more').max(100, 'At most 100 at a time').required('Enter how many.'),
  note: rules.text(200),
});

export const lineSchema = y.object({
  qty: y.number().typeError('Enter a number').min(0, 'Use 0 to take it off').max(100, 'At most 100').required('Enter how many.'),
  note: rules.text(200),
});

export const noteSchema = y.object({ note: rules.text(300) });

export const mergeSchema = y.object({ from: y.string().required('Choose the bill to bring in.') });

export const splitSchema = (lines: OrderLine[]) => y.object(Object.fromEntries(lines.map((l) => [
  l.id, y.number().typeError('Enter a number').min(0, 'Use 0 or more').max(l.qty, `At most ${l.qty}`).default(0),
]))).test('some', 'Choose what goes on the other bill.', function some(v) {
  return Object.values(v as object).some((n) => Number(n) > 0) || this.createError({ path: lines[0]?.id ?? 'lines', message: 'Choose what goes on the other bill.' });
});

const priced = (o: { name: string; price: number }) => `${o.name}${o.price ? ` (+${money(o.price)})` : ''}`;

function AddDialog({ order, onClose, done }: Readonly<{ order: Order; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const menu = useApi<Menu>(desk.url('menu'));
  const form = useSchemaForm(addSchema, {
    defaultValues: { item: '', variant: '', modifiers: [], qty: '1', note: '' },
    onSubmit: async (v: InferType<typeof addSchema>) => {
      await send('POST', desk.url(`orders/${order.id}/lines`), { lines: [v] });
      done();
      onClose();
    },
  });
  const item = useWatch({ control: form.control, name: 'item' });
  const chosen = menu.data?.items.find((i) => i.id === item);
  const items = (menu.data?.items ?? []).map((i) => ({ value: i.id, label: `${i.name} · ${money(i.price)}${i.now ? '' : ' (not served now)'}` }));
  return (
    <FormDialog form={form} title="Add to the order" submitLabel="Add" onClose={onClose}>
      <FormSelect name="item" label="Item" options={items} required />
      {chosen && chosen.variants.length > 0 && <FormSelect name="variant" label="Size" options={chosen.variants.map((c) => ({ value: c.name, label: priced(c) }))} hint="Empty for the first" />}
      {chosen && chosen.modifiers.length > 0 && <FormCheckboxes name="modifiers" label="Extras" options={chosen.modifiers.map((c) => ({ value: c.name, label: priced(c) }))} />}
      <FormNumber name="qty" label="How many" required />
      <FormText name="note" label="Note for the kitchen" hint="Less spicy, no onions" />
    </FormDialog>
  );
}

function LineDialog({ order, line, onClose, done }: Readonly<{ order: Order; line: OrderLine; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const form = useSchemaForm(lineSchema, {
    defaultValues: { qty: String(line.qty), note: line.note },
    onSubmit: async (v: InferType<typeof lineSchema>) => {
      await send('POST', desk.url(`orders/${order.id}/lines/${line.id}`), v);
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={`Change ${line.name}`} submitLabel="Save" onClose={onClose}>
      <FormNumber name="qty" label="How many" required hint="0 takes it off the order" />
      <FormText name="note" label="Note for the kitchen" />
    </FormDialog>
  );
}

function NoteDialog({ order, onClose, done }: Readonly<{ order: Order; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const form = useSchemaForm(noteSchema, {
    defaultValues: { note: order.values.note ?? '' },
    onSubmit: async (v: InferType<typeof noteSchema>) => {
      await send('POST', desk.url(`orders/${order.id}/note`), v);
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="Note for the kitchen" description="It goes on the tickets sent from now on." submitLabel="Save" onClose={onClose}>
      <FormText name="note" label="Note" multiline minRows={2} />
    </FormDialog>
  );
}

function SplitDialog({ order, onClose, done }: Readonly<{ order: Order; onClose: () => void; done: (id: string) => void }>) {
  const desk = useDesk();
  const lines = order.lines.filter((l) => !l.sale);
  const schema = splitSchema(lines);
  const form = useSchemaForm(schema, {
    defaultValues: Object.fromEntries(lines.map((l) => [l.id, '0'])),
    onSubmit: async (v: Record<string, number>) => {
      const parts = lines.filter((l) => Number(v[l.id]) > 0).map((l) => ({ line: l.id, qty: Number(v[l.id]) }));
      const made = await send<{ other: Order }>('POST', desk.url(`orders/${order.id}/split`), { parts });
      notifySuccess(`${made.other.values.number} is the other bill.`);
      onClose();
      done(made.other.id);
    },
  });
  return (
    <FormDialog form={form} title="Split the bill" description="How many of each go on a bill of their own." submitLabel="Split" onClose={onClose}>
      {lines.map((l) => <FormNumber key={l.id} name={l.id} label={`${l.name} (of ${l.qty})`} />)}
    </FormDialog>
  );
}

function MergeDialog({ order, onClose, done }: Readonly<{ order: Order; onClose: () => void; done: () => void }>) {
  const { org } = usePortal();
  const others = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'orders'), listQuery({ filters: {}, pageSize: 100, sort: { field: 'placedAt', dir: 'desc' } })));
  const open = (others.data?.items ?? []).filter((o) => o.id !== order.id && ['open', 'preparing', 'ready', 'served'].includes(String(o.values.status)));
  const desk = useDesk();
  const form = useSchemaForm(mergeSchema, {
    defaultValues: { from: '' },
    onSubmit: async (v: InferType<typeof mergeSchema>) => {
      await send('POST', desk.url(`orders/${order.id}/merge`), v);
      notifySuccess('Merged. The other bill is closed.');
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="Merge another bill into this one" submitLabel="Merge" onClose={onClose}>
      <FormSelect name="from" label="Bill" options={open.map((o) => ({ value: o.id, label: `${String(o.values.number)} · ${money(Number(o.values.total))}` }))} required />
    </FormDialog>
  );
}

function Bill({ order, onClose, done }: Readonly<{ order: Order; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const catalog = useApi<Catalog>(desk.url('catalog'));
  const [register, setRegister] = useState(() => localStorage.getItem(`pos.register.${desk.slug}`) ?? '');
  const [total, setTotal] = useState<number | null>(null);
  const [clientId] = useState(() => crypto.randomUUID());
  const c = catalog.data;
  const till = c?.registers.find((r) => r.id === register)?.id ?? c?.registers[0]?.id ?? '';
  const price = async () => setTotal((await send<{ total: number }>('POST', desk.url(`orders/${order.id}/quote`), { register: till })).total);
  const pay = async (payments: Pay[]) => {
    const billed = await send<{ sale: { values: { number: string } } }>('POST', desk.url(`orders/${order.id}/bill`), { clientId, register: till, payments });
    notifySuccess(`Billed as ${billed.sale.values.number}.`);
    done();
    onClose();
  };
  if (total !== null) return <PayDialog total={total} types={c!.paymentTypes.map((t) => ({ value: t, label: t.toUpperCase() }))} onPay={pay} onClose={onClose} />;
  return (
    <Card title="Bill the order">
      <Loaded state={catalog}>
        {(cat) => (
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            <Picker label="Register" value={till} options={cat.registers.map((r) => ({ value: r.id, label: r.name }))} onChange={setRegister} />
            <Button variant="contained" disabled={!till} onClick={() => void price()}>Take payment</Button>
            <Button onClick={onClose}>Not now</Button>
          </Stack>
        )}
      </Loaded>
    </Card>
  );
}

type Open = 'add' | 'note' | 'split' | 'merge' | 'bill' | OrderLine | null;

function Body({ order, reload }: Readonly<{ order: Order; reload: () => void }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const navigate = useNavigate();
  const [open, setOpen] = useState<Open>(null);
  const v = order.values;
  const closed = v.status === 'billed' || v.status === 'cancelled';
  const placed = v.status === 'placed';
  const unsent = order.lines.some((l) => !l.ticket);
  const unbilled = order.lines.some((l) => !l.sale);
  const act = async (path: string, body: unknown, said: string) => {
    await send('POST', desk.url(`orders/${order.id}/${path}`), body);
    notifySuccess(said);
    reload();
  };
  const close = () => setOpen(null);
  return (
    <Stack spacing={2}>
      <Card title={`${v.number} · ${v.kind}`} action={<StatusChip label={v.status} tone={tone(v.status)} />}>
        <Stack spacing={0.5}>
          {v.guestName && <div>{`${v.guestName}${v.guestPhone ? ` · ${v.guestPhone}` : ''}`}</div>}
          {v.address && <div>{`Deliver to ${v.address}`}</div>}
          {v.note && <div>{`Note: ${v.note}`}</div>}
          <strong>{`Total ${money(v.total)}`}</strong>
          {order.pay && <div>{`Online payment: ${order.pay.status}`}</div>}
        </Stack>
      </Card>
      {placed && (
        <Alert severity="warning" action={<><Button onClick={() => void act('accept', {}, 'Accepted.')}>Accept</Button><Button color="error" onClick={() => void act('decline', {}, 'Declined. The guest is told.')}>Decline</Button></>}>
          A guest ordered this from the table QR.
        </Alert>
      )}
      <Lines title="Lines" empty="Nothing is on the order yet." action={closed ? undefined : <Button onClick={() => setOpen('add')}>Add items</Button>}>
        {order.lines.map((l) => (
          <Line
            key={l.id} main={`${l.qty} × ${l.name}`}
            detail={[l.note && `Note: ${l.note}`, l.sale ? 'Billed' : l.ticket ? 'Sent to the kitchen' : 'Not sent yet'].filter(Boolean).join(' · ')}
            end={<>{money(l.price * l.qty)}{!l.ticket && !l.sale && !closed && <Button onClick={() => setOpen(l)}>Change</Button>}</>}
          />
        ))}
      </Lines>
      {!closed && (
        <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', gap: 1 }}>
          <Button variant="contained" disabled={placed || !unsent} onClick={() => void act('send', {}, 'Sent to the kitchen.')}>Send to the kitchen</Button>
          <Button onClick={() => setOpen('note')}>Note for the kitchen</Button>
          <Button onClick={() => void act('status', { status: 'ready' }, 'Marked ready.')}>Ready</Button>
          <Button onClick={() => void act('status', { status: 'served' }, 'Marked served.')}>Served</Button>
          <Button disabled={order.lines.reduce((n, l) => n + (l.sale ? 0 : l.qty), 0) < 2} onClick={() => setOpen('split')}>Split the bill</Button>
          <Button onClick={() => setOpen('merge')}>Merge a bill</Button>
          <Button variant="contained" color="success" disabled={placed || !unbilled} onClick={() => setOpen('bill')}>Bill</Button>
          <Button color="error" onClick={() => void act('status', { status: 'cancelled' }, 'Cancelled.')}>Cancel the order</Button>
        </Stack>
      )}
      {open === 'add' && <AddDialog order={order} onClose={close} done={reload} />}
      {open === 'note' && <NoteDialog order={order} onClose={close} done={reload} />}
      {open === 'split' && <SplitDialog order={order} onClose={close} done={(id) => void navigate(`${sectionPath(org.slug, 'orders')}/${id}`)} />}
      {open === 'merge' && <MergeDialog order={order} onClose={close} done={reload} />}
      {open === 'bill' && <Bill order={order} onClose={close} done={reload} />}
      {typeof open === 'object' && open !== null && <LineDialog order={order} line={open} onClose={close} done={reload} />}
    </Stack>
  );
}

export function OrderView({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const navigate = useNavigate();
  const state = useApi<Order>(desk.url(`orders/${id}`));
  return (
    <Page title="Order" actions={<Button onClick={() => void navigate(sectionPath(org.slug, 'orders'))}>Back</Button>}>
      <Loaded state={state}>{(o) => <Body order={o} reload={state.reload} />}</Loaded>
    </Page>
  );
}
