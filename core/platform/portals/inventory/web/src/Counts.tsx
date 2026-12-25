/** Stock counts: a store or a part of it is counted item by item, and closing the count makes the stock what was counted. */
import { act, Card, formatMoney, FormDialog, FormSelect, Loaded, moment, notifyError, errorMessage, Page, refTitle, Rows, send, Side, Stat, useApi, useChoices, useDesk, useOptions, useRecords, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import type { CountPage } from './api.ts';
import { change, Choice, many, num, text } from './common.tsx';

const startSchema = y.object({ store: y.string().required('Choose the store.'), category: y.string().default('') });

function Start({ onClose }: Readonly<{ onClose: () => void }>) {
  const { api, go } = useDesk('counts');
  const stores = useOptions('stores', 'name', { active: 'true' });
  const categories = useChoices('items', 'category').options;
  const form = useSchemaForm(startSchema, {
    defaultValues: { store: '', category: '' },
    onSubmit: async (v) => go(`/${(await send<CountPage>('POST', api('counts'), v)).count.id}`),
  });
  return (
    <FormDialog title="Count the stock" form={form} submitLabel="Start" onClose={onClose}>
      <FormSelect name="store" label="Store" required options={stores} />
      <FormSelect name="category" label="Items" none="All items" options={categories} />
    </FormDialog>
  );
}

/** One item's field: it is saved when the person goes on to the next. */
function Counted({ line, save }: Readonly<{ line: PortalRecord; save: (line: string, counted: number | null) => Promise<void> }>) {
  const saved = line.values.counted == null ? '' : text(line, 'counted');
  const [typed, setTyped] = useState(saved);
  const wrong = typed.trim() !== '' && !(Number(typed) >= 0);
  const leave = () => { if (!wrong && typed.trim() !== saved) void save(line.id, typed.trim() === '' ? null : Number(typed)); };
  return (
    <TextField
      size="small" value={typed} error={wrong} helperText={wrong ? 'Use 0 or more.' : undefined} onChange={(e) => setTyped(e.target.value)} onBlur={leave}
      slotProps={{ htmlInput: { 'aria-label': `Counted: ${text(line, 'label')}`, inputMode: 'decimal' } }} sx={{ width: 120 }}
    />
  );
}

function One({ page, reload }: Readonly<{ page: CountPage; reload: () => void }>) {
  const { api, boss, go } = useDesk('counts');
  const { count, lines } = page;
  const open = count.values.status === 'open';
  const done = lines.filter((l) => l.values.counted != null).length;
  const save = async (line: string, counted: number | null) => {
    try { await send('POST', api(`counts/${count.id}/lines/${line}`), { counted }); } catch (error) { notifyError(errorMessage(error)); }
    reload();
  };
  const post = (what: string, say: string) => void act(() => send('POST', api(`counts/${count.id}/${what}`)), say).then((worked) => { if (worked) reload(); });
  return (
    <Page
      title={text(count, 'label')} description="Write what is really there. What you leave empty stays as it is."
      actions={
        <>
          <Button color="inherit" onClick={() => go('')}>All counts</Button>
          {open && <Button color="error" disabled={!boss} onClick={() => post('cancel', 'It is called off.')}>Call it off</Button>}
          {open && <Button variant="contained" disabled={!boss || done === 0} onClick={() => post('close', 'The stock is what you counted.')}>Close the count</Button>}
        </>
      }
    >
      <Side columns={3}>
        <Stat label="Counted" value={`${done} of ${lines.length}`} />
        <Stat label="Missing" value={formatMoney(num(count, 'lost'))} />
        <Stat label="Found" value={formatMoney(num(count, 'found'))} />
      </Side>
      <Card title="Items" action={<Choice module="counts" value={count.values.status} />}>
        <Rows
          label="Items" empty="Nothing to count." rows={lines} id={(l) => l.id}
          columns={[
            { label: 'Item', cell: (l) => text(l, 'label') }, { label: 'Should be there', cell: (l) => many(num(l, 'expected'), text(l, 'unit')), end: true },
            { label: 'Counted', cell: (l) => (open ? <Counted line={l} save={save} /> : text(l, 'counted')), end: true },
            { label: 'Difference', cell: (l) => (l.values.counted == null ? '' : change(num(l, 'difference'), text(l, 'unit'))), end: true },
          ]}
        />
      </Card>
    </Page>
  );
}

function Count({ id }: Readonly<{ id: string }>) {
  const state = useApi<CountPage>(useDesk('counts').api(`counts/${id}`));
  return <Loaded state={state}>{(page) => <One page={page} reload={state.reload} />}</Loaded>;
}

function List({ title }: Readonly<{ title: string }>) {
  const { go } = useDesk('counts');
  const { items } = useRecords('counts');
  const [start, setStart] = useState(false);
  return (
    <Page title={title} actions={<Button variant="contained" onClick={() => setStart(true)}>Count the stock</Button>}>
      <Card title={title}>
        <Rows
          label={title} empty="Nothing was counted yet." rows={items} id={(c) => c.id} onOpen={(c) => go(`/${c.id}`)}
          columns={[
            { label: 'Store', cell: (c) => refTitle(c, 'store') }, { label: 'Started', cell: (c) => moment(c.createdAt) }, { label: 'Status', cell: (c) => <Choice module="counts" value={c.values.status} /> },
            { label: 'Items', cell: (c) => num(c, 'items'), end: true }, { label: 'Differ', cell: (c) => num(c, 'different'), end: true }, { label: 'Missing', cell: (c) => formatMoney(num(c, 'lost')), end: true },
          ]}
        />
      </Card>
      {start && <Start onClose={() => setStart(false)} />}
    </Page>
  );
}

export function Counts({ title }: Readonly<{ title: string }>) {
  const { parts: [id] } = useDesk('counts');
  return id ? <Count key={id} id={id} /> : <List title={title} />;
}
