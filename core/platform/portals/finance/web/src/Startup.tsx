/**
 * The startup dashboard: revenue (MRR, ARR, growth), profit, burn and runway, customers and payment health for a
 * period, each against the period before it. Worked out from payments, the ledger, approved claims and released
 * payroll; cash in the bank, fixed costs and ad spend are entered below by an owner or admin, and so are figures no
 * record holds. Leads, sign-ups and orders are counted from other portals unless a figure of the same name is entered.
 * A drawer says what each figure means.
 */
import { Card, formatDate, formatMoney, SectionHeader, Stat, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { startupPath, type Metric, type Startup as StartupAnswer } from './api.ts';
import { Bars, deltaText, Loading, Problem, RangePicker, thisMonth, Tiles } from './common.tsx';
import { MetricsDrawer, OwnFigures } from './Metrics.tsx';
import { startupSettingsSchema } from './schemas.ts';
import { SettingsForm, type SettingField } from './SettingsForm.tsx';

const SETTINGS: SettingField[] = [
  { key: 'cashInBank', label: 'Cash in the bank ({currency})', kind: 'number', help: 'For runway.' },
  { key: 'fixedExpensesMonthly', label: 'Fixed costs a month ({currency})', kind: 'number' },
  { key: 'adSpend', label: 'Ad spend this period ({currency})', kind: 'number' },
];

type Tile = { key: string; label: string; format: 'money' | 'number' | 'pct' | 'months' | 'status' };
export const GROUPS: Array<{ title: string; tiles: Tile[] }> = [
  { title: 'Revenue', tiles: [
    { key: 'total_revenue', label: 'Revenue', format: 'money' }, { key: 'mrr', label: 'MRR (this month)', format: 'money' },
    { key: 'arr', label: 'ARR', format: 'money' }, { key: 'todays_revenue', label: 'Today', format: 'money' },
    { key: 'aov', label: 'Average order', format: 'money' }, { key: 'arpu', label: 'Revenue per customer', format: 'money' },
  ] },
  { title: 'Profit and burn', tiles: [
    { key: 'gross_profit', label: 'Gross profit (fees kept)', format: 'money' }, { key: 'net_profit', label: 'Net profit', format: 'money' },
    { key: 'profit_margin_pct', label: 'Margin', format: 'pct' }, { key: 'break_even_status', label: 'Break-even', format: 'status' },
    { key: 'total_expenses', label: 'Spend', format: 'money' }, { key: 'burn_rate', label: 'Burn a month', format: 'money' },
    { key: 'runway_months', label: 'Runway', format: 'months' }, { key: 'cash_flow', label: 'Cash flow', format: 'money' },
  ] },
  { title: 'Customers and payments', tiles: [
    { key: 'total_customers', label: 'Customers', format: 'number' }, { key: 'new_customers', label: 'New', format: 'number' },
    { key: 'returning_customers', label: 'Returning', format: 'number' }, { key: 'successful_payments', label: 'Successful payments', format: 'number' },
    { key: 'failed_payments', label: 'Failed payments', format: 'number' }, { key: 'refunds', label: 'Refunded', format: 'number' },
  ] },
];

export function formatMetric(m: Metric | undefined, format: Tile['format']): string {
  const v = m?.value ?? 0;
  switch (format) {
    case 'money': return formatMoney(v);
    case 'pct': return `${v}%`;
    case 'months': return v > 0 ? `${v} months` : 'No burn';
    case 'status': return v >= 1 ? 'Above' : 'Below';
    default: return String(v);
  }
}

/** Every computed figure by its key: what the dashboard calls it and its value now. */
const namesOf = (d: StartupAnswer | null) =>
  Object.fromEntries([
    ...GROUPS.flatMap((g) => g.tiles).map((t) => [t.key, { label: t.label, now: d ? formatMetric(d.metrics[t.key], t.format) : '' }] as const),
    ...(d?.told ?? []).map((t) => [t.key, { label: t.label, now: String(t.metric.value) }] as const),
  ]);

export function Startup({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [range, setRange] = useState(thisMonth);
  const [open, setOpen] = useState(false);
  const data = useApi<StartupAnswer>(startupPath(org.slug, range.from, range.to));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Revenue, profit, burn and runway for the period." actions={<><RangePicker from={range.from} to={range.to} onChange={setRange} /><Button color="inherit" onClick={() => setOpen(true)}>What the figures mean</Button></>} />
      {data.error && !data.data ? <Problem error={data.error} retry={data.reload} /> : !data.data ? <Loading /> : (
        <>
          {GROUPS.map((g) => (
            <Card key={g.title} title={g.title}>
              <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
                {g.tiles.map((t) => <Stat key={t.key} label={t.label} value={formatMetric(data.data!.metrics[t.key], t.format)} hint={deltaText(data.data!.metrics[t.key]?.deltaPct)} />)}
              </Box>
            </Card>
          ))}
          <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } }}>
            <Card title="Revenue by month">
              <Bars label="Revenue by month" rows={(data.data.metrics.total_revenue?.series ?? []).map((p) => ({ key: p.label, total: p.value }))} format={formatMoney} />
            </Card>
            <Card title="Spend by month">
              <Bars label="Spend by month" rows={(data.data.metrics.total_expenses?.series ?? []).map((p) => ({ key: p.label, total: p.value }))} format={formatMoney} />
            </Card>
          </Box>
          {data.data.told.length > 0 && (
            <Card title="From your other portals">
              <Tiles items={data.data.told.map((t) => [t.label, t.metric.value, deltaText(t.metric.deltaPct) ?? `Counted since ${formatDate(t.since)}`])} />
            </Card>
          )}
          <OwnFigures rows={data.data.own} />
        </>
      )}
      {open && <MetricsDrawer names={namesOf(data.data)} onClose={() => setOpen(false)} onChange={data.reload} />}
      <SettingsForm title="Figures entered by hand" fields={SETTINGS} schema={startupSettingsSchema} />
    </Stack>
  );
}
