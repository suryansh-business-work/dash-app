/**
 * Message logs and payment logs: what was sent on each channel (email, SMS, OTP, WhatsApp) and every payment attempt,
 * filled by the Integrations and Finance portals' events. Payments found are added up above their table, and the
 * totals go on the first lines of the PDF of the list.
 */
import { displayValue, formatMoney, SectionHeader, Stat, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { PaymentTotal } from './api.ts';
import { LogsTable } from './LogsTable.tsx';

const MESSAGE_TABS = { field: 'channel', all: 'All channels' };
const MESSAGE_COLUMNS = ['summary', 'channel', 'status', 'recipient', 'provider', 'cost', 'sentAt'];
const PAYMENT_TABS = { field: 'status', all: 'All' };
const PAYMENT_EXPORTS = ['csv', 'xlsx', 'pdf'] as const;
const PAYMENT_COLUMNS = ['summary', 'status', 'amount', 'method', 'gateway', 'reference', 'occurredAt'];

export function MessageLogs({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'message-logs')!;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={module.description} />
      <LogsTable module={module} tabs={MESSAGE_TABS} columns={MESSAGE_COLUMNS} empty="No messages logged yet. They appear here as the Integrations portal sends them." />
    </Stack>
  );
}

const times = (n: number) => `${n} ${n === 1 ? 'payment' : 'payments'}`;

export function PaymentLogs({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'payment-logs')!;
  const status = module.fields.find((f) => f.key === 'status')!;
  const [totals, setTotals] = useState<PaymentTotal[]>([]);
  const sum = (of: 'fee' | 'refunded') => totals.reduce((all, t) => all + t[of], 0);
  const lines = [
    ...totals.map((t) => `${displayValue(status, t.status)}: ${formatMoney(t.amount)} (${times(t.count)})`),
    ...(sum('fee') > 0 ? [`Gateway fees: ${formatMoney(sum('fee'))}`] : []),
    ...(sum('refunded') > 0 ? [`Given back: ${formatMoney(sum('refunded'))}`] : []),
  ];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={module.description} />
      {totals.length > 0 && (
        <Box role="group" aria-label="Totals of the payments found" sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: 1.5 }}>
          {totals.map((t) => <Stat key={t.status} label={displayValue(status, t.status)} value={formatMoney(t.amount)} hint={times(t.count)} />)}
          {sum('fee') > 0 && <Stat label="Gateway fees" value={formatMoney(sum('fee'))} />}
          {sum('refunded') > 0 && <Stat label="Given back" value={formatMoney(sum('refunded'))} />}
        </Box>
      )}
      <LogsTable
        module={module} tabs={PAYMENT_TABS} columns={PAYMENT_COLUMNS} onFound={(found) => setTotals(found.totals!)}
        exportFormats={PAYMENT_EXPORTS} exportNotes={lines}
        empty="No payments logged yet. Every payment of the Finance portal appears here, paid or not."
      />
    </Stack>
  );
}
