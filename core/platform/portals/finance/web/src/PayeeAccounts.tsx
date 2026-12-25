/**
 * Accounts payees sent themselves from the client portal. A person checks each with the bank first; only a verified one
 * can be paid to.
 */
import { Card, formatDateTime, RevealNumber, SectionHeader, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { BankName, CheckDialog } from './BankChecks.tsx';
import { checkPayeeAccount, payeeAccountNumber, payeeAccountsPath, type PayeeAccount, type PayeeAccounts as Answer } from './books.ts';
import { Loaded, ReadOnlyNote, Rows, Status, Tiles, useManager, type Cell } from './common.tsx';
import { methodName } from './methods.ts';

const WAITING: Array<Cell<PayeeAccount>> = [
  { label: 'Payee', value: (a) => a.email },
  { label: 'Name on the account', value: (a) => a.holder || '—' },
  { label: 'Paid by', value: (a) => methodName(a.method) },
  { label: 'Account', value: (a) => [a.ifsc, a.upi || a.number].filter(Boolean).join(' · ') },
  { label: 'Sent', value: (a) => formatDateTime(a.at) },
];
const CHECKED: Array<Cell<PayeeAccount>> = [
  ...WAITING.slice(0, 4),
  { label: 'Result', value: (a) => <Status value={a.status} /> },
  { label: 'Name at the bank', value: (a) => <BankName name={a.registeredName} match={a.match} /> },
  { label: 'Reference and note', value: (a) => [a.reference, a.note].filter(Boolean).join(' · ') || '—' },
  { label: 'Checked', value: (a) => `${formatDateTime(a.checkedAt)}, ${a.checkedBy}` },
];

export function PayeeAccounts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const answer = useApi<Answer>(payeeAccountsPath(org.slug));
  const [checking, setChecking] = useState<PayeeAccount | null>(null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Accounts payees sent you to be paid on. Check each one with the bank before money goes there." />
      {!manager && <ReadOnlyNote />}
      <Loaded from={answer}>
        {(d) => {
          const checked = d.accounts.filter((a) => a.status !== 'waiting');
          return (
            <>
              <Tiles items={[['To check', d.waiting], ['Verified', checked.filter((a) => a.status === 'verified').length], ['Did not pass', checked.filter((a) => a.status === 'failed').length]]} />
              <Card title="To check">
                <Rows label="To check" rows={d.accounts.filter((a) => a.status === 'waiting')} columns={WAITING} keyOf={(a) => a.id} empty="No account waits for a check."
                  action={(a) => manager && <Button size="small" aria-label={`Check the account of ${a.email}`} onClick={() => setChecking(a)}>Check</Button>} />
              </Card>
              <Card title="Checked"><Rows label="Checked" rows={checked} columns={CHECKED} keyOf={(a) => a.id} empty="No account was checked yet." /></Card>
            </>
          );
        }}
      </Loaded>
      {checking && (
        <CheckDialog
          whose={checking.email} onClose={() => setChecking(null)} onDone={() => { setChecking(null); answer.reload(); }}
          save={async (values) => (await checkPayeeAccount(org.slug, checking.id, values)).account.match}
          account={<>{checking.holder || checking.email}, {methodName(checking.method)}: <RevealNumber masked={checking.upi || checking.number} reveal={() => payeeAccountNumber(org.slug, checking.id)} /></>}
        />
      )}
    </Stack>
  );
}
