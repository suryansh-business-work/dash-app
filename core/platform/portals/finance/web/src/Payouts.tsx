/**
 * Payment releases: what partners, suppliers and others ask to be paid for a period. Finance approves in full or in
 * part, or rejects; paying out more than was collected needs a note on who funds the gap. Approved releases are then
 * marked paid with the bank reference, or kept in the payee's wallet; one the bank sent back can be paid again. The payout schedule sits alongside
 * and gives each approved release the day it is due. Several payees can be asked for in one request, which has its own page.
 */
import { formatDate, formatMoney, FormDialog, FormMoney, FormSelect, FormText, SectionHeader, usePortal, useSchemaForm, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num, payRelease, reviewRelease, str } from './api.ts';
import { Log, Queue, ReadOnlyNote, useManager, WriteButton, type Column } from './common.tsx';
import { OutcomeDialog } from './Dialogs.tsx';
import { DueCard } from './DueCard.tsx';
import { FailedList } from './FailedList.tsx';
import { PaidList } from './PaidList.tsx';
import { AskDialog, ReleaseDrawer } from './ReleaseRequest.tsx';
import { releaseSchema, scheduleSchema } from './schemas.ts';
import { SettingsForm, type SettingField } from './SettingsForm.tsx';

const MODES = [{ value: 'immediate', label: 'As soon as approved' }, { value: 'weekly', label: 'Weekly' }, { value: 'month-end', label: 'At month end' }];
const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'].map((d, i) => ({ value: d, label: ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'][i]! }));
const SCHEDULE: SettingField[] = [
  { key: 'partnerPayoutMode', label: 'Partner payouts', kind: 'select', options: MODES },
  { key: 'supplierPayoutMode', label: 'Supplier payouts', kind: 'select', options: MODES },
  { key: 'payoutDay', label: 'Payout day (weekly)', kind: 'select', options: DAYS },
  { key: 'payoutTime', label: 'Payout time', kind: 'text', help: '24-hour HH:MM.' },
  { key: 'payoutsTo', label: 'Approved money goes', kind: 'select', options: [{ value: 'bank', label: 'To the bank account' }, { value: 'wallet', label: "To the payee's wallet" }], help: 'From the wallet, payees with an email address withdraw it in the Client portal.' },
];

const COLUMNS: Column[] = [
  { label: 'Payee', value: (r) => <>{str(r.values.payee)}{str(r.values.requestTitle) && <Typography variant="caption" color="text.secondary" component="div">{str(r.values.requestTitle)}</Typography>}</> },
  { label: 'Period', value: (r) => [formatDate(str(r.values.periodStart)), formatDate(str(r.values.periodEnd))].filter((x) => x && x !== '—').join(' – ') || '—' },
  { label: 'Collected', value: (r) => formatMoney(num(r.values.collected)), align: 'right' },
  { label: 'Asked for', value: (r) => formatMoney(num(r.values.amountRequested)), align: 'right' },
];

export function Payouts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [reviewing, setReviewing] = useState<PortalRecord | null>(null);
  const [paying, setPaying] = useState<PortalRecord | null>(null);
  const [asking, setAsking] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const details = (r: PortalRecord, act: string, start: (r: PortalRecord) => void) => (
    <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
      <Button size="small" color="inherit" onClick={() => setOpen(r.id)}>Details</Button>
      {manager && <Button size="small" onClick={() => start(r)}>{act}</Button>}
    </Stack>
  );
  const done = () => {
    setReviewing(null);
    setPaying(null);
    setTick((t) => t + 1);
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Release requests from partners, suppliers and contractors, and when payouts go out." actions={<WriteButton variant="contained" size="medium" onClick={() => setAsking(true)}>Ask for releases</WriteButton>} />
      {!manager && <ReadOnlyNote />}
      <DueCard tick={tick} />
      <Queue
        title="Waiting for review"
        module="payouts"
        status="pending"
        columns={COLUMNS}
        empty="No release is waiting for review."
        tick={tick}
        action={(r) => details(r, 'Review', setReviewing)}
      />
      <Queue
        title="Approved, to pay"
        module="payouts"
        status="approved"
        columns={[...COLUMNS.slice(0, 1), { label: 'Pay on', value: (r) => formatDate(str(r.values.dueOn)) }, { label: 'Approved', value: (r) => formatMoney(num(r.values.approvedAmount)), align: 'right' }]}
        empty="Nothing approved is waiting to be paid."
        tick={tick}
        action={(r) => details(r, 'Record payout', setPaying)}
      />
      <FailedList module="payouts" tick={tick} retryLabel="Pay again" retry={(r) => payRelease(org.slug, r.id, { outcome: 'retry', reference: '', note: '' })} onDone={done} />
      <SettingsForm title="Payout schedule" fields={SCHEDULE} schema={scheduleSchema} />
      <PaidList module="payouts" tick={tick} />
      <Log module="payouts" title="All payment releases" />
      {asking && <AskDialog onClose={() => setAsking(false)} onDone={(request) => { setAsking(false); setOpen(request); done(); }} />}
      {open && <ReleaseDrawer key={open} id={open} onClose={() => setOpen(null)} onChange={done} />}
      {reviewing && <ReviewDialog release={reviewing} onClose={() => setReviewing(null)} onDone={done} />}
      {paying && <PaidDialog release={paying} onClose={() => setPaying(null)} onDone={done} />}
    </Stack>
  );
}

export function ReviewDialog({ release, onClose, onDone }: Readonly<{ release: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const requested = num(release.values.amountRequested) ?? 0;
  const collected = num(release.values.collected);
  const form = useSchemaForm(releaseSchema(requested, collected), {
    defaultValues: { status: 'approved', approvalType: 'full', approvedAmount: '', approvalReason: '', fundingNote: '' },
    onSubmit: async (values) => {
      await reviewRelease(org.slug, release.id, { ...values, approvedAmount: values.approvedAmount ?? null });
      onDone();
    },
  });
  const [status, type, part] = form.watch(['status', 'approvalType', 'approvedAmount']);
  const approved = status === 'approved';
  const partial = approved && type === 'partial';
  const shortfall = approved && collected !== null ? (partial ? Number(part) || 0 : requested) - collected : 0;
  return (
    <FormDialog
      form={form} title={`Review release for ${str(release.values.payee)}`} description={`Asked for ${formatMoney(requested)}${collected === null ? '' : `, collected ${formatMoney(collected)}`}.`}
      submitLabel={approved ? 'Approve' : 'Reject'} danger={!approved} onClose={onClose}
    >
      <FormSelect name="status" label="Decision" options={[{ value: 'approved', label: 'Approve' }, { value: 'rejected', label: 'Reject' }]} />
      {approved && <FormSelect name="approvalType" label="Release" options={[{ value: 'full', label: 'In full' }, { value: 'partial', label: 'In part' }]} />}
      {partial && <FormMoney name="approvedAmount" label="Amount to release" />}
      <FormText name="approvalReason" label="Reason" hint="Required to reject or release in part." multiline minRows={2} />
      {shortfall > 0 && (
        <>
          <Alert severity="warning">This pays {formatMoney(shortfall)} more than was collected.</Alert>
          <FormText name="fundingNote" label="Who funds the shortfall" multiline minRows={2} />
        </>
      )}
    </FormDialog>
  );
}

function PaidDialog({ release, onClose, onDone }: Readonly<{ release: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  return (
    <OutcomeDialog
      title={`Payout to ${str(release.values.payee)}`} description={`Approved: ${formatMoney(num(release.values.approvedAmount))}.`} why="What went wrong" wallet={str(release.values.payeeEmail) !== ''} onClose={onClose}
      save={async (outcome) => {
        await payRelease(org.slug, release.id, outcome);
        onDone();
      }}
    />
  );
}
