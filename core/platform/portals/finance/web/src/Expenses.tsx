/**
 * Employee expenses: claims employees send from the Employee portal. Finance approves or rejects each (a rejection
 * says why), then records the payment. The decision goes back to the employee's claim. Cards say what waits and what
 * was paid this month; a claim opens with everything on it.
 */
import { dates, DetailDrawer, formatDate, formatDateTime, formatMoney, FormDate, FormDialog, FormMoney, FormSelect, FormText, KeyValues, SectionHeader, Stat, useApi, usePortal, useSchemaForm, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { claimTotalsPath, num, payExpense, reviewExpense, str, type ClaimTotals } from './api.ts';
import { Log, Problem, Queue, ReadOnlyNote, Status, useManager, type Column } from './common.tsx';
import { DECISIONS } from './Dialogs.tsx';
import { claimPaySchema, claimReviewSchema } from './schemas.ts';

/** What is paid back: what was approved, and what was claimed when that is more. */
function amountOf(claim: PortalRecord): string {
  const [claimed, approved] = [num(claim.values.amount), num(claim.values.approvedAmount)];
  return approved === null || approved === claimed ? formatMoney(claimed) : `${formatMoney(approved)} of ${formatMoney(claimed)}`;
}

const COLUMNS: Column[] = [
  { label: 'Date', value: (r) => formatDate(str(r.values.date)) },
  { label: 'Employee', value: (r) => str(r.values.submittedBy) || '—' },
  { label: 'What for', value: (r) => str(r.values.description) },
  { label: 'Category', value: (r) => str(r.values.category) },
  { label: 'Receipt', value: (r) => (str(r.values.receipt) ? <Link href={str(r.values.receipt)} target="_blank" rel="noreferrer">Open</Link> : 'Missing') },
  { label: 'Amount', value: (r) => amountOf(r), align: 'right' },
];

export function Expenses({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const totals = useApi<ClaimTotals>(claimTotalsPath(org.slug));
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [acting, setActing] = useState<{ claim: PortalRecord; kind: 'review' | 'pay' } | null>(null);
  const [tick, setTick] = useState(0);
  const stat = (label: string, key: keyof ClaimTotals) => {
    const t = totals.data?.[key];
    return <Stat label={label} value={t ? formatMoney(t.total) : '—'} hint={t && `${t.count} ${t.count === 1 ? 'claim' : 'claims'}`} />;
  };
  const actions = (claim: PortalRecord, kind: 'review' | 'pay') => (
    <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
      <Button size="small" color="inherit" onClick={() => setOpen(claim)}>Details</Button>
      {manager && <Button size="small" onClick={() => setActing({ claim, kind })}>{kind === 'review' ? 'Review' : 'Mark paid'}</Button>}
    </Stack>
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Expense claims from employees, to approve and pay." />
      {!manager && <ReadOnlyNote />}
      {totals.error ? <Problem error={totals.error} retry={totals.reload} /> : (
        <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
          {stat('Waiting for review', 'submitted')}
          {stat('Approved, not paid', 'approved')}
          {stat('Paid this month', 'paidThisMonth')}
          {stat('Rejected', 'rejected')}
        </Box>
      )}
      <Queue title="To review" module="expenses" status="submitted" columns={COLUMNS} empty="No claim is waiting for review." tick={tick}
        action={(claim) => actions(claim, 'review')} />
      <Queue title="Approved, to pay" module="expenses" status="approved" columns={COLUMNS} empty="No approved claim is waiting to be paid." tick={tick}
        action={(claim) => actions(claim, 'pay')} />
      <Log module="expenses" title="All expense claims" />
      {open && <ClaimDrawer claim={open} onClose={() => setOpen(null)} />}
      {acting && (
        <ClaimDialog
          claim={acting.claim}
          kind={acting.kind}
          onClose={() => setActing(null)}
          onDone={() => {
            setActing(null);
            setTick((t) => t + 1);
            totals.reload();
          }}
        />
      )}
    </Stack>
  );
}

function ClaimDrawer({ claim, onClose }: Readonly<{ claim: PortalRecord; onClose: () => void }>) {
  const v = claim.values;
  return (
    <DetailDrawer open onClose={onClose} title={str(v.description)} subtitle={str(v.submittedBy)} actions={<Status value={v.status} />}>
      <KeyValues items={[
        ['Amount', amountOf(claim)], ['Spent on', formatDate(str(v.date))], ['Category', str(v.category)], ['Vendor', str(v.vendor)],
        ['Receipt', str(v.receipt) && <Link href={str(v.receipt)} target="_blank" rel="noreferrer">Open the receipt</Link>], ['Sent', formatDateTime(claim.createdAt)],
        ['Manager’s answer', str(v.managerDecision) && `${str(v.managerBy)} ${str(v.managerDecision)} it${str(v.managerNote) ? `: ${str(v.managerNote)}` : ''}`],
        ['Reviewed by', str(v.reviewedBy)], ['Reviewed', str(v.reviewedAt) && formatDateTime(str(v.reviewedAt))], ['Note to the employee', str(v.reviewNote)],
        ['Notes', str(v.notes)],
      ]} />
    </DetailDrawer>
  );
}

export function ClaimDialog({ kind, ...props }: StepProps & Readonly<{ kind: 'review' | 'pay' }>) {
  return kind === 'review' ? <ReviewDialog {...props} /> : <PayDialog {...props} />;
}

type StepProps = Readonly<{ claim: PortalRecord; onClose: () => void; onDone: () => void }>;
const about = (claim: PortalRecord) => `${str(claim.values.description)} · ${amountOf(claim)}`;

function ReviewDialog({ claim, onClose, onDone }: StepProps) {
  const { org } = usePortal();
  const claimed = num(claim.values.amount) ?? 0;
  const form = useSchemaForm(claimReviewSchema(claimed), {
    defaultValues: { decision: 'approved', approvedAmount: String(claimed), note: '' },
    onSubmit: async (values) => {
      await reviewExpense(org.slug, claim.id, values);
      onDone();
    },
  });
  const approve = form.watch('decision') === 'approved';
  return (
    <FormDialog form={form} title="Review expense claim" description={about(claim)} submitLabel={approve ? 'Approve' : 'Reject'} danger={!approve} onClose={onClose}>
      <FormSelect name="decision" label="Decision" options={DECISIONS} />
      {approve && <FormMoney name="approvedAmount" label="Amount to pay back" hint="Less than was claimed needs a note." />}
      <FormText name="note" label="Note to the employee" multiline minRows={2} />
    </FormDialog>
  );
}

function PayDialog({ claim, onClose, onDone }: StepProps) {
  const { org } = usePortal();
  const form = useSchemaForm(claimPaySchema, {
    defaultValues: { paidOn: dates.todayKey(), reference: '' },
    onSubmit: async (values) => {
      await payExpense(org.slug, claim.id, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Record payment" description={about(claim)} submitLabel="Mark paid" onClose={onClose}>
      <FormDate name="paidOn" label="Paid on" />
      <FormText name="reference" label="Payment reference" />
    </FormDialog>
  );
}
