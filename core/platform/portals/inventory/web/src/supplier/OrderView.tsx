/** One order as its supplier sees it: the items, a word that it is taken, and the invoices for it. */
import { ApiError, Card, FormDate, FormDialog, formatMoney, FormText, KeyValues, Loaded, moment, notifySuccess, Page, Rows, rules, send, StatusChip, useApi, useSchemaForm, y, type Tone } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useEffect, useState } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import type { Order, OrderPage } from './api.ts';
import { Invoices, SendInvoice } from './Invoices.tsx';

/** How an order stands, in the supplier's words. */
export function orderStatus(o: Order): { label: string; tone: Tone } {
  if (o.status === 'sent') return o.confirmedAt ? { label: 'Confirmed', tone: 'info' } : { label: 'New', tone: 'warn' };
  if (o.status === 'partly') return { label: 'Partly delivered', tone: 'info' };
  return o.status === 'received' ? { label: 'Delivered', tone: 'good' } : { label: 'Cancelled', tone: 'bad' };
}

const confirmSchema = y.object({ expectedOn: rules.day(), note: rules.text(2000) });

function Confirm({ api, order, onDone, onClose }: Readonly<{ api: string; order: OrderPage['order']; onDone: () => void; onClose: () => void }>) {
  const form = useSchemaForm(confirmSchema, {
    defaultValues: { expectedOn: order.promisedOn ?? '', note: order.supplierNote ?? '' },
    onSubmit: async (v) => { await send('POST', `${api}/orders/${order.id}/confirm`, v); onDone(); },
  });
  return (
    <FormDialog title={`Confirm ${order.number}`} form={form} submitLabel="Confirm the order" onClose={onClose}>
      <FormDate name="expectedOn" label="You deliver on" hint={`Empty for the day they want it: ${order.expectedOn}.`} />
      <FormText name="note" label="Note" multiline />
    </FormDialog>
  );
}

function One({ api, page, onChange }: Readonly<{ api: string; page: OrderPage; onChange: () => void }>) {
  const navigate = useNavigate();
  const [ask, setAsk] = useState<'confirm' | 'invoice' | null>(null);
  const { order, lines, invoices } = page;
  const money = (amount: number | null) => formatMoney(amount ?? 0, order.currency);
  const dialog = { api, order, onClose: () => setAsk(null) };
  const done = (say: string) => () => { setAsk(null); notifySuccess(say); onChange(); };
  return (
    <Page
      title={`Order ${order.number}`}
      actions={
        <>
          <Button color="inherit" onClick={() => void navigate('/')}>All orders</Button>
          {order.status !== 'cancelled' && <Button color="inherit" variant="outlined" onClick={() => setAsk('invoice')}>Send an invoice</Button>}
          {['sent', 'partly'].includes(order.status) && <Button variant={order.confirmedAt ? 'outlined' : 'contained'} onClick={() => setAsk('confirm')}>{order.confirmedAt ? 'Change the day or note' : 'Confirm the order'}</Button>}
        </>
      }
    >
      <Card title="The order" action={<StatusChip {...orderStatus(order)} />}>
        <KeyValues items={[
          ['Deliver to', order.place], ['Wanted on', order.expectedOn], ['Total', money(order.total)], ['Tax in it', money(order.tax)], ['Note', order.note],
          ['Confirmed', order.confirmedAt && `${moment(order.confirmedAt)}, ${order.confirmedBy}`], ['You deliver on', order.promisedOn], ['Your note', order.supplierNote],
        ]} />
      </Card>
      <Card title="Items">
        <Rows
          label="Items" empty="No items." rows={lines} id={(l) => l.id}
          columns={[
            { label: 'Item', cell: (l) => l.label }, { label: 'Ordered', cell: (l) => `${l.quantity} ${l.unit}`, end: true }, { label: 'Delivered', cell: (l) => `${l.received} ${l.unit}`, end: true },
            { label: 'Price of one', cell: (l) => money(l.price), end: true }, { label: 'Tax', cell: (l) => `${l.tax ?? 0} %`, end: true }, { label: 'Total without tax', cell: (l) => money(l.total), end: true },
          ]}
        />
      </Card>
      <Card title="Your invoices"><Invoices api={api} invoices={invoices} /></Card>
      {ask === 'confirm' && <Confirm {...dialog} onDone={done('The order is confirmed.')} />}
      {ask === 'invoice' && <SendInvoice {...dialog} onDone={done('The invoice is sent.')} />}
    </Page>
  );
}

export function OrderView({ api, onChange }: Readonly<{ api: string; onChange: () => void }>) {
  const { id } = useParams();
  const state = useApi<OrderPage>(`${api}/orders/${id}`);
  const out = state.error instanceof ApiError && state.error.status === 401;
  useEffect(() => { if (out) onChange(); }, [out, onChange]);
  return <Loaded state={state}>{(page) => <One api={api} page={page} onChange={() => { state.reload(); onChange(); }} />}</Loaded>;
}
