/** The orders of one seller, as the seller sees them (only their own lines and their share of the money) and as staff see them. The seller says packed or shipped. */
import { formatMoney, Loading, Problem, type DataColumn, useApi } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useRef, useState } from 'react';
import { AddressText, AskDialog, useShop, type Ask } from '../common.tsx';
import { AnswerList, plain } from '../programs/Answers.tsx';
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

/** One order; the seller can say what became of their part. */
function OrderView({ id, base, seller, onChanged, onClose }: Readonly<{ id: string; base: string; seller: boolean; onChanged: () => void; onClose: () => void }>) {
  const order = useApi<SellerOrder>(`${base}/${id}`);
  const [ship, setShip] = useState(false);
  const o = order.data;
  if (order.error) return <Problem error={order.error} retry={order.reload} />;
  if (!o) return <Loading />;
  if (ship) {
    return (
      <AskDialog title={`Order ${o.number}`} asks={SHIP} start={{ status: 'packed' }} submitLabel="Save"
        onSubmit={async (v) => { await send(`${base}/${id}/ship`, v); order.reload(); onChanged(); }} onClose={() => setShip(false)} />
    );
  }
  return (
    <View title={`Order ${o.number}`} onClose={onClose} actions={seller && o.canShip && <Button variant="contained" color="inherit" onClick={() => setShip(true)}>Packed or shipped</Button>}>
      <Heading>Deliver to</Heading>
      <AddressText value={o.delivery} />
      <Heading>Lines</Heading>
      <ul>{o.lines.map((l) => <li key={`${l.product}-${l.sku}`}>{l.quantity} x {l.title} ({l.sku}): {formatMoney(l.total)}</li>)}</ul>
      <Heading>Your part</Heading>
      {o.fulfil
        ? <p>{label(PARTS, o.fulfil.status)} {o.fulfil.courier} {o.fulfil.tracking} {when(o.fulfil.at)} {o.fulfil.note}</p>
        : <p>{o.canShip ? 'Not packed yet.' : 'It cannot be sent yet: the order is not paid, or it was cancelled.'}</p>}
      {o.cod && <p>The buyer pays at the door.</p>}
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
