/** Consumables: what is in stock at each branch, and stock bought, used or counted. */
import { FormDialog, FormNumber, FormRadio, FormText, notifySuccess, rules, StatusChip, useSchemaForm, y, type InferType, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Page, refTitle, Rows, send, useDesk, useLabels, useRecords, WithList } from '../common.tsx';

const MOVES = [{ value: 'in', label: 'Bought (in)' }, { value: 'out', label: 'Used or thrown away (out)' }, { value: 'count', label: 'Counted' }];

export const stockSchema = y.object({
  kind: y.string().required().oneOf(MOVES.map((m) => m.value), 'Choose what happened.'),
  qty: y.number().typeError('Enter a number').required('Enter how much.').min(0, 'Use 0 or more.').max(1_000_000, 'Use at most 1000000.'),
  note: rules.text(500),
});

function Move({ item, onClose, onDone }: Readonly<{ item: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { api, boss } = useDesk('stock');
  const unit = useLabels('consumables', 'unit').label(String(item.values.unit));
  const form = useSchemaForm(stockSchema, {
    defaultValues: { kind: 'in', qty: '', note: '' },
    onSubmit: async (v: InferType<typeof stockSchema>) => {
      const after = await send<PortalRecord>('POST', api(`consumables/${item.id}/stock`), v);
      notifySuccess(`${String(item.values.name)}: ${String(after.values.stock)} ${unit} in stock.`);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={String(item.values.name)} description={`In stock: ${String(item.values.stock ?? 0)} ${unit}.`} onClose={onClose}>
      <FormRadio name="kind" label="What happened" options={MOVES.filter((m) => boss || m.value !== 'count')} />
      <FormNumber name="qty" label={`How much (${unit})`} required hint="For a count: what is there now." />
      <FormText name="note" label="Note" />
    </FormDialog>
  );
}

export function Stock({ title }: Readonly<{ title: string }>) {
  const unit = useLabels('consumables', 'unit').label;
  const stock = useRecords('consumables');
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const low = (c: PortalRecord) => Number(c.values.stock ?? 0) <= Number(c.values.reorderAt ?? 0);
  return (
    <Page title={title} description="Detergents, solvents, hangers, covers and tags. Loads and packs take what they use.">
      <WithList module="consumables" work="Stock" list="All consumables">
        <Rows
          label="Stock" empty="No consumables yet. Add them under All consumables." rows={stock.items} id={(c) => c.id}
          columns={[
            { label: 'Name', cell: (c) => String(c.values.name) },
            { label: 'Branch', cell: (c) => refTitle(c, 'branch') },
            { label: 'In stock', cell: (c) => `${String(c.values.stock ?? 0)} ${unit(String(c.values.unit))}`, end: true },
            { label: 'Order at', cell: (c) => String(c.values.reorderAt ?? 0), end: true },
            { label: 'State', cell: (c) => (low(c) ? <StatusChip label="Order more" tone="warn" /> : <StatusChip label="Enough" tone="good" />) },
            { label: '', cell: (c) => <Button size="small" variant="outlined" color="inherit" onClick={() => setOpen(c)}>Change stock</Button>, end: true },
          ]}
        />
      </WithList>
      {open && <Move item={open} onClose={() => setOpen(null)} onDone={() => { setOpen(null); stock.reload(); }} />}
    </Page>
  );
}
