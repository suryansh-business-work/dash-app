/** The desk of gift card orders: the cards bought, given or printed together, how they go out (email or paper) and where that stands; an order's emailed cards can be sent again, and a courier can take those on paper. */
import { formatDateTime, formatMoney, request, SectionHeader, useApi, useConfirm, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import type { Address, Parcel } from '../api.ts';
import { AddressText, Loaded, RecordLink, useShop } from '../common.tsx';
import { GIFT_LABELS } from '../labels.ts';
import { ParcelCard, type ParcelWords } from '../orders/ParcelCard.tsx';
import { PARCEL_LABELS } from '../parcel.tsx';
import { label, StatusTabs, sure, View } from '../vendors/parts.tsx';
import { AnswerList, Chip, plain } from './Answers.tsx';

export type GiftOrder = {
  id: string; purchase: string; createdAt: string; fromName: string; fromEmail: string; cards: number; amount: number; paid: boolean; method: string | null;
  delivery: 'email' | 'print' | 'mixed'; status: string; sendOn: string | null; to: string;
};
type OrderCard = { id: string; number: string; amount: number; status: string; toName: string; toEmail: string; last4: string | null; delivery: string; delivered: string; sendOn: string | null };
/** The envelope with the cards on paper: where it goes and who hears about it. */
export type GiftParcel = Omit<Parcel, 'n' | 'lines' | 'warehouse'> & { to: Address; email: string };
type OrderView = GiftOrder & { items: OrderCard[]; canResend: boolean; parcel: GiftParcel | null };

export const ORDER_STATUS: Record<string, string> = { waiting: 'Waiting for payment', scheduled: 'Goes out later', sent: 'Sent', printed: 'Printed, not sold', sold: 'Sold on paper', cancelled: 'Cancelled', mixed: 'Mixed' };
const DELIVERY: Record<string, string> = { email: 'By email', print: 'On paper', mixed: 'Email and paper' };

const COLUMNS: Array<DataColumn<GiftOrder>> = plain([
  { field: 'purchase', header: 'Order', hideable: false },
  { field: 'fromName', header: 'From', render: (o) => o.fromName || o.fromEmail || 'The shop' },
  { field: 'to', header: 'For' },
  { field: 'cards', header: 'Cards', align: 'right' },
  { field: 'amount', header: 'Amount', align: 'right', render: (o) => formatMoney(o.amount) },
  { field: 'delivery', header: 'Goes out', render: (o) => DELIVERY[o.delivery] },
  { field: 'status', header: 'Status', render: (o) => label(ORDER_STATUS, o.status) },
  { field: 'createdAt', header: 'Made', render: (o) => formatDateTime(o.createdAt) },
]);

/** The courier that takes the cards on paper to somebody. */
const POST: ParcelWords = {
  title: 'Courier', labels: PARCEL_LABELS, booking: 'The courier fetches the cards at the shop.', callBack: 'The courier does not take the cards. They stay sold and a courier can be booked again.',
  none: 'A courier can be booked once every card on paper is sold.',
};

function OrderDialog({ purchase, onChanged, onClose }: Readonly<{ purchase: string; onChanged: () => void; onClose: () => void }>) {
  const { api, manager } = useShop();
  const confirm = useConfirm();
  const path = `${api}/gift-card-orders/${encodeURIComponent(purchase)}`;
  const state = useApi<OrderView>(path);
  const [changed, setChanged] = useState<OrderView | null>(null);
  const resend = async () => {
    const done = await sure(confirm, { title: 'Send the codes again?', message: 'Every emailed card of this order gets a new code; the codes sent before stop working.', confirmLabel: 'Send again' },
      () => request(`${path}/resend`, { method: 'POST', body: {} }), 'The codes are on their way.');
    if (done) { setChanged(null); state.reload(); onChanged(); }
  };
  return (
    <Loaded state={changed ? { ...state, data: changed } : state}>
      {(o) => (
        <View title={`Gift card order ${o.purchase}`} onClose={onClose} actions={manager && o.canResend ? <Button color="inherit" onClick={() => void resend()}>Send the codes again</Button> : null}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            {label(ORDER_STATUS, o.status)}
            <Typography variant="body2">{DELIVERY[o.delivery]} · {o.cards} cards · {formatMoney(o.amount)} · {o.paid ? `paid (${o.method})` : 'not paid'}</Typography>
          </Stack>
          <Typography variant="body2">From {o.fromName || 'the shop'}{o.fromEmail ? ` (${o.fromEmail})` : ''}{o.sendOn ? `, goes out on ${o.sendOn}` : ''}</Typography>
          <ul>
            {o.items.map((c) => (
              <li key={c.id}>
                <RecordLink section="gift-cards" id={c.id}>{c.number}</RecordLink> {formatMoney(c.amount)} {c.delivery === 'email' ? `to ${c.toName || c.toEmail} (${c.toEmail})` : 'on paper'}
                {c.last4 && `, code ends ${c.last4}`} <Chip labels={ORDER_STATUS} value={c.delivered} /> <Chip labels={GIFT_LABELS} value={c.status} />
              </li>
            ))}
          </ul>
          {o.parcel && (
            <ParcelCard<OrderView> path={path} parcel={{ ...o.parcel, n: 1, lines: [], warehouse: '' }} words={POST} onChange={setChanged}
              asked={{ start: o.parcel.to, group: 'Where the cards go', size: 'Weigh and measure the packed envelope.', email: { start: o.parcel.email, help: 'Who hears that the cards are on their way. Leave it empty for nobody.' } }}
              about={o.parcel.status && <AddressText value={o.parcel.to} />} />
          )}
        </View>
      )}
    </Loaded>
  );
}

export function GiftOrders({ onBack }: Readonly<{ onBack: () => void }>) {
  const [open, setOpen] = useState<string | null>(null);
  const reload = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title="Gift card orders" description="The cards bought, given or printed together, and how they reach their people." actions={<Button color="inherit" onClick={onBack}>All gift cards</Button>} />
      <StatusTabs name="Gift card orders by status" statuses={ORDER_STATUS}>
        {(status) => <AnswerList<GiftOrder, { items: GiftOrder[]; total: number }> key={status} status={status} path="gift-card-orders" label="Gift card orders" columns={COLUMNS} reload={reload}
          search="Search order, name or email" empty="No gift card orders here." onOpen={(o) => setOpen(o.purchase)} rowLabel={(o) => o.purchase} />}
      </StatusTabs>
      {open && <OrderDialog purchase={open} onChanged={() => reload.current?.()} onClose={() => setOpen(null)} />}
    </Stack>
  );
}
