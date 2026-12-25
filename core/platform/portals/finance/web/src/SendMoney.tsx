/**
 * Send money: pay someone directly (a salary correction, a refund, a reimbursement). The money goes to a verified
 * account, or to one typed in here twice that Finance confirms they checked. A form sent twice (a double click, a
 * retry) makes one transfer, and a last question says what goes where. Every transfer is logged; Finance records what the bank did with it and
 * sends a failed one again.
 */
import { FormCheckbox, FormField, formatMoney, FormDialog, FormMoney, FormSelect, FormText, SectionHeader, useApi, useConfirm, usePortal, useSchemaForm, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { newRequestId } from './billing.ts';
import { accountsPath, num, sendMoney, settleTransfer, str, type Account } from './api.ts';
import { Log, PaysTo, Queue, ReadOnlyNote, Status, useManager, type Column } from './common.tsx';
import { OutcomeDialog, Two } from './Dialogs.tsx';
import { FailedList } from './FailedList.tsx';
import { methodName, METHODS, methodsFor, type Method } from './methods.ts';
import { PaidList } from './PaidList.tsx';
import { ReferencePicker } from './ReferencePicker.tsx';
import { TRANSFER_CATEGORIES, transferSchema } from './schemas.ts';

const COLUMNS: Column[] = [
  { label: 'Recipient', value: (r) => str(r.values.recipient) },
  { label: 'Category', value: (r) => str(r.values.category) },
  { label: 'Reason', value: (r) => str(r.values.reason) },
  { label: 'Amount', value: (r) => formatMoney(num(r.values.amount)), align: 'right' },
  { label: 'Status', value: (r) => <Status value={r.values.status} /> },
];

export function SendMoney({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [sending, setSending] = useState(false);
  const [settling, setSettling] = useState<PortalRecord | null>(null);
  const [tick, setTick] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  const action = (r: PortalRecord) => manager && <Button size="small" onClick={() => setSettling(r)}>Record outcome</Button>;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Pay someone directly, to a verified account or one you checked."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setSending(true)}>Send money</Button>}
      />
      {!manager && <ReadOnlyNote />}
      {notice && <Alert severity="success" onClose={() => setNotice(null)}>{notice}</Alert>}
      <Queue title="Queued" module="transfers" status="queued" columns={COLUMNS} empty="No transfer is queued." tick={tick} action={action} />
      <Queue title="At the bank" module="transfers" status="processing" columns={COLUMNS} empty="No transfer is at the bank." tick={tick} action={action} />
      <FailedList module="transfers" tick={tick} retryLabel="Send again" retry={(r) => settleTransfer(org.slug, r.id, { outcome: 'processing', reference: '', note: '' })} onDone={() => setTick((t) => t + 1)} />
      <PaidList module="transfers" tick={tick} />
      <Log module="transfers" title="Send money log" />
      {sending && (
        <SendDialog
          onClose={() => setSending(false)}
          onDone={(repeated) => {
            setSending(false);
            setNotice(repeated ? 'This transfer was already queued.' : 'Transfer queued.');
            setTick((t) => t + 1);
          }}
        />
      )}
      {settling && <SettleDialog transfer={settling} onClose={() => setSettling(null)} onDone={() => { setSettling(null); setTick((t) => t + 1); }} />}
    </Stack>
  );
}

export function SendDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (repeated: boolean) => void }>) {
  const { org } = usePortal();
  const accounts = useApi<{ accounts: Account[] }>(accountsPath(org.slug));
  const list = accounts.data?.accounts ?? [];
  const [requestId] = useState(newRequestId);
  const confirm = useConfirm();
  const methods = methodsFor();
  const form = useSchemaForm(transferSchema, {
    defaultValues: {
      recipient: '', recipientEmail: '', accountId: '', method: methods[0]! as string, accountHolder: '', accountNumber: '', accountNumberConfirm: '', ifsc: '', upiId: '', acknowledgeCustom: false,
      amount: '', category: 'reimbursement', reason: '', notes: '', supportingReference: '', supportingUrl: '',
    },
    onSubmit: async ({ amount, ...values }) => {
      const account = list.find((a) => a.id === values.accountId)?.account ?? `${methodName(values.method)}, ${values.upiId || `•••• ${values.accountNumber.slice(-4)}`}`;
      if (!(await confirm({ title: `Send ${formatMoney(amount)} to ${values.recipient}?`, message: `To ${account}. Money that is sent cannot be called back.`, confirmLabel: 'Queue it' }))) return;
      onDone((await sendMoney(org.slug, { ...values, amount: String(amount), requestId })).repeated);
    },
  });
  const [known, method] = form.watch(['accountId', 'method']);
  const way = METHODS[method as Method];
  const choose = (id: string) => {
    const a = list.find((x) => x.id === id);
    if (a?.payee) form.setValue('recipient', a.payee);
    if (a?.payeeEmail) form.setValue('recipientEmail', a.payeeEmail);
  };
  return (
    <FormDialog form={form} title="Send money" submitLabel="Queue transfer" maxWidth="md" onClose={onClose}>
      <FormSelect name="accountId" label="Pay to" none="An account I type in" options={list.map((a) => ({ value: a.id, label: `${a.payee ?? a.holder} · ${a.account}` }))} onChange={choose} hint="A verified account, or one you type in." />
      <FormText name="recipient" label="Recipient" />
      {!known && (
        <>
          <FormSelect name="method" label="Method" options={methods.map((value) => ({ value, label: METHODS[value].label }))} />
          {method === 'upi' ? <FormText name="upiId" label={way.number} /> : (
            <>
              <FormText name="accountHolder" label="Name on the account" />
              <Two>
                <FormText name="accountNumber" label={way.number} autoComplete="off" />
                <FormText name="accountNumberConfirm" label={`${way.number} again`} autoComplete="off" />
              </Two>
              <FormText name="ifsc" label={way.code} />
            </>
          )}
          <FormCheckbox name="acknowledgeCustom" label="I checked this account with the recipient" />
        </>
      )}
      <Two>
        <FormMoney name="amount" label="Amount" />
        <FormSelect name="category" label="Category" options={TRANSFER_CATEGORIES} />
      </Two>
      <FormText name="reason" label="Reason" />
      <MoreFields title={t('Recipient contact')}>
        <Stack spacing={2}>
          <FormText name="recipientEmail" label="Recipient email" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Notes and supporting proof')}>
        <Stack spacing={2}>
          <FormText name="notes" label="Notes" multiline minRows={2} />
          <Two>
            <FormField<string> name="supportingReference">{({ value, onChange, error }) => <ReferencePicker label="Supporting reference" value={value} onChange={onChange} error={error} />}</FormField>
            <FormText name="supportingUrl" label="Supporting link" />
          </Two>
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function SettleDialog({ transfer, onClose, onDone }: Readonly<{ transfer: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  return (
    <OutcomeDialog
      title={`Transfer to ${str(transfer.values.recipient)}`} description={formatMoney(num(transfer.values.amount))} sent={str(transfer.values.status) === 'queued'} why="What went wrong" missing="Say what went wrong." onClose={onClose}
      save={async (outcome) => {
        await settleTransfer(org.slug, transfer.id, outcome);
        onDone();
      }}
    >
      <PaysTo record={transfer} module="transfers" />
    </OutcomeDialog>
  );
}
