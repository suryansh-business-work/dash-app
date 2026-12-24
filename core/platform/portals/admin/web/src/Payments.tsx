/** What a person paid and got back, with each payment. Finance keeps the payments; Admin shows what Finance told it. */
import { DataTable, formatMoney, msg, request, StatTile, StatusChip, t, usePortal, type DataColumn, type FetchRows, type Tone } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useState } from 'react';
import { paymentsPath, type Payment, type Payments } from './api.ts';

const STATUS: Record<string, [string, Tone]> = {
  pending: [msg('Pending'), 'warn'], success: [msg('Paid'), 'good'], failed: [msg('Failed'), 'bad'],
  'partially-refunded': [msg('Partly refunded'), 'info'], refunded: [msg('Refunded'), 'info'],
};

const METHOD: Record<string, string> = {
  upi: msg('UPI'), card: msg('Card'), netbanking: msg('Net banking'), wallet: msg('Wallet'), 'bank-transfer': msg('Bank transfer'), cash: msg('Cash'), other: msg('Other'),
};

/** A status of Finance that this page does not know yet shows as it is. */
function PaymentStatus({ of }: Readonly<{ of: string }>) {
  const [label, tone] = STATUS[of] ?? [of || '—', 'neutral'];
  return <StatusChip label={t(label)} tone={tone} />;
}

export function PersonPayments({ email }: Readonly<{ email: string }>) {
  const { org } = usePortal();
  const [sums, setSums] = useState<Payments | null>(null);
  const currency = sums?.currency;
  const columns = useMemo<DataColumn<Payment>[]>(() => {
    // The server lists the newest first.
    const fixed = { sortable: false, filterable: false };
    const money = (field: 'total' | 'refunded', header: string): DataColumn<Payment> => ({ field, header, type: 'number', render: (p) => formatMoney(p[field], currency), ...fixed });
    return [
      { field: 'on', header: t('Date'), type: 'datetime', ...fixed },
      { field: 'about', header: t('For'), render: (p) => p.about || '—', ...fixed },
      { field: 'reference', header: t('Reference'), render: (p) => p.reference || '—', ...fixed },
      { field: 'method', header: t('Method'), render: (p) => t(METHOD[p.method] ?? (p.method || '—')), ...fixed },
      money('total', t('Amount')),
      money('refunded', t('Refunded')),
      { field: 'status', header: t('Status'), render: (p) => <PaymentStatus of={p.status} />, ...fixed },
    ];
  }, [currency]);
  const fetchRows = useCallback<FetchRows<Payment>>(async (query, signal) => {
    const page = await request<Payments>(paymentsPath(org.slug, email, query), { signal });
    setSums(page);
    return { rows: page.items, total: page.total };
  }, [org.slug, email]);
  return (
    <Stack spacing={1.5}>
      {sums && (
        <Stack direction="row" spacing={1.5} useFlexGap sx={{ flexWrap: 'wrap' }}>
          <StatTile label={t('Total paid')} value={formatMoney(sums.paid.total, currency)} hint={t('Payments: {{count}}', { count: sums.paid.count })} />
          <StatTile label={t('Refunded')} value={formatMoney(sums.refunded.total, currency)} hint={t('Payments: {{count}}', { count: sums.refunded.count })} />
          <StatTile label={t('Paid less refunds')} value={formatMoney(sums.kept, currency)} />
        </Stack>
      )}
      <DataTable<Payment>
        tableId="admin-person-payments"
        ariaLabel={t('Payments')}
        columns={columns}
        fetchRows={fetchRows}
        getRowId={(p) => p.id}
        searchable={false}
        emptyText={t('No payments yet.')}
      />
      <Typography variant="caption" color="text.secondary">{t('Told by Finance. A refund counts as soon as it is asked for there.')}</Typography>
    </Stack>
  );
}
