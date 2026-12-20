/** The page of one order: what was bought, its money, where it goes, what happened, and what can be done next. */
import { ActionButton, Card, DetailHero, DetailPage, Empty, formatDateTime, formatMoney, ScrollBox, StatTile, StatusChip, useApi, useChoices, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num, parcelsOf, text, yes, type Order, type OrderAction } from '../api.ts';
import { AddressText, ChoiceChip, Facts, Photo, RecordLink, Timeline, useSection, useShop } from '../common.tsx';
import { ONLINE_LABELS } from '../labels.ts';
import { Chip } from '../programs/Answers.tsx';
import { OpenReturn } from '../returns/OpenReturn.tsx';
import { Invoice } from './Invoice.tsx';
import { OrderDialog, type Open } from './OrderDialogs.tsx';
import { OrderParcel } from './ParcelCard.tsx';
import { Totals } from './Totals.tsx';

/** The buttons of an order, in the order they are used: the action the server allows, its dialog and its name. */
const BUTTONS: Array<[OrderAction, Open, string]> = [
  ['pay', 'pay', 'Add payment'], ['pack', 'pack', 'Mark packed'], ['ship', 'ship', 'Send'], ['deliver', 'deliver', 'Mark delivered'],
  ['track', 'track', 'Tracking'], ['contact', 'contact', 'Edit details'], ['refund', 'refund', 'Refund'], ['cancel', 'cancel', 'Cancel order'],
];

function Lines({ order }: Readonly<{ order: Order }>) {
  return (
    <Card title="Products">
      <ScrollBox label="Products">
        <Table size="small" aria-label="Products">
          <TableHead><TableRow><TableCell>Product</TableCell><TableCell align="right">Pieces</TableCell><TableCell align="right">Price</TableCell><TableCell align="right">Amount</TableCell></TableRow></TableHead>
          <TableBody>
            {order.lines.map((l) => (
              <TableRow key={l.variant}>
                <TableCell>
                  <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                    <Photo id={l.image} />
                    <Box><RecordLink section="products" id={l.product}>{l.title}</RecordLink><Typography variant="caption" color="text.secondary" component="div">{l.sku}</Typography></Box>
                  </Stack>
                </TableCell>
                <TableCell align="right">{l.quantity}</TableCell>
                <TableCell align="right">{formatMoney(l.price)}</TableCell>
                <TableCell align="right">{formatMoney(l.gross)}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </ScrollBox>
      <Box sx={{ maxWidth: 340, ml: 'auto', mt: 1.5 }}>
        <Totals of={order} paid={num(order.record, 'paid')} refunded={num(order.record, 'refunded')} due={num(order.record, 'due')} />
      </Box>
    </Card>
  );
}

function Payments({ payments }: Readonly<{ payments: PortalRecord[] }>) {
  const methods = useChoices('payments', 'method');
  return (
    <Card title="Payments">
      {payments.length === 0 && <Empty>No money came in yet.</Empty>}
      {payments.map((p) => (
        <Box key={p.id} sx={{ py: 0.75, borderBottom: 1, borderColor: 'divider', '&:last-child': { borderBottom: 0 } }}>
          <Stack direction="row" sx={{ justifyContent: 'space-between' }}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{text(p, 'kind') === 'refund' ? 'Given back' : 'Received'}</Typography>
            <Typography variant="body2">{formatMoney(num(p, 'amount'))}</Typography>
          </Stack>
          <Typography variant="caption" color="text.secondary">
            {[methods.label(p.values.method), text(p, 'reference'), formatDateTime(p.createdAt), p.createdBy].filter(Boolean).join(' · ')}
          </Typography>
        </Box>
      ))}
    </Card>
  );
}

/** Every try to pay it at the gateway, and the refunds through it. */
function Online({ tries }: Readonly<{ tries: Order['online'] }>) {
  return (
    <Card title="Paid online">
      {tries.map((t) => (
        <Stack key={t.id} direction="row" spacing={1} sx={{ alignItems: 'center', py: 0.5, flexWrap: 'wrap' }}>
          <RecordLink section="online" id={t.id}>{`${t.kind === 'refund' ? 'Refund' : 'Payment'} of ${formatMoney(t.amount, t.currency)}`}</RecordLink>
          <Chip labels={ONLINE_LABELS} value={t.status} />
        </Stack>
      ))}
    </Card>
  );
}

function Returns({ returns }: Readonly<{ returns: PortalRecord[] }>) {
  return (
    <Card title="Returns">
      {returns.map((r) => (
        <Stack key={r.id} direction="row" spacing={1} sx={{ alignItems: 'center', py: 0.5 }}>
          <RecordLink section="returns" id={r.id}>{text(r, 'number')}</RecordLink>
          <ChoiceChip module="returns" field="status" value={r.values.status} />
        </Stack>
      ))}
    </Card>
  );
}

function Delivery({ order }: Readonly<{ order: Order }>) {
  const { record } = order;
  const couriers = useChoices('orders', 'courier');
  const url = text(record, 'trackingUrl');
  const number = text(record, 'trackingNumber');
  return (
    <Facts title="Delivery" columns={1} items={[
      ['Address', <AddressText key="to" value={order.delivery} />],
      ['Bill to', order.billing && <AddressText key="bill" value={order.billing} />],
      ['Courier', couriers.label(record.values.courier)],
      ['Tracking', url ? <Link key="track" href={url} target="_blank" rel="noopener noreferrer">{number || 'Follow the parcel'}</Link> : number],
      ['Sent', record.values.shippedAt ? formatDateTime(text(record, 'shippedAt')) : ''],
      ['Delivered', record.values.deliveredAt ? formatDateTime(text(record, 'deliveredAt')) : ''],
    ]} />
  );
}

function Buyer({ record, coupon }: Readonly<{ record: PortalRecord; coupon: boolean }>) {
  const channels = useChoices('orders', 'channel');
  const reasons = useChoices('orders', 'cancelReason');
  const customer = text(record, 'customer');
  const name = text(record, 'customerName');
  const email = text(record, 'email');
  return (
    <Facts title="Customer" columns={1} items={[
      ['Name', customer ? <RecordLink key="who" section="customers" id={customer}>{name}</RecordLink> : name],
      ['Email', email && <Link key="mail" href={`mailto:${email}`}>{email}</Link>],
      ['Phone', text(record, 'phone')],
      ['Sold through', channels.label(record.values.channel)],
      ['Reference', text(record, 'reference')],
      [coupon ? 'Coupon' : 'Discount code', text(record, 'discountCode')],
      ['Cancelled because', reasons.label(record.values.cancelReason)],
      ['Note', text(record, 'note')],
    ]} />
  );
}

export function OrderView({ id }: Readonly<{ id: string }>) {
  const { api, manager } = useShop();
  const { base, go } = useSection('orders');
  const loaded = useApi<Order>(`${api}/orders/${encodeURIComponent(id)}`);
  const [changed, setChanged] = useState<Order | null>(null);
  const [open, setOpen] = useState<Open | 'return' | 'invoice' | 'slip' | null>(null);
  const order = changed ?? loaded.data;
  const close = () => setOpen(null);
  if (!order) return <DetailPage backTo={base} backLabel="Orders" hero={null} loading={!loaded.error} error={loaded.error} onRetry={loaded.reload} />;

  const { record, actions } = order;
  const late = actions.lateReturn && manager;
  const buttons = BUTTONS.filter(([action]) => actions[action] && (action !== 'refund' || manager));
  return (
    <DetailPage backTo={base} backLabel="Orders" hero={(
      <DetailHero title={text(record, 'number')} subtitle={`${text(record, 'customerName')} · ${formatDateTime(record.createdAt)}`}
        chips={<>
          <ChoiceChip module="orders" field="status" value={record.values.status} />
          <ChoiceChip module="orders" field="paymentStatus" value={record.values.paymentStatus} />
          {yes(record, 'payOnDelivery') && <StatusChip label="Pay on delivery" />}
          {order.test && <StatusChip label="Test order" tone="warn" />}
          {order.fromShopPage && <StatusChip label="From the shop page" />}
          {order.subscription && <RecordLink section="subscriptions" id={order.subscription}>Subscription</RecordLink>}
        </>}
        actions={<>
          {actions.change && <ActionButton label="Change order" onClick={() => go(`/${record.id}/edit`)} />}
          {buttons.map(([action, dialog, label]) => <ActionButton key={action} label={label} onClick={() => setOpen(dialog)} />)}
          {(actions.return || late) && <ActionButton label={late ? 'Open a late return' : 'Open a return'} onClick={() => setOpen('return')} />}
          <ActionButton label="Add note" onClick={() => setOpen('note')} />
          <ActionButton label="Invoice" onClick={() => setOpen('invoice')} />
          <ActionButton label="Packing slip" onClick={() => setOpen('slip')} />
        </>}
        stats={<>
          <StatTile label="Total" value={formatMoney(order.total)} />
          <StatTile label="Still to pay" value={formatMoney(num(record, 'due'))} />
          {order.creditUsed > 0 && <StatTile label="Paid with store credit" value={formatMoney(order.creditUsed)} />}
          <StatTile label="Pieces" value={num(record, 'units')} />
          {order.pointsEarned > 0 && <StatTile label="Points earned" value={order.pointsEarned} />}
        </>} />
    )} side={<><Buyer record={record} coupon={order.coupon !== null} /><Delivery order={order} />{parcelsOf(order).map((p) => <OrderParcel key={p.n} order={order} parcel={p} onChange={setChanged} />)}<Payments payments={order.payments} />{order.online.length > 0 && <Online tries={order.online} />}{order.returns.length > 0 && <Returns returns={order.returns} />}</>}>
      {order.waitsUntil && <Alert severity="info">The customer is paying this order online. It counts once the money is there; if that does not happen until {formatDateTime(order.waitsUntil)}, it is cancelled and its products are free again.</Alert>}
      {order.refunding > 0 && <Alert severity="info">{formatMoney(order.refunding)} is on its way back through the gateway.</Alert>}
      <Lines order={order} />
      <Card title="History"><Timeline events={order.events} /></Card>
      {open === 'invoice' || open === 'slip' ? <Invoice order={order} kind={open} onClose={close} /> : null}
      {open === 'return' && <OpenReturn order={order} late={late} onClose={close} />}
      {open && open !== 'return' && open !== 'invoice' && open !== 'slip' && <OrderDialog open={open} order={order} onSaved={setChanged} onClose={close} />}
    </DetailPage>
  );
}
