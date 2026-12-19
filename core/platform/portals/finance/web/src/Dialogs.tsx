/** Two forms several pages ask with: a few words before something is done, and how money that went out ended. */
import { FormDialog, FormSelect, FormText, useSchemaForm, type FormOption } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import type { ReactNode } from 'react';
import { noteSchema, outcomeSchema } from './schemas.ts';

/** Fields two beside each other, under each other on a phone. */
export const Two = ({ children }: Readonly<{ children: ReactNode }>) => (
  <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: 'repeat(2, minmax(0, 1fr))' } }}>{children}</Box>
);

export const DECISIONS: FormOption[] = [{ value: 'approved', label: 'Approve' }, { value: 'rejected', label: 'Reject' }];

type Frame = Readonly<{ title: string; description?: ReactNode; submitLabel?: string; danger?: boolean; onClose: () => void; children?: ReactNode }>;

/** Asks for one note, says `missing` without it, and gives it to `save`. */
export function NoteDialog({ label, hint, missing, max, rows, save, children, ...frame }: Frame & Readonly<{ label: string; hint?: string; missing: string; max?: number; rows?: number; save: (note: string) => Promise<void> }>) {
  const form = useSchemaForm(noteSchema(missing, max), { defaultValues: { note: '' }, onSubmit: ({ note }) => save(note) });
  return (
    <FormDialog {...frame} form={form}>
      {children}
      <FormText name="note" label={label} hint={hint} multiline={Boolean(rows)} minRows={rows} />
    </FormDialog>
  );
}

export type Outcome = { outcome: string; reference: string; note: string };
const SENT: FormOption = { value: 'processing', label: 'Sent to the bank' };
const ENDS: FormOption[] = [{ value: 'paid', label: 'Paid' }, { value: 'failed', label: 'Failed' }];
const WALLET: FormOption = { value: 'wallet', label: 'Not paid out: it goes to their wallet' };

/** Writes down how a payout ended; `sent` also offers that it is only on its way, `missing` makes a failure say why, `wallet` offers to keep it for the payee. */
export function OutcomeDialog({ sent, wallet, why, missing, save, children, ...frame }: Frame & Readonly<{ sent?: boolean; wallet?: boolean; why: string; missing?: string; save: (outcome: Outcome) => Promise<void> }>) {
  const form = useSchemaForm(outcomeSchema(missing), { defaultValues: { outcome: 'paid', reference: '', note: '' }, onSubmit: save });
  const outcome = form.watch('outcome');
  return (
    <FormDialog {...frame} form={form} submitLabel="Record">
      {children}
      <FormSelect name="outcome" label="Outcome" options={[...(sent ? [SENT] : []), ...ENDS, ...(wallet ? [WALLET] : [])]} />
      {outcome === 'paid' && <FormText name="reference" label="Bank reference" />}
      {outcome === 'failed' && <FormText name="note" label={why} multiline minRows={2} />}
    </FormDialog>
  );
}
