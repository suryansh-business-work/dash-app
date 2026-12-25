/**
 * Bank account: the salary account on my HR record, and asking HR to change it. A change needs proof (a cancelled
 * cheque or the first page of the passbook) and waits for HR; one change waits at a time.
 */
import { Card, FormDialog, FormText, formatDateTime, KeyValues, ScrollBox, SectionHeader, useApi, usePortal, useSchemaForm, type FileValue, type PortalRecord, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { mePath, minePath, requestBankChange, str, withdrawBankChange, type Me, type Mine } from './api.ts';
import { Empty, Loading, NoRecord, Problem, Status, More } from './common.tsx';
import { FormUpload } from './FormUpload.tsx';
import { bankSchema } from './schemas.ts';

const masked = (n: string) => (n.length > 4 ? `••••${n.slice(-4)}` : n);

export function Bank({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const me = useApi<Me>(mePath(org.slug));
  const changes = useApi<Mine>(minePath(org.slug, 'bank-changes'));
  const [asking, setAsking] = useState(false);
  const [withdrawing, setWithdrawing] = useState<PortalRecord | null>(null);

  if (me.loading && !me.data) return <Loading />;
  if (me.error && !me.data) return <Problem error={me.error} retry={me.reload} />;
  const profile = me.data?.profile;
  if (!profile) return <Stack spacing={2}><SectionHeader title={title} /><NoRecord /></Stack>;
  const v = profile.values;
  const history = changes.data?.items ?? [];
  const waiting = history.some((c) => c.values.status === 'pending');
  const exited = v.status === 'exited';

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Your salary is paid into this account. Nothing changes until HR approves a new one."
        actions={<Button variant="contained" color="inherit" disabled={waiting || exited} onClick={() => setAsking(true)}>Change account</Button>}
      />
      {waiting && <Alert severity="info">You already have a bank change waiting for HR.</Alert>}
      {exited && <Alert severity="info">Your employment has ended, so your bank details are read-only.</Alert>}
      <Card title="Salary account">
        {str(v.bankAccountMasked) || str(v.ifsc) ? (
          <KeyValues items={[['Account holder', str(v.bankAccountName)], ['Account', str(v.bankAccountMasked)], ['IFSC', str(v.ifsc)], ['Bank', str(v.bankName)]]} />
        ) : <Empty>HR has no salary account for you yet.</Empty>}
      </Card>
      <Card title="Changes you asked for">
        {changes.error && <Problem error={changes.error} retry={changes.reload} />}
        {history.length === 0 ? <Empty>No changes yet.</Empty> : (
          <ScrollBox label="Changes you asked for">
            <Table size="small" aria-label="Changes you asked for">
              <TableHead>
                <TableRow>
                  <TableCell>Asked on</TableCell>
                  <TableCell>Account</TableCell>
                  <TableCell>IFSC</TableCell>
                  <TableCell>Status</TableCell>
                  <TableCell />
                </TableRow>
              </TableHead>
              <TableBody>
                {history.map((c) => (
                  <TableRow key={c.id}>
                    <TableCell>{formatDateTime(c.createdAt)}</TableCell>
                    <TableCell>{str(c.values.accountName)} · {masked(str(c.values.accountNumber))}</TableCell>
                    <TableCell>{str(c.values.ifsc)}</TableCell>
                    <TableCell>
                      <Status value={c.values.status} rejected="Rejected" />
                      {str(c.values.hrNote) && <Typography variant="caption" color="text.secondary" component="div">HR: {str(c.values.hrNote)}</Typography>}
                    </TableCell>
                    <TableCell align="right">
                      {c.values.status === 'pending' && <Button size="small" color="inherit" onClick={() => setWithdrawing(c)}>Withdraw</Button>}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      {withdrawing && (
        <FormDialog
          title="Withdraw this change?"
          description="Your salary stays in the account you have now, and you can ask for another change."
          submitLabel="Withdraw"
          busyLabel="Withdrawing…"
          danger
          onClose={() => setWithdrawing(null)}
          onSubmit={async () => {
            await withdrawBankChange(org.slug, withdrawing.id);
            setWithdrawing(null);
            changes.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
      {asking && (
        <BankChangeDialog
          onClose={() => setAsking(false)}
          onDone={() => {
            setAsking(false);
            changes.reload();
          }}
        />
      )}
    </Stack>
  );
}

const DIGITS = { htmlInput: { inputMode: 'numeric' } } as const;
const TYPED = { htmlInput: { inputMode: 'numeric', onPaste: (e: { preventDefault: () => void }) => e.preventDefault() } } as const;

export function BankChangeDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const [uploading, setUploading] = useState(false);
  const form = useSchemaForm(bankSchema, {
    defaultValues: { accountName: '', accountNumber: '', confirmNumber: '', ifsc: '', bankName: '', reason: '', proof: null as FileValue | null },
    onSubmit: async (values) => {
      await requestBankChange(org.slug, values);
      onDone();
    },
  });

  return (
    <FormDialog
      title="Change salary account"
      description="HR checks the proof before your salary goes to the new account."
      submitLabel="Send to HR"
      busyLabel="Sending…"
      disabled={uploading}
      form={form}
      onClose={onClose}
    >
      <FormText name="accountName" label="Name on the account" />
      <FormText name="accountNumber" label="Account number" slotProps={DIGITS} />
      <FormText name="confirmNumber" label="Account number again" autoComplete="off" slotProps={TYPED} />
      <FormText name="ifsc" label="IFSC" />
      <FormUpload name="proof" label="Proof" empty="Upload proof (image or PDF)" module="bank-changes" onBusy={setUploading} />
      <More title={t('Bank name and reason')}>
        <FormText name="bankName" label="Bank" />
        <FormText name="reason" label="Why it changes" multiline minRows={2} />
      </More>
    </FormDialog>
  );
}
