/** The orders of one seller, as the seller sees them (only their own lines and their share of the money) and as staff see them. The seller says packed or shipped, and books the shop's courier when the shop lets them. */
import { formatMoney, FormDialog, Loading, notifySuccess, Problem, type DataColumn, useApi, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useRef, useState } from 'react';
import { NO_ADDRESS } from '../api.ts';
import { addressSchema, AddressText, AskDialog, FormAddress, useShop, type Ask } from '../common.tsx';
import { ParcelCard } from '../orders/ParcelCard.tsx';
import { PARCEL_LABELS } from '../parcel.tsx';
import { AnswerList, plain } from '../programs/Answers.tsx';
import { AnswerButtons } from '../shipping/answers.tsx';
import { Heading, label, send, View, when } from './parts.tsx';
import type { SellerOrder } from './types.ts';

const ORDER_STATUS: Record<string, string> = { pending: 'Waiting for payment', paid: 'Paid', packed: 'Packed', shipped: 'Shipped', delivered: 'Delivered', cancelled: 'Cancelled' };
const PARTS: Record<string, string> = { packed: 'Packed', shipped: 'Shipped' };

const COLUMNS: Array<DataColumn<SellerOrder>> = plain([
  { field: 'number', header: 'Order', hideable: false },
  { field: 'customer', header: 'Deliver to' },
  { field: 'status', header: 'Order', render: (o) => label(ORDER_STATUS, o.status) },
  { field: 'fulfil', header: 'Your part', render: (o) => (o.fulfil ? label(PARTS, o.fulfil.status) : label({ waiting: 'Not started' }, 'waiting')) },
  { field: 'total', header: 'Your sales', align: 'right', render: (o) => formatMoney(o.total) },
  { field: 'commission', header: 'Shop commission', align: 'right', render: (o) => formatMoney(o.commission) },
  { field: 'payout', header: 'You get', align: 'right', render: (o) => formatMoney(o.payout) },
]);
const STAFF_COLUMNS = plain<SellerOrder>([...COLUMNS, { field: 'email', header: 'Buyer email' }]);

const SHIP: readonly Ask[] = [
  { key: 'status', label: 'What happened', kind: 'choice', required: true, options: [{ value: 'packed', label: 'Packed and ready' }, { value: 'shipped', label: 'Handed to the courier' }] },
  { key: 'courier', label: 'Courier', help: 'Left empty, the courier the shop approved for you.' },
  { key: 'tracking', label: 'Tracking number', help: 'Needed when it is handed over.' },
  { key: 'note', label: 'Note', kind: 'long' },
];

const STOP: readonly Ask[] = [{ key: 'note', label: 'Why', kind: 'long', required: true, help: 'The shop reads it.' }];
const moveSchema = y.object({ address: addressSchema() });

function MoveDialog({ order, path, onSaved, onClose }: Readonly<{ order: SellerOrder; path: string; onSaved: () => void; onClose: () => void }>) {
  const form = useSchemaForm(moveSchema, {
    defaultValues: { address: { ...NO_ADDRESS, ...order.delivery } },
    onSubmit: async ({ address }) => {
      await send(`${path}/address`, { address });
      notifySuccess('The address was changed.');
      onSaved();
      onClose();
    },
  });
  return <FormDialog title={`Where order ${order.number} goes`} form={form} onClose={onClose}><FormAddress name="address" group="Delivery address" /></FormDialog>;
}

/** One order; the seller can say what became of their part. */
function OrderView({ id, base, seller, onChanged, onClose }: Readonly<{ id: string; base: string; seller: boolean; onChanged: () => void; onClose: () => void }>) {
  const path = `${base}/${id}`;
  const [doing, setDoing] = useState<'ship' | 'move' | 'stop' | null>(null);
  const order = useApi<SellerOrder>(path);
  const close = () => setDoing(null);
  const saved = () => { order.reload(); onChanged(); };
  const o = order.data;
  if (order.error) return <Problem error={order.error} retry={order.reload} />;
  if (!o) return <Loading />;
  if (doing === 'move') return <MoveDialog order={o} path={path} onSaved={saved} onClose={close} />;
  if (doing === 'stop') {
    return (
      <AskDialog title={`Cancel order ${o.number}`} asks={STOP} submitLabel="Cancel the order" danger description="This cannot be undone. The shop gives back what was paid."
        onSubmit={async (v) => { await send(`${path}/cancel`, v); saved(); }} onClose={close} />
    );
  }
  if (doing === 'ship') {
    return (
      <AskDialog title={`Order ${o.number}`} asks={SHIP} start={{ status: 'packed' }} submitLabel="Save"
        onSubmit={async (v) => { await send(`${path}/ship`, v); saved(); }} onClose={close} />
    );
  }
  return (
    <View title={`Order ${o.number}`} onClose={onClose} actions={seller && <>
      {o.can?.cancel && <Button color="error" onClick={() => setDoing('stop')}>Cancel the order</Button>}
      {o.can?.address && <Button color="inherit" onClick={() => setDoing('move')}>Change the address</Button>}
      {o.canShip && !o.parcels?.some((p) => p.can.track) && <Button variant="contained" color="inherit" onClick={() => setDoing('ship')}>Packed or shipped</Button>}
    </>}>
      <Heading>Deliver to</Heading>
      <AddressText value={o.delivery} />
      <Heading>Lines</Heading>
      <ul>{o.lines.map((l) => <li key={`${l.product}-${l.sku}`}>{l.quantity} x {l.title} ({l.sku}): {formatMoney(l.total)}</li>)}</ul>
      <Heading>Your part</Heading>
      {o.fulfil
        ? <p>{label(PARTS, o.fulfil.status)} {o.fulfil.courier} {o.fulfil.tracking} {when(o.fulfil.at)} {o.fulfil.note}</p>
        : <p>{o.canShip ? 'Not packed yet.' : 'It cannot be sent yet: the order is not paid, or it was cancelled.'}</p>}
      {o.cod && <p>The buyer pays at the door.</p>}
      {o.parcels?.map((p) => (
        <ParcelCard<SellerOrder> key={p.n} path={path} query={`?n=${p.n}`} parcel={p} onChange={saved}
          words={{
            title: `Parcel ${p.number}`, labels: PARCEL_LABELS, booking: `The shop pays the courier, who fetches the parcel at ${p.warehouse}.`,
            callBack: `The courier does not fetch parcel ${p.number}. It can be booked again.`, none: 'A courier can be booked once the order is paid, or paid on delivery, until it is sent.',
          }}
          answers={<AnswerButtons<SellerOrder> id={id} path={path} n={p.n} number={p.number} onAnswered={saved} />} />
      ))}
    </View>
  );
}

/** `base` is `seller/orders` for a seller, `vendors/{id}/orders` for staff. */
export function OrderList({ base, seller }: Readonly<{ base: string; seller: boolean }>) {
  const { api } = useShop();
  const [open, setOpen] = useState<string | null>(null);
  const reload = useRef<(() => void) | null>(null);
  return (
    <>
      <AnswerList<SellerOrder, { items: SellerOrder[]; total: number }> status="" path={base} label="Orders" columns={seller ? COLUMNS : STAFF_COLUMNS} reload={reload} search="Search an order" empty="No orders with your products yet."
        onOpen={seller ? (o) => setOpen(o.id) : undefined} rowLabel={(o) => o.number} />
      {open && <OrderView id={open} base={`${api}/${base}`} seller={seller} onChanged={() => reload.current?.()} onClose={() => setOpen(null)} />}
    </>
  );
}
