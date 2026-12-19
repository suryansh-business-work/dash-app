/** Money the bank sent back (payment releases, withdrawals or transfers): why, how often it was tried, and trying once more. */
import { errorMessage, formatMoney, notifyError, notifySuccess, useConfirm, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { num, str } from './api.ts';
import { Queue, useManager, type Column } from './common.tsx';

const amountOf = (r: PortalRecord) => formatMoney(num(r.values.approvedAmount) ?? num(r.values.amount));
const payeeOf = (r: PortalRecord) => str(r.values.payee) || str(r.values.recipient);
const COLUMNS: Column[] = [
  { label: 'Pay to', value: payeeOf },
  { label: 'What went wrong', value: (r) => str(r.values.failureReason) || str(r.values.notes) || '—' },
  { label: 'Times tried', value: (r) => num(r.values.attempts) ?? 1, align: 'right' },
  { label: 'Amount', value: amountOf, align: 'right' },
];

export function FailedList({ module, tick, retryLabel, retry, other, onDone }: Readonly<{
  module: 'payouts' | 'withdrawals' | 'transfers'; tick: number; retryLabel: string; retry: (r: PortalRecord) => Promise<unknown>; other?: { label: string; act: (r: PortalRecord) => void }; onDone: () => void;
}>) {
  const manager = useManager();
  const confirm = useConfirm();
  const again = async (r: PortalRecord) => {
    if (!(await confirm({ title: `${retryLabel}: ${payeeOf(r)}?`, message: `${amountOf(r)} will be paid once more. Check with the bank that the last try did not go through.`, confirmLabel: retryLabel }))) return;
    try {
      await retry(r);
      notifySuccess(`${payeeOf(r)} will be paid again.`);
      onDone();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  return (
    <Queue title="Failed" module={module} status="failed" columns={COLUMNS} empty="Nothing failed." tick={tick}
      action={(r) => manager && (
        <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
          {other && <Button size="small" color="inherit" onClick={() => other.act(r)}>{other.label}</Button>}
          <Button size="small" onClick={() => void again(r)}>{retryLabel}</Button>
        </Stack>
      )} />
  );
}
