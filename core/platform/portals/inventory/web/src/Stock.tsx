/** Stock: every item with how much there is, and one item with its stores, its movements and what can be done with it. */
import {
  Card, formatMoney, FormDialog, FormMoney, FormNumber, FormSelect, FormText, KeyValues, Loaded, moment, Page, Picker, refTitle, Rows, rules, send, Side, Stat, StatusChip, useApi, useChoices, useDesk, useFormScope, useOptions, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import type { ItemPage, StockItem } from './api.ts';
import { change, Choice, many, num, quantity, text, useStock } from './common.tsx';

const KINDS = ['received', 'used', 'sold', 'wasted', 'returned'];

export const moveSchema = y.object({
  kind: y.string().required(), store: y.string().required('Choose the store.'), quantity: quantity(), cost: rules.money(),
  note: rules.text(500).when('kind', { is: 'wasted', then: (s) => s.required('Say what happened.') }),
});
export const transferSchema = y.object({
  from: y.string().required('Choose the store.'), quantity: quantity(), note: rules.text(500),
  to: y.string().required('Choose the store.').test('other', 'Choose another store.', (v, c) => v !== (c.parent as { from: string }).from),
});

type Ask = Readonly<{ page: ItemPage; onDone: () => void; onClose: () => void }>;

function CostField() {
  return useFormScope().watch('kind') === 'received' ? <FormMoney name="cost" label="Cost of one" hint="Empty for what it cost until now." /> : null;
}

/** The store that has most of it stands there first. */
const fullest = ({ levels }: ItemPage) => [...levels].sort((a, b) => num(b, 'quantity') - num(a, 'quantity')).map((l) => text(l, 'store'))[0] ?? '';

function MoveDialog({ page, onDone, onClose }: Ask) {
  const { api } = useDesk('stock');
  const kinds = useChoices('moves', 'kind').options.filter((o) => KINDS.includes(o.value));
  const stores = useOptions('stores', 'name', { active: 'true' });
  const form = useSchemaForm(moveSchema, {
    defaultValues: { kind: 'received', store: fullest(page), quantity: '', cost: '', note: '' },
    onSubmit: async (v) => { await send('POST', api('moves'), { ...v, item: page.item.id }); onDone(); },
  });
  return (
    <FormDialog title={`Stock of ${text(page.item, 'name')}`} form={form} onClose={onClose}>
      <FormSelect name="kind" label="What happened" required options={kinds} />
      <Side><FormNumber name="quantity" label={`How much (${text(page.item, 'unit')})`} required /><FormSelect name="store" label="Store" required options={stores} /></Side>
      <CostField />
      <FormText name="note" label="Note" />
    </FormDialog>
  );
}

function TransferDialog({ page, onDone, onClose }: Ask) {
  const { api } = useDesk('stock');
  const stores = useOptions('stores', 'name', { active: 'true' });
  const form = useSchemaForm(transferSchema, {
    defaultValues: { from: fullest(page), to: '', quantity: '', note: '' },
    onSubmit: async (v) => { await send('POST', api('transfers'), { ...v, item: page.item.id }); onDone(); },
  });
  return (
    <FormDialog title={`Bring ${text(page.item, 'name')} to another store`} form={form} submitLabel="Bring it there" onClose={onClose}>
      <Side><FormSelect name="from" label="From" required options={stores} /><FormSelect name="to" label="To" required options={stores} /></Side>
      <FormNumber name="quantity" label={`How much (${text(page.item, 'unit')})`} required />
      <FormText name="note" label="Note" />
    </FormDialog>
  );
}

function One({ page, reload }: Readonly<{ page: ItemPage; reload: () => void }>) {
  const { go, open } = useDesk('stock');
  const [ask, setAsk] = useState<'' | 'move' | 'transfer'>('');
  const { item, levels, moves } = page;
  const unit = text(item, 'unit');
  const close = () => setAsk('');
  const done = () => { close(); reload(); };
  return (
    <Page
      title={text(item, 'name')} description={[text(item, 'sku'), text(item, 'barcode')].filter(Boolean).join(', ')}
      actions={
        <>
          <Button color="inherit" onClick={() => go('')}>All items</Button>
          <Button color="inherit" onClick={() => open('items', `/${item.id}`)}>Edit</Button>
          {levels.length > 0 && <Button color="inherit" variant="outlined" onClick={() => setAsk('transfer')}>Bring to another store</Button>}
          <Button variant="contained" onClick={() => setAsk('move')}>Goods in or out</Button>
        </>
      }
    >
      <Side>
        <Card title="Stock" action={item.values.low === true && <StatusChip label="Runs low" tone="bad" />}>
          <KeyValues items={[
            ['In stock', many(num(item, 'onHand'), unit)], ['Cost of one', formatMoney(num(item, 'cost'))], ['Worth', formatMoney(num(item, 'worth'))],
            ['Order more below', item.values.reorderAt ? many(num(item, 'reorderAt'), unit) : ''], ['Supplier', refTitle(item, 'supplier')],
          ]} />
        </Card>
        <Card title="Where it is">
          <Rows
            label="Where it is" empty="Nowhere yet." rows={levels} id={(l) => l.id}
            columns={[{ label: 'Store', cell: (l) => refTitle(l, 'store') }, { label: 'Last counted', cell: (l) => (l.values.countedAt ? moment(text(l, 'countedAt')) : '') }, { label: 'How much', cell: (l) => many(num(l, 'quantity'), unit), end: true }]}
          />
        </Card>
      </Side>
      <Card title="What happened lately">
        <Rows
          label="What happened lately" empty="Nothing yet." rows={moves} id={(m) => m.id}
          columns={[
            { label: 'When', cell: (m) => moment(m.createdAt) }, { label: 'What', cell: (m) => <Choice module="moves" field="kind" value={m.values.kind} /> }, { label: 'Store', cell: (m) => refTitle(m, 'store') },
            { label: 'Note', cell: (m) => text(m, 'note') }, { label: 'How much', cell: (m) => change(num(m, 'quantity'), unit), end: true }, { label: 'Worth', cell: (m) => formatMoney(num(m, 'worth')), end: true },
          ]}
        />
      </Card>
      {ask === 'move' && <MoveDialog page={page} onDone={done} onClose={close} />}
      {ask === 'transfer' && <TransferDialog page={page} onDone={done} onClose={close} />}
    </Page>
  );
}

function Item({ id }: Readonly<{ id: string }>) {
  const state = useApi<ItemPage>(useDesk('stock').api(`stock/${id}`));
  return <Loaded state={state}>{(page) => <One page={page} reload={state.reload} />}</Loaded>;
}

function List({ title }: Readonly<{ title: string }>) {
  const { go, open } = useDesk('stock');
  const [store, setStore] = useState('');
  const [find, setFind] = useState('');
  const [low, setLow] = useState(false);
  const stores = useOptions('stores');
  const categories = useChoices('items', 'category');
  const state = useStock(store);
  const word = find.trim().toLowerCase();
  // A scanner types the whole barcode.
  const shown = (i: StockItem) => (!low || i.low) && (i.barcode === word || `${i.name} ${i.sku}`.toLowerCase().includes(word));
  return (
    <Page title={title} actions={<Button variant="contained" onClick={() => open('items', '/new')}>New item</Button>}>
      <Side columns={3}>
        <Picker label="Store" value={store} none="All stores" options={stores} onChange={setStore} />
        <TextField size="small" label="Name, SKU or barcode" value={find} onChange={(e) => setFind(e.target.value)} />
        <FormControlLabel control={<Switch checked={low} onChange={(e) => setLow(e.target.checked)} />} label="Only what runs low" />
      </Side>
      <Loaded state={state}>
        {({ items }) => (
          <>
            <Side columns={3}>
              <Stat label="Items" value={items.length} /><Stat label="Worth" value={formatMoney(items.reduce((sum, i) => sum + i.worth, 0))} /><Stat label="Run low" value={items.filter((i) => i.low).length} />
            </Side>
            <Card title="Items">
              <Rows
                label="Items" empty="No such items." rows={items.filter(shown)} id={(i) => i.id} onOpen={(i) => go(`/${i.id}`)}
                columns={[
                  { label: 'Name', cell: (i) => i.name }, { label: 'SKU', cell: (i) => i.sku }, { label: 'Category', cell: (i) => i.category && categories.label(i.category) },
                  { label: '', cell: (i) => i.low && <StatusChip label="Runs low" tone="bad" /> }, { label: 'In stock', cell: (i) => many(i.quantity, i.unit), end: true }, { label: 'Worth', cell: (i) => formatMoney(i.worth), end: true },
                ]}
              />
            </Card>
          </>
        )}
      </Loaded>
    </Page>
  );
}

export function Stock({ title }: Readonly<{ title: string }>) {
  const { parts: [id] } = useDesk('stock');
  return id ? <Item key={id} id={id} /> : <List title={title} />;
}
