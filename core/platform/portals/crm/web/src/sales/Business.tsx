/** What the other portals have of a client: money, projects, and contracts and papers. A row opens its portal. */
import { Card, formatDate, formatMoney, Rows, StatusChip, type Column } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import type { Business, BusinessKind } from './api.ts';

const CARDS: ReadonlyArray<{ title: string; kinds: readonly BusinessKind[] }> = [
  { title: 'Invoices and payments', kinds: ['invoice', 'payment', 'refund'] },
  { title: 'Projects', kinds: ['project'] },
  { title: 'Contracts and papers', kinds: ['contract', 'paper'] },
];
const money = (value: number | null) => (value === null ? '' : formatMoney(value));
const day = (value: string) => formatDate(value.slice(0, 10));

const COLUMNS: Column<Business>[] = [
  { label: 'What', cell: (b) => b.title },
  { label: 'Status', cell: (b) => (b.status ? <StatusChip label={b.status.replace(/-/g, ' ')} /> : null) },
  { label: 'Since', cell: (b) => day(b.at) },
  { label: 'Until', cell: (b) => day(b.due) },
];
const AMOUNTS: Column<Business>[] = [
  { label: 'Amount', cell: (b) => money(b.amount), end: true },
  { label: 'Still owed', cell: (b) => money(b.owed), end: true },
];

export function BusinessCards({ all }: Readonly<{ all: Business[] }>) {
  return (
    <Stack spacing={2}>
      {CARDS.map(({ title, kinds }) => {
        const rows = all.filter((b) => kinds.includes(b.kind));
        return rows.length > 0 && (
          <Card key={title} title={title}>
            <Rows
              label={title} empty="" rows={rows} id={(b) => `${b.kind}:${b.id}`} onOpen={(b) => window.open(b.link, '_blank', 'noopener')}
              columns={rows.some((b) => b.amount !== null) ? [...COLUMNS, ...AMOUNTS] : COLUMNS}
            />
          </Card>
        );
      })}
    </Stack>
  );
}
