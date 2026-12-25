/** Money customers still owe on invoices, by how late it is and by customer. */
import { Card, formatDate, formatMoney, SectionHeader, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { receivablesPath, type Age, type Receivables as Answer } from './books.ts';
import { Loaded, Rows, Tiles, type Cell } from './common.tsx';

const AGES: Record<Age, string> = { 'not-due': 'Not due yet', 'to-30': '1 to 30 days late', 'to-60': '31 to 60 days late', 'over-60': 'More than 60 days late' };
const money = (n: number) => (n ? formatMoney(n) : '—');
const invoices = (n: number) => `${n} ${n === 1 ? 'invoice' : 'invoices'}`;
const Late = ({ days }: Readonly<{ days: number }>) => (days > 0 ? <StatusChip label={`${days} days late`} tone={days > 30 ? 'bad' : 'warn'} /> : <>—</>);

const CUSTOMERS: Array<Cell<Answer['customers'][number]>> = [
  { label: 'Customer', value: (c) => c.customer },
  ...Object.values(AGES).map((label, i): Cell<Answer['customers'][number]> => ({ label, value: (c) => money(c.byAge[i]!), align: 'right' })),
  { label: 'Owed', value: (c) => formatMoney(c.owed), align: 'right' },
  { label: 'Oldest', value: (c) => <Late days={c.daysLate} /> },
];

export function Receivables({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const answer = useApi<Answer>(receivablesPath(org.slug));
  const rows: Array<Cell<Answer['invoices'][number]>> = [
    { label: 'Invoice', value: (i) => <Link href={`/o/${org.slug}/invoices?invoice=${encodeURIComponent(i.id)}`}>{i.number}</Link> },
    { label: 'Customer', value: (i) => i.customer },
    { label: 'Due', value: (i) => (i.dueDate ? formatDate(i.dueDate) : '—') },
    { label: 'Late', value: (i) => <Late days={i.daysLate} /> },
    { label: 'Owed', value: (i) => (i.owed === i.amount ? formatMoney(i.owed) : `${formatMoney(i.owed)} of ${formatMoney(i.amount)}`), align: 'right' },
  ];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Issued invoices that are not fully paid, and how late each one is." />
      <Loaded from={answer}>
        {(d) => (
          <>
            <Tiles items={[['Owed in all', formatMoney(d.total), invoices(d.count)], ...d.buckets.map((b): [string, string, string] => [AGES[b.key], formatMoney(b.amount), `${invoices(b.count)}, ${b.sharePct}%`])]} />
            <Card title="By customer"><Rows label="By customer" rows={d.customers} columns={CUSTOMERS} keyOf={(c) => c.customer} empty="Nobody owes you money." /></Card>
            <Card title="Open invoices"><Rows label="Open invoices" rows={d.invoices} columns={rows} keyOf={(i) => i.id} empty="No invoice is open." /></Card>
          </>
        )}
      </Loaded>
    </Stack>
  );
}
