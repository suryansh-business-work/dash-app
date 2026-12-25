/** The whole company's money by month: billed, received, spent and what is left, and what it was spent on. */
import { Card, dates, formatMoney, SectionHeader, useApi, usePortal } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { companyPath, type Company as Answer } from './books.ts';
import { Bars, Loaded, RangePicker, Rows, Tiles, type Cell } from './common.tsx';

type Month = Answer['months'][number];
const MONTHS: Array<Cell<Month>> = [
  { label: 'Month', value: (m) => m.label },
  { label: 'Billed', value: (m) => formatMoney(m.billed), align: 'right' },
  { label: 'Received', value: (m) => formatMoney(m.received), align: 'right' },
  { label: 'Spent', value: (m) => formatMoney(m.spent), align: 'right' },
  { label: 'Left', value: (m) => formatMoney(m.profit), align: 'right' },
];
/** Costs that are no ledger category. */
const COSTS: Record<string, string> = { '#claims': 'Employee expense claims', '#payroll': 'Salaries' };

/** The year up to today. */
const lastYear = () => {
  const today = dates.todayKey();
  return { from: `${Number(today.slice(0, 4)) - 1}${today.slice(4, 7)}-01`, to: today };
};

export function Company({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [days, setDays] = useState(lastYear);
  const answer = useApi<Answer>(companyPath(org.slug, days.from, days.to));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What the company billed, received and spent, and what is left of it." />
      <RangePicker from={days.from} to={days.to} onChange={setDays} />
      <Loaded from={answer}>
        {(d) => (
          <>
            <Tiles items={[
              ['Billed', formatMoney(d.billed)], ['Received', formatMoney(d.received)], ['Spent', formatMoney(d.spent)],
              ['Left', formatMoney(d.profit), d.marginPct === null ? undefined : `${d.marginPct}% of what came in`], ['Owed to you', formatMoney(d.owedToUs), 'Now'], ['Bills to pay', formatMoney(d.billsToPay), 'Now'],
            ]} />
            <Card title="Month by month"><Rows label="Month by month" rows={d.months} columns={MONTHS} keyOf={(m) => m.month} empty="Nothing in this period." /></Card>
            <Card title="Where it went">
              <Bars label="Where it went" format={formatMoney} rows={d.costs.map((c) => ({ key: COSTS[c.key] ?? c.label, total: c.amount }))} />
            </Card>
          </>
        )}
      </Loaded>
    </Stack>
  );
}
