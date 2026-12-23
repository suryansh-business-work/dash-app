/** The bank account a seller is paid into and how its check went. The seller (or a manager for them) gives it; Integrations checks it with the payout connection, and only the last four characters of the number are kept. */
import { notifySuccess, Problem, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { AskDialog, useShop, type Ask } from '../common.tsx';
import { label, send, when } from './parts.tsx';

export type Bank = { holder: string; bank: string; code: string; last4: string; status: string; registeredName: string; note: string; by: string; checkedAt: string | null };
export const BANK_STATUS: Record<string, string> = { verified: 'Checked', mismatch: 'Another name at the bank', unchecked: 'Not checked' };

const ASKS: readonly Ask[] = [
  { key: 'holder', label: 'Name on the account', required: true },
  { key: 'bank', label: 'Bank' },
  { key: 'code', label: 'Bank code of the branch', required: true, help: 'IFSC, sort code or routing number.' },
  { key: 'number', label: 'Account number', required: true, help: 'Only its last four characters are kept.' },
];

/** `path`: the account's address in the API; `can`: whether this person may give or change it. */
export function BankAccount({ path, can }: Readonly<{ path: string; can: boolean }>) {
  const { api } = useShop();
  const state = useApi<Bank | null>(`${api}/${path}`);
  const [open, setOpen] = useState(false);
  if (state.error) return <Problem error={state.error} retry={state.reload} />;
  if (state.loading && !state.data) return null;
  const b = state.data;
  return (
    <Stack spacing={1}>
      {b ? (
        <>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            {label(BANK_STATUS, b.status)}
            <Typography variant="body2">{[b.holder, b.bank, b.code, `ending ${b.last4}`].filter(Boolean).join(' · ')}</Typography>
          </Stack>
          {b.registeredName && <Typography variant="body2">Name at the bank: {b.registeredName}</Typography>}
          {b.note && <Alert severity="warning">{b.note}</Alert>}
          <Typography variant="caption" color="text.secondary">Given by {b.by}, {when(b.checkedAt)}</Typography>
        </>
      ) : <Typography variant="body2">No bank account given yet.</Typography>}
      {can && <Box><Button variant="outlined" color="inherit" onClick={() => setOpen(true)}>{b ? 'Change the bank account' : 'Give the bank account'}</Button></Box>}
      {open && (
        <AskDialog title="Bank account for payouts" asks={ASKS} start={b ? { holder: b.holder, bank: b.bank, code: b.code } : {}} submitLabel="Save and check" onClose={() => setOpen(false)}
          onSubmit={async (v) => {
            const kept = await send(`${api}/${path}`, v, 'PUT') as Bank;
            notifySuccess(kept.status === 'verified' ? 'Saved. The bank confirmed the account.' : 'Saved, but the account is not confirmed.');
            state.reload();
          }} />
      )}
    </Stack>
  );
}
