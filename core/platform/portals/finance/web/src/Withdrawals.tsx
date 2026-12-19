/**
 * Withdrawals: payees take out what they have earned. Finance approves, approves part or rejects each request (an
 * unverified account needs an acknowledgement), then records what the bank did; one the bank sent back can be sent
 * again. Every step lands in the request's log. The minimum a payee may withdraw is set here too.
 */
import { formatDateTime, FormCheckbox, formatMoney, FormDialog, FormMoney, FormSelect, FormText, SectionHeader, usePortal, useSchemaForm, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { decideWithdrawal, jsonList, num, settleWithdrawal, str } from './api.ts';
import { Empty, Log, PaysTo, Queue, ReadOnlyNote, Status, useManager, type Column } from './common.tsx';
import { OutcomeDialog } from './Dialogs.tsx';
import { DueCard } from './DueCard.tsx';
import { FailedList } from './FailedList.tsx';
import { PaidList } from './PaidList.tsx';
import { minimumsSchema, withdrawalSchema } from './schemas.ts';
import { SettingsForm, type SettingField } from './SettingsForm.tsx';

const MINIMUMS: SettingField[] = [
  { key: 'minWithdrawalPartner', label: 'Partners ({currency})', kind: 'number' },
  { key: 'minWithdrawalSupplier', label: 'Suppliers ({currency})', kind: 'number' },
  { key: 'minWithdrawalAffiliate', label: 'Affiliates ({currency})', kind: 'number' },
  { key: 'minWithdrawalContractor', label: 'Contractors ({currency})', kind: 'number' },
];

export const accountText = (r: PortalRecord): string =>
  str(r.values.method) === 'upi' ? str(r.values.upiId) : `${str(r.values.accountHolder)} ••••${str(r.values.accountNumber).slice(-4)} ${str(r.values.ifsc)}`;

const COLUMNS: Column[] = [
  { label: 'Payee', value: (r) => str(r.values.payee) },
  { label: 'Type', value: (r) => str(r.values.payeeType) },
  { label: 'Account', value: (r) => `${accountText(r)}${r.values.accountVerified === true ? '' : ' (not verified)'}` },
  { label: 'Asked for', value: (r) => formatMoney(num(r.values.amountRequested)), align: 'right' },
];

type LogLine = { at: string; by: string; action: string; note: string | null };

export function Withdrawals({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [deciding, setDeciding] = useState<PortalRecord | null>(null);
  const [settling, setSettling] = useState<PortalRecord | null>(null);
  const [logOf, setLogOf] = useState<PortalRecord | null>(null);
  const [tick, setTick] = useState(0);
  const done = () => {
    setDeciding(null);
    setSettling(null);
    setTick((t) => t + 1);
  };
  const approvedColumns: Column[] = [...COLUMNS.slice(0, 3), { label: 'Approved', value: (r) => formatMoney(num(r.values.approvedAmount)), align: 'right' }, { label: 'Status', value: (r) => <Status value={r.values.status} /> }];
  const settleAction = (r: PortalRecord) => (
    <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
      <Button size="small" onClick={() => setLogOf(r)}>Log</Button>
      {manager && <Button size="small" onClick={() => setSettling(r)}>Record payout</Button>}
    </Stack>
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Requests to withdraw earnings, their decisions and payouts, and the minimum per payee type." />
      {!manager && <ReadOnlyNote />}
      <DueCard tick={tick} />
      <Queue title="Waiting for a decision" module="withdrawals" status="pending" columns={COLUMNS} empty="No withdrawal is waiting." tick={tick}
        action={(r) => manager && <Button size="small" onClick={() => setDeciding(r)}>Decide</Button>} />
      <Queue title="Approved, to pay" module="withdrawals" status="approved" columns={approvedColumns} empty="Nothing approved is waiting to be paid." tick={tick} action={settleAction} />
      <Queue title="Approved in part, to pay" module="withdrawals" status="partially-approved" columns={approvedColumns} empty="Nothing approved in part is waiting." tick={tick} action={settleAction} />
      <Queue title="At the bank" module="withdrawals" status="processing" columns={approvedColumns} empty="No payout is at the bank." tick={tick} action={settleAction} />
      <FailedList module="withdrawals" tick={tick} retryLabel="Send again" retry={(r) => settleWithdrawal(org.slug, r.id, { outcome: 'processing', reference: '', note: '' })} other={{ label: 'Reject', act: setDeciding }} onDone={done} />
      <SettingsForm title="Minimum withdrawal" fields={MINIMUMS} schema={minimumsSchema} />
      <PaidList module="withdrawals" tick={tick} />
      <Log module="withdrawals" title="All withdrawals" />
      {deciding && <DecideDialog withdrawal={deciding} onClose={() => setDeciding(null)} onDone={done} />}
      {settling && <SettleDialog withdrawal={settling} onClose={() => setSettling(null)} onDone={done} />}
      {logOf && (
        <Dialog open onClose={() => setLogOf(null)} fullWidth maxWidth="sm">
          <DialogTitle>Log for {str(logOf.values.payee)}</DialogTitle>
          <DialogContent>
            {jsonList<LogLine>(logOf.values.log).length === 0 ? <Empty>Nothing has happened yet.</Empty> : (
              <List dense>
                {jsonList<LogLine>(logOf.values.log).map((l) => (
                  <ListItem key={`${l.at}-${l.action}`} disableGutters>
                    <ListItemText primary={`${l.action} by ${l.by}`} secondary={`${formatDateTime(l.at)}${l.note ? ` · ${l.note}` : ''}`} />
                  </ListItem>
                ))}
              </List>
            )}
          </DialogContent>
          <DialogActions><Button onClick={() => setLogOf(null)}>Close</Button></DialogActions>
        </Dialog>
      )}
    </Stack>
  );
}

const DECISIONS = [{ value: 'approve', label: 'Approve in full', submit: 'Approve' }, { value: 'partial', label: 'Approve part', submit: 'Approve part' }, { value: 'reject', label: 'Reject', submit: 'Reject' }];

export function DecideDialog({ withdrawal, onClose, onDone }: Readonly<{ withdrawal: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const requested = num(withdrawal.values.amountRequested) ?? 0;
  const verified = withdrawal.values.accountVerified === true;
  // One the bank sent back was approved before: what is left is to send it again, or to reject it.
  const sentBack = withdrawal.values.status === 'failed';
  const form = useSchemaForm(withdrawalSchema(requested, verified), {
    defaultValues: { decision: sentBack ? 'reject' : 'approve', approvedAmount: '', reason: '', acknowledgeUnverifiedAccount: false },
    onSubmit: async ({ approvedAmount, ...values }) => {
      await decideWithdrawal(org.slug, withdrawal.id, { ...values, approvedAmount: String(approvedAmount ?? '') });
      onDone();
    },
  });
  const decision = form.watch('decision');
  return (
    <FormDialog
      form={form} title={`Withdrawal by ${str(withdrawal.values.payee)}`} description={`${formatMoney(requested)} to ${accountText(withdrawal)}.`}
      submitLabel={DECISIONS.find((d) => d.value === decision)!.submit} danger={decision === 'reject'} onClose={onClose}
    >
      {!verified && <Alert severity="warning">This account is not verified.</Alert>}
      <PaysTo record={withdrawal} module="withdrawals" />
      {sentBack ? <Alert severity="info">When it came from their wallet, the money goes back there.</Alert> : <FormSelect name="decision" label="Decision" options={DECISIONS} />}
      {decision === 'partial' && <FormMoney name="approvedAmount" label="Amount to approve" />}
      <FormText name="reason" label="Reason" hint="The payee reads this." multiline minRows={2} />
      {!verified && decision !== 'reject' && <FormCheckbox name="acknowledgeUnverifiedAccount" label="I checked this account with the payee" />}
    </FormDialog>
  );
}

function SettleDialog({ withdrawal, onClose, onDone }: Readonly<{ withdrawal: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  return (
    <OutcomeDialog
      title={`Payout to ${str(withdrawal.values.payee)}`} description={`${formatMoney(num(withdrawal.values.approvedAmount))} to ${accountText(withdrawal)}.`} sent why="Why it failed" missing="Say why the payout failed." onClose={onClose}
      save={async (outcome) => {
        await settleWithdrawal(org.slug, withdrawal.id, outcome);
        onDone();
      }}
    >
      <PaysTo record={withdrawal} module="withdrawals" />
    </OutcomeDialog>
  );
}
