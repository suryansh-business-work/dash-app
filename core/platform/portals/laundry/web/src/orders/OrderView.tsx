/** One order: who brought it, its pieces and where each is, the money, and what the counter can do with it. */
import { Card, KeyValues, useApi, useConfirm } from '@dashapp/platform-ui';
import ArrowBack from '@mui/icons-material/ArrowBack';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { Handed, OrderPage } from '../api.ts';
import { attempt, Choice, Loaded, moment, money, Page, refTitle, Rows, send, Side, useDesk } from '../common.tsx';
import { labelsOf, TagSheet, useCatalogue } from '../TagSheet.tsx';
import { CancelDialog, EditDialog, PayDialog } from './OrderDialogs.tsx';

type Open = 'pay' | 'edit' | 'cancel' | 'tags' | null;
const CLOSED = ['cancelled', 'delivered'];

function Order({ page, reload }: Readonly<{ page: OrderPage; reload: () => void }>) {
  const { api, boss, go } = useDesk('orders');
  const confirm = useConfirm();
  const cat = useCatalogue();
  const [open, setOpen] = useState<Open>(null);
  const { order, items, payments } = page;
  const o = order.values;
  const live = !CLOSED.includes(o.status);
  const done = () => { setOpen(null); reload(); };

  const handOver = async () => {
    let unpaidOk = false;
    if (o.due > 0 && boss) {
      unpaidOk = await confirm({ title: 'Hand over without payment?', message: `${money(o.due)} is still to pay.`, confirmLabel: 'Hand over' });
      if (!unpaidOk) return;
    }
    const worked = await attempt(() => send<Handed>('POST', api(`orders/${order.id}/handover`), { unpaidOk }), 'The ready pieces are handed over.');
    if (worked) reload();
  };

  return (
    <Page
      title={`Order ${o.number}`}
      description={[o.customerName, o.phone].filter(Boolean).join(', ')}
      actions={<Button color="inherit" startIcon={<ArrowBack />} onClick={() => go('')}>All orders</Button>}
    >
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        {live && o.due > 0 && <Button variant="contained" color="inherit" onClick={() => setOpen('pay')}>Take money</Button>}
        {live && <Button variant="outlined" color="inherit" onClick={() => void handOver()}>Hand over</Button>}
        {live && <Button variant="outlined" color="inherit" onClick={() => setOpen('edit')}>Change</Button>}
        <Button variant="outlined" color="inherit" onClick={() => setOpen(open === 'tags' ? null : 'tags')}>{open === 'tags' ? 'Hide tags' : 'Tags'}</Button>
        {live && <Button variant="outlined" color="error" onClick={() => setOpen('cancel')}>Cancel the order</Button>}
      </Stack>
      {open === 'tags' && <Card title="Tags"><TagSheet labels={labelsOf(order, items, cat)} /></Card>}
      <Side>
        <Card title="Order">
          <KeyValues items={[
            ['Status', <Choice key="s" module="orders" field="status" value={o.status} />], ['Branch', refTitle(order, 'branch')], ['Pieces', o.pieces], ['Express', o.express ? 'Yes' : 'No'],
            ['Ready by', moment(o.dueAt)], ['Deliver at', moment(o.deliveryAt)], ['Address', o.address], ['Tracking code', o.trackCode], ['Notes', o.notes],
          ]} />
        </Card>
        <Card title="Money">
          <KeyValues items={[
            ['Payment', <Choice key="p" module="orders" field="payment" value={o.payment} />], ['Subtotal', money(o.subtotal)], ['Package pays', money(o.quotaValue)],
            ['Discount', money(o.discount)], ['Total', money(o.total)], ['Paid', money(o.paid)], ['To pay', money(o.due)],
          ]} />
        </Card>
      </Side>
      <Card title="Pieces">
        <Rows
          label="Pieces" empty="No pieces yet." rows={items} id={(i) => i.id} onOpen={(i) => go(`?tag=${encodeURIComponent(i.values.tag)}`, 'scan')}
          columns={[
            { label: 'Tag', cell: (i) => i.values.tag },
            { label: 'Garment', cell: (i) => refTitle(i, 'garment') },
            { label: 'Service', cell: (i) => refTitle(i, 'service') },
            { label: 'Stage', cell: (i) => <Choice value={i.values.stage} /> },
            { label: 'Price', cell: (i) => money(i.values.price), end: true },
          ]}
        />
      </Card>
      <Card title="Payments">
        <Rows
          label="Payments" empty="Nothing paid yet." rows={payments} id={(p) => `${p.at}${p.amount}`}
          columns={[
            { label: 'When', cell: (p) => moment(p.at) }, { label: 'How', cell: (p) => p.method }, { label: 'Taken by', cell: (p) => p.by },
            { label: 'Amount', cell: (p) => money(p.amount), end: true },
          ]}
        />
      </Card>
      {open === 'pay' && <PayDialog order={order} onClose={() => setOpen(null)} onDone={done} />}
      {open === 'edit' && <EditDialog order={order} onClose={() => setOpen(null)} onDone={done} />}
      {open === 'cancel' && <CancelDialog order={order} onClose={() => setOpen(null)} onDone={done} />}
    </Page>
  );
}

export function OrderView({ id }: Readonly<{ id: string }>) {
  const { api } = useDesk('orders');
  const state = useApi<OrderPage>(api(`orders/${id}`));
  return <Loaded state={state}>{(page) => <Order page={page} reload={state.reload} />}</Loaded>;
}
