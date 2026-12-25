/** Purchase orders: what was ordered from whom, a new one, and one order with what came of it. */
import {
  act, Card, Form, formatMoney, FormDate, FormDialog, FormMoney, FormNumber, FormRows, FormSelect, FormSubmit, FormSwitch, FormText, KeyValues, Loaded, moment, orgCurrency, Page, refTitle, Rows, rules, send, Side, useApi, useDesk, useFormScope, useOptions, useRecords, useSchemaForm, useWatch, y,
  type PortalRecord,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { OrderPage, StockItem } from './api.ts';
import { cash, Choice, itemOptions, many, num, quantity, text, useStock } from './common.tsx';
import { InvoiceRows } from './SupplierInvoices.tsx';

/** What orders can be in besides the organization's own currency. */
const CURRENCIES = ['INR', 'USD', 'EUR', 'GBP', 'AED', 'SGD', 'AUD', 'CAD', 'JPY', 'CNY'];
const twice = (lines: ReadonlyArray<{ item?: string }>) => new Set(lines.map((l) => l.item)).size < lines.length;
export const orderSchema = y.object({
  supplier: y.string().required('Choose the supplier.'), store: y.string().default(''), expectedOn: y.string().default(''), note: rules.text(2000),
  currency: y.string().default(''), rate: y.number().moreThan(0).max(1e6).test('rate', 'Write what one unit is worth in your currency.', (v, c) => !(c.parent as { currency?: string }).currency || v != null),
  lines: y.array().of(y.object({ item: y.string().required('Choose the item.'), quantity: quantity(), price: rules.money(), tax: y.number().min(0).max(100) })).required().min(1, 'Add an item.').test('twice', 'An item is there twice.', (l) => !twice(l)),
});
const blank = () => ({ item: '', quantity: '', price: '', tax: '' });

/** The currency, and its rate when it is another than the organization's own. */
function Currency() {
  const own = orgCurrency();
  const currency: string = useWatch({ control: useFormScope().control, name: 'currency' });
  return (
    <>
      <FormSelect name="currency" label="Prices are in" none={own} options={CURRENCIES.filter((c) => c !== own).map((value) => ({ value, label: value }))} />
      {currency && <FormNumber name="rate" label={`One ${currency} in ${own}`} required hint="For your stock and Finance." />}
    </>
  );
}

function New({ items }: Readonly<{ items: StockItem[] }>) {
  const { api, go } = useDesk('purchase-orders');
  const suppliers = useOptions('suppliers', 'name', { active: 'true' });
  const stores = useOptions('stores', 'name', { active: 'true' });
  const form = useSchemaForm(orderSchema, {
    defaultValues: { supplier: '', store: '', expectedOn: '', note: '', currency: '', rate: '', lines: [blank()] },
    onSubmit: async (v) => go(`/${(await send<OrderPage>('POST', api('orders'), v)).order.id}`),
  });
  return (
    <Page title="New purchase order" actions={<Button color="inherit" onClick={() => go('')}>All orders</Button>}>
      <Form form={form} label="New purchase order">
        <Side>
          <FormRows name="lines" label="Items" min={1} max={200} addLabel="Add an item" rowTitle={(_, i) => `Item ${i + 1}`} newRow={blank}>
            {(of) => (
              <Side>
                <FormSelect name={of('item')} label="Item" required options={itemOptions(items)} />
                <FormNumber name={of('quantity')} label="How much" required />
                <FormNumber name={of('price')} label="Price of one" hint="Without tax. Empty for what it cost until now." />
                <FormNumber name={of('tax')} label="Tax in percent" />
              </Side>
            )}
          </FormRows>
          <Card title="The order">
            <Stack spacing={2}>
              <FormSelect name="supplier" label="Supplier" required options={suppliers} />
              <FormSelect name="store" label="Goods come to" none="The main store" options={stores} />
              <Currency />
              <FormDate name="expectedOn" label="Should be here on" hint="Empty for the supplier’s usual days." />
              <FormText name="note" label="Note for the supplier" multiline />
              <FormSubmit>Save the draft</FormSubmit>
            </Stack>
          </Card>
        </Side>
      </Form>
    </Page>
  );
}

const came = y.object({ line: y.string().required(), quantity: y.number().min(0, 'Use 0 or more.').max(1e9), price: rules.money() });
export const receiveSchema = y.object({
  bill: rules.text(100), last: y.boolean().required(),
  lines: y.array().of(came).required().test('some', 'Write what came.', (l, c) => (c.parent as { last: boolean }).last || l.some((x) => (x.quantity ?? 0) > 0)),
});
const left = (l: PortalRecord) => Math.max(0, num(l, 'quantity') - num(l, 'received'));

function ReceiveDialog({ page, onDone, onClose }: Readonly<{ page: OrderPage; onDone: () => void; onClose: () => void }>) {
  const { api } = useDesk('purchase-orders');
  const { order, lines } = page;
  const form = useSchemaForm(receiveSchema, {
    defaultValues: { bill: text(order, 'bill'), last: false, lines: lines.map((l) => ({ line: l.id, quantity: String(left(l)), price: text(l, 'price') })) },
    onSubmit: async (v) => {
      await send('POST', api(`orders/${order.id}/receive`), { ...v, lines: v.lines.map((l) => ({ ...l, quantity: l.quantity ?? 0 })) });
      onDone();
    },
  });
  return (
    <FormDialog title="What came?" form={form} submitLabel="Take it in" maxWidth="md" onClose={onClose}>
      {lines.map((l, i) => (
        <Stack key={l.id} spacing={1}>
          <Typography>{`${text(l, 'label')}: ${many(num(l, 'received'), text(l, 'unit'))} of ${many(num(l, 'quantity'), text(l, 'unit'))} came`}</Typography>
          <Side><FormNumber name={`lines.${i}.quantity`} label={`Came now: ${text(l, 'label')}`} /><FormMoney name={`lines.${i}.price`} label={`Price of one: ${text(l, 'label')}`} currency={text(order, 'currency') || undefined} /></Side>
        </Stack>
      ))}
      <FormText name="bill" label="Number on the bill" />
      <FormSwitch name="last" label="Nothing more comes" hint="The order is over, also when something is missing." />
    </FormDialog>
  );
}

function One({ page, reload }: Readonly<{ page: OrderPage; reload: () => void }>) {
  const { api, boss, go, open } = useDesk('purchase-orders');
  const [take, setTake] = useState(false);
  const { order, lines, invoices } = page;
  const status = text(order, 'status');
  const post = (what: string, say: string) => void act(() => send('POST', api(`orders/${order.id}/${what}`)), say).then((worked) => { if (worked) reload(); });
  return (
    <Page
      title={`Purchase order ${text(order, 'number')}`} description={text(order, 'supplierName')}
      actions={
        <>
          <Button color="inherit" onClick={() => go('')}>All orders</Button>
          {['draft', 'sent'].includes(status) && <Button color="error" disabled={!boss} onClick={() => post('cancel', 'It is cancelled.')}>Cancel the order</Button>}
          {status === 'draft' && <Button variant="contained" disabled={!boss} onClick={() => post('send', 'It is sent.')}>Send to the supplier</Button>}
          {['sent', 'partly'].includes(status) && <Button variant="contained" onClick={() => setTake(true)}>Goods came</Button>}
        </>
      }
    >
      <Side>
        <Card title="Items">
          <Rows
            label="Items" empty="No items." rows={lines} id={(l) => l.id}
            columns={[
              { label: 'Item', cell: (l) => text(l, 'label') }, { label: 'Ordered', cell: (l) => many(num(l, 'quantity'), text(l, 'unit')), end: true }, { label: 'Came', cell: (l) => many(num(l, 'received'), text(l, 'unit')), end: true },
              { label: 'Price of one', cell: (l) => cash(l, 'price', order), end: true }, { label: 'Tax', cell: (l) => `${num(l, 'tax')} %`, end: true }, { label: 'Total', cell: (l) => cash(l, 'total', order), end: true },
            ]}
          />
        </Card>
        <Card title="The order" action={<Choice module="purchase-orders" value={status} />}>
          <KeyValues items={[
            ['Goods come to', refTitle(order, 'store')], ['Total', cash(order, 'total')], ['Tax in it', cash(order, 'tax')], ['Worth of what came', formatMoney(num(order, 'received'))], ['Should be here on', text(order, 'expectedOn')],
            ['Sent', order.values.sentAt ? moment(text(order, 'sentAt')) : ''], ['Finished on', text(order, 'receivedOn')], ['Bill', text(order, 'bill')], ['Note', text(order, 'note')],
          ]} />
        </Card>
        <Card title="What the supplier says">
          <KeyValues items={[
            ['Confirmed', order.values.confirmedAt ? `${moment(text(order, 'confirmedAt'))}, ${text(order, 'confirmedBy')}` : 'Not yet'], ['They expect it on', text(order, 'promisedOn')], ['Their note', text(order, 'supplierNote')],
          ]} />
        </Card>
        <Card title="Invoices of the supplier"><InvoiceRows label="Invoices" empty="None was sent yet." rows={invoices} onOpen={(i) => open('supplier-invoices', `/${i.id}`)} /></Card>
      </Side>
      {take && <ReceiveDialog page={page} onDone={() => { setTake(false); reload(); }} onClose={() => setTake(false)} />}
    </Page>
  );
}

function Order({ id }: Readonly<{ id: string }>) {
  const state = useApi<OrderPage>(useDesk('purchase-orders').api(`orders/${id}`));
  return <Loaded state={state}>{(page) => <One page={page} reload={state.reload} />}</Loaded>;
}

function List({ title }: Readonly<{ title: string }>) {
  const { api, go } = useDesk('purchase-orders');
  const { items, reload } = useRecords('purchase-orders');
  const refill = () => void act(() => send('POST', api('orders/refill')), 'The drafts are ready. Look at them and send them.').then(reload);
  return (
    <Page
      title={title} description="What runs low becomes a draft for its supplier; an owner or admin sends it."
      actions={<><Button color="inherit" variant="outlined" onClick={refill}>Order what runs low</Button><Button variant="contained" onClick={() => go('/new')}>New order</Button></>}
    >
      <Card title={title}>
        <Rows
          label={title} empty="Nothing was ordered yet." rows={items} id={(o) => o.id} onOpen={(o) => go(`/${o.id}`)}
          columns={[
            { label: 'Number', cell: (o) => text(o, 'number') }, { label: 'Supplier', cell: (o) => text(o, 'supplierName') }, { label: 'Status', cell: (o) => <Choice module="purchase-orders" value={o.values.status} /> },
            { label: 'Should be here on', cell: (o) => text(o, 'expectedOn') }, { label: 'Items', cell: (o) => num(o, 'lines'), end: true }, { label: 'Total', cell: (o) => cash(o, 'total'), end: true },
          ]}
        />
      </Card>
    </Page>
  );
}

function NewOrder() {
  return <Loaded state={useStock()}>{({ items }) => <New items={items} />}</Loaded>;
}

export function Orders({ title }: Readonly<{ title: string }>) {
  const { parts: [id] } = useDesk('purchase-orders');
  if (id === 'new') return <NewOrder />;
  return id ? <Order key={id} id={id} /> : <List title={title} />;
}
