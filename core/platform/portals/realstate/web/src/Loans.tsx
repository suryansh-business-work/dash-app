/** Home loans of the buyers: where each stands with which bank, what is sanctioned and what the bank has paid out. */
import { FormDialog, FormMoney, FormSelect, FormText, recordApi, rules, Stat, useApi, useChoices, usePortal, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { Loan } from './api.ts';
import { Choice, Line, Lines, Loaded, money, Page, send, Side, useDesk } from './common.tsx';

export const loanSchema = y.object({
  loanStatus: y.string().required('Choose where it stands.'),
  loanBank: y.string().default(''),
  loanAmount: rules.money().transform((v, typed) => (typed === '' ? undefined : v)).typeError('Enter a number').optional(),
  loanReference: rules.text(100),
  loanContact: rules.text(200),
});

function Edit({ loan, onClose, done }: Readonly<{ loan: Loan; onClose: () => void; done: () => void }>) {
  const { org } = usePortal();
  const status = useChoices('bookings', 'loanStatus');
  const banks = useChoices('bookings', 'loanBank');
  const form = useSchemaForm(loanSchema, {
    defaultValues: { loanStatus: loan.loanStatus, loanBank: loan.loanBank, loanAmount: loan.loanAmount ? String(loan.loanAmount) : '', loanReference: loan.loanReference, loanContact: loan.loanContact },
    onSubmit: async (v: InferType<typeof loanSchema>) => {
      await send('PUT', recordApi(org.slug, 'bookings', loan.id), { values: { ...v, loanBank: v.loanBank || null, loanAmount: v.loanAmount ?? null }, version: loan.version });
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={`Home loan of ${loan.number}`} onClose={onClose}>
      <Side>
        <FormSelect name="loanStatus" label="Where it stands" options={status.offered(loan.loanStatus)} required />
        <FormSelect name="loanBank" label="Bank" options={banks.offered(loan.loanBank)} none="" />
        <FormMoney name="loanAmount" label="Sanctioned" />
        <FormText name="loanReference" label="Application number" />
      </Side>
      <FormText name="loanContact" label="Bank's officer and phone" />
    </FormDialog>
  );
}

export function Loans({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('loans');
  const state = useApi<{ rows: Loan[] }>(desk.api('loans'));
  const [editing, setEditing] = useState<Loan | null>(null);
  return (
    <Page title={title} description="Money the bank pays out is recorded as a receipt paid by loan; it counts here by itself.">
      <Loaded state={state}>
        {({ rows }) => (
          <Stack spacing={2}>
            <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))' }}>
              <Stat label="Buyers with a loan" value={rows.length} />
              <Stat label="Sanctioned" value={money(rows.reduce((n, r) => n + r.loanAmount, 0))} />
              <Stat label="Paid out by banks" value={money(rows.reduce((n, r) => n + r.loanDisbursed, 0))} />
            </Box>
            <Lines title="Loans" empty="No buyer has a loan yet. Set it on a booking.">
              {rows.map((r) => (
                <Line
                  key={r.id} main={`${r.number} · ${r.buyer} · ${r.unit}`}
                  detail={[r.loanBank, r.loanAmount > 0 && `${money(r.loanAmount)} sanctioned`, `${money(r.loanDisbursed)} paid out`, r.loanReference].filter(Boolean).join(' · ')}
                  end={<Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}><Choice module="bookings" field="loanStatus" value={r.loanStatus} /><Button size="small" onClick={() => setEditing(r)}>Update</Button></Stack>}
                />
              ))}
            </Lines>
          </Stack>
        )}
      </Loaded>
      {editing && <Edit loan={editing} onClose={() => setEditing(null)} done={state.reload} />}
    </Page>
  );
}
