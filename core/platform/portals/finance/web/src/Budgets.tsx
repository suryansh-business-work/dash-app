/** Budgets: what each department may spend, and what each cost centre really spent of its budget in a month. */
import { Card, dates, formatMoney, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { budgetReportPath, type BudgetReport, type BudgetRow } from './books.ts';
import { Loaded, Log, Rows, type Cell } from './common.tsx';

const TOTAL = '#total';
const COLUMNS: Array<Cell<BudgetRow>> = [
  { label: 'Cost centre', value: (r) => r.label || 'No cost centre' },
  { label: 'Budget', value: (r) => formatMoney(r.budget), align: 'right' },
  { label: 'Spent', value: (r) => formatMoney(r.actual), align: 'right' },
  { label: 'Left', value: (r) => formatMoney(r.left), align: 'right' },
  { label: 'Used', value: (r) => (r.usedPct === null ? '—' : <StatusChip label={`${r.usedPct}%`} tone={r.usedPct > 100 ? 'bad' : r.usedPct >= 80 ? 'warn' : 'good'} />), align: 'right' },
];

function Against() {
  const { org } = usePortal();
  const [month, setMonth] = useState(dates.todayKey().slice(0, 7));
  const report = useApi<BudgetReport>(budgetReportPath(org.slug, month));
  return (
    <Card title="Budget against spend" action={<TextField label="Month" type="month" size="small" value={month} onChange={(e) => e.target.value && setMonth(e.target.value)} slotProps={{ inputLabel: { shrink: true } }} />}>
      <Loaded from={report}>
        {(d) => <Rows label="Budget against spend" rows={d.rows.length ? [...d.rows, { ...d.total, key: TOTAL, label: 'Total' }] : []} columns={COLUMNS} keyOf={(r) => r.key} empty="No budget and no spend in this month." />}
      </Loaded>
    </Card>
  );
}

export const Budgets = ({ title }: Readonly<{ title: string }>) => (
  <Stack spacing={2}>
    <Log module="budgets" title={title} level={1} />
    <Against />
  </Stack>
);
