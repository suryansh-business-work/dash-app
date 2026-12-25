/** Suppliers' bills: ledger expenses with a day to pay by. A person pays them at the bank and writes it down here. */
import { Card, dates, formatDate, formatMoney, FormDate, FormDialog, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { num, str } from './api.ts';
import { billsPath, payBill, type Bills as Answer } from './books.ts';
import { attempt, Loaded, ReadOnlyNote, Rows, Tiles, useManager, type Column } from './common.tsx';
import { billPaidSchema } from './schemas.ts';

const owed = (r: PortalRecord) => formatMoney(num(r.values.netAmount) ?? num(r.values.amount));
const about = (r: PortalRecord) => [str(r.values.vendor), str(r.values.description)].filter(Boolean).join(': ');
const COLUMNS: Column[] = [
  { label: 'Supplier', value: (r) => str(r.values.vendor) || '—' },
  { label: 'What for', value: (r) => str(r.values.description) },
  { label: 'Bill', value: (r) => str(r.values.reference) || '—' },
];
const PAID: Column[] = [...COLUMNS, { label: 'Paid on', value: (r) => formatDate(str(r.values.billPaidOn)) }, { label: 'Amount', value: owed, align: 'right' }];
const bills = (n: number) => `${n} ${n === 1 ? 'bill' : 'bills'}`;

export function Bills({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const answer = useApi<Answer>(billsPath(org.slug));
  const [paying, setPaying] = useState<PortalRecord | null>(null);
  const open = (today: string): Column[] => [
    ...COLUMNS,
    { label: 'Pay by', value: (r) => <>{formatDate(str(r.values.dueDate))} {str(r.values.dueDate) < today && <StatusChip label="Late" tone="bad" />}</> },
    { label: 'Amount', value: owed, align: 'right' },
  ];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Give an expense a day to pay the supplier by and it waits here. Nothing is paid from here: pay it at your bank, then mark it paid." />
      {!manager && <ReadOnlyNote />}
      <Loaded from={answer}>
        {(d) => (
          <>
            <Tiles items={[['To pay', formatMoney(d.owed.amount), bills(d.owed.count)], ['Late', formatMoney(d.late.amount), bills(d.late.count)], ['Due in 7 days', formatMoney(d.soon.amount), bills(d.soon.count)]]} />
            <Card title="Open bills">
              <Rows label="Open bills" rows={d.open} columns={open(d.today)} keyOf={(r) => r.id} empty="No bill waits to be paid."
                action={(r) => manager && <Button size="small" aria-label={`Mark paid: ${about(r)}`} onClick={() => setPaying(r)}>Mark paid</Button>} />
            </Card>
            <Card title="Paid bills">
              <Rows label="Paid bills" rows={d.paid} columns={PAID} keyOf={(r) => r.id} empty="No bill was paid yet."
                action={(r) => manager && <Button size="small" color="inherit" aria-label={`Not paid after all: ${about(r)}`} onClick={() => void attempt(() => payBill(org.slug, r.id, { paidOn: '', undo: true }), 'The bill is open again.', answer.reload)}>Not paid after all</Button>} />
            </Card>
          </>
        )}
      </Loaded>
      {paying && <PaidDialog bill={paying} onClose={() => setPaying(null)} onDone={() => { setPaying(null); answer.reload(); }} />}
    </Stack>
  );
}

function PaidDialog({ bill, onClose, onDone }: Readonly<{ bill: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(billPaidSchema, {
    defaultValues: { paidOn: dates.todayKey() },
    onSubmit: async ({ paidOn }) => {
      await payBill(org.slug, bill.id, { paidOn, undo: false });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Mark the bill paid" description={`${about(bill)} · ${owed(bill)}`} submitLabel="Mark paid" onClose={onClose}>
      <FormDate name="paidOn" label="Paid on" />
    </FormDialog>
  );
}
