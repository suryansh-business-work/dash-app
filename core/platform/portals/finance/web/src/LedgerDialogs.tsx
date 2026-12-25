/** The ledger's forms: an expense with its bill and how it was paid back, and the refunds received against it. */
import { dates, FormAutocomplete, formatDate, FormCheckbox, FormDate, formatMoney, FormDialog, FormMoney, FormRecordInput, FormSelect, FormText, usePortal, useSchemaForm, type FileValue, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { addLedgerRefund, createLedger, jsonList, num, removeLedgerRefund, str, updateLedger, type LedgerNames, type LedgerRefund, type Options } from './api.ts';
import { Empty } from './common.tsx';
import { Two } from './Dialogs.tsx';
import { choices } from './LedgerFilters.tsx';
import { RelatedField } from './Related.tsx';
import { ledgerRefundSchema, ledgerSchema } from './schemas.ts';

/** The bill of an expense: one file. */
export const billOf = (r: PortalRecord | null): FileValue[] => {
  const v = r?.values.attachment;
  return Array.isArray(v) ? (v as unknown as FileValue[]) : [];
};

type Draft = {
  description: string; date: string; category: string; amount: string; vendor: string; paymentMethod: string; reference: string;
  relatedType: string; relatedTo: string; relatedRecord: string; paidBy: string; costCentre: string; dueDate: string; compensationMethod: string; compensatedAmount: string; compensationDate: string;
  compensationReference: string; compensationRejected: boolean; attachment: FileValue[];
};

const draftOf = (r: PortalRecord | null): Draft => ({
  description: str(r?.values.description), date: str(r?.values.date) || dates.todayKey(), category: str(r?.values.category),
  amount: r ? String(num(r.values.amount) ?? '') : '', vendor: str(r?.values.vendor), paymentMethod: str(r?.values.paymentMethod),
  reference: str(r?.values.reference), relatedType: str(r?.values.relatedType), relatedTo: str(r?.values.relatedTo), relatedRecord: str(r?.values.relatedRecord), paidBy: str(r?.values.paidBy),
  costCentre: str(r?.values.costCentre), dueDate: str(r?.values.dueDate),
  compensationMethod: str(r?.values.compensationMethod), compensatedAmount: r && num(r.values.compensatedAmount) ? String(num(r.values.compensatedAmount)) : '',
  compensationDate: str(r?.values.compensationDate), compensationReference: str(r?.values.compensationReference),
  compensationRejected: r?.values.compensationStatus === 'rejected', attachment: billOf(r),
});

export function LedgerDialog({ entry, options, names, onClose, onDone }: Readonly<{ entry: PortalRecord | null; options: Options | null; names: LedgerNames | null; onClose: () => void; onDone: (saved: PortalRecord) => void }>) {
  const { org, definition } = usePortal();
  const form = useSchemaForm(ledgerSchema(num(entry?.values.refundTotal) ?? 0), {
    defaultValues: draftOf(entry),
    onSubmit: async (values) => {
      const saved = entry ? await updateLedger(org.slug, entry.id, { ...values, version: entry.version }) : await createLedger(org.slug, values);
      onDone(saved.record);
    },
  });
  const now = form.watch();
  const list = (kind: string, key: keyof Draft) => choices(options, kind, String(now[key])).map((o) => ({ value: o.key, label: o.label }));
  const known = (offered: readonly string[] = []) => [...new Set(offered)].map((value) => ({ value, label: value }));
  const billField = definition.modules.find((m) => m.id === 'ledger')!.fields.find((f) => f.key === 'attachment')!;
  return (
    <FormDialog form={form} title={entry ? 'Edit expense' : 'New expense'} maxWidth="md" onClose={onClose}>
      <FormText name="description" label="What was it for" />
      <Two>
        <FormDate name="date" label="Spent on" />
        <FormMoney name="amount" label="Amount" />
        <FormSelect name="category" label="Category" options={list('category', 'category')} />
        <FormSelect name="paymentMethod" label="Paid with" options={list('payment-method', 'paymentMethod')} />
      </Two>
      <MoreFields title={t('Supplier and bill')} defaultExpanded={Boolean(entry?.values.vendor || entry?.values.reference || entry?.values.dueDate || billOf(entry).length)}>
        <Stack spacing={2}>
          <Two>
            <FormAutocomplete name="vendor" label="Vendor" freeSolo options={known(names?.vendors)} />
            <FormText name="reference" label="Bill or reference" />
          </Two>
          <FormDate name="dueDate" label="Pay the supplier by" hint="Fill it in for a bill that is not paid yet: it waits on Bills to pay." />
          <FormRecordInput field={billField} module="ledger" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('What it was spent on')} defaultExpanded={Boolean(entry?.values.costCentre || entry?.values.relatedType)}>
        <Stack spacing={2}>
          <FormSelect name="costCentre" label="Cost centre" none="None" options={list('cost-centre', 'costCentre')} />
          <Two>
            <FormSelect name="relatedType" label="Spent on a" none="None" options={list('related-type', 'relatedType')} onChange={() => form.setValue('relatedRecord', '')} />
            <RelatedField names={names} />
          </Two>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Reimbursement')} defaultExpanded={Boolean(entry?.values.paidBy || num(entry?.values.compensatedAmount))}>
        <Stack spacing={2}>
          <FormAutocomplete name="paidBy" label="Paid by (if someone paid from their pocket)" freeSolo options={known(names?.people)} />
          <Typography variant="subtitle2" component="h4">Paying them back</Typography>
          <Two>
            <FormMoney name="compensatedAmount" label="Paid back so far" />
            <FormSelect name="compensationMethod" label="How" none="None" options={list('compensation-method', 'compensationMethod')} />
            <FormDate name="compensationDate" label="Paid back on" />
            <FormText name="compensationReference" label="Reference" />
          </Two>
          <FormCheckbox name="compensationRejected" label="Will not be paid back" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

export function RefundsDialog({ entry, onClose, onChanged }: Readonly<{ entry: PortalRecord; onClose: () => void; onChanged: (next: PortalRecord) => void }>) {
  const { org } = usePortal();
  const refunds = jsonList<LedgerRefund>(entry.values.refunds);
  const left = Math.round(((num(entry.values.amount) ?? 0) - (num(entry.values.refundTotal) ?? 0)) * 100) / 100;
  const [problem, setProblem] = useState('');
  const form = useSchemaForm(ledgerRefundSchema(left), {
    defaultValues: { date: dates.todayKey(), amount: '', note: '' },
    onSubmit: async (values) => {
      const saved = await addLedgerRefund(org.slug, entry.id, values);
      form.reset();
      onChanged(saved.record);
    },
  });
  const remove = async (id: string) => {
    setProblem('');
    try {
      onChanged((await removeLedgerRefund(org.slug, entry.id, id)).record);
    } catch (error) {
      setProblem((error as Error).message);
    }
  };
  return (
    <FormDialog
      form={form} title={`Refunds on “${str(entry.values.description)}”`} description={`${formatMoney(left)} of ${formatMoney(num(entry.values.amount))} can still be refunded.`} submitLabel="Add refund" onClose={onClose}
    >
      {problem && <Alert severity="error">{problem}</Alert>}
      {refunds.length === 0 ? <Empty>No refund received yet.</Empty> : (
        <List dense aria-label="Refunds">
          {refunds.map((r) => (
            <ListItem key={r.id} disableGutters secondaryAction={<Button size="small" onClick={() => void remove(r.id)}>Remove</Button>}>
              <ListItemText primary={`${formatMoney(r.amount)} on ${formatDate(r.date)}`} secondary={r.note || undefined} />
            </ListItem>
          ))}
        </List>
      )}
      <Two>
        <FormDate name="date" label="Refund date" />
        <FormMoney name="amount" label="Refund amount" />
      </Two>
      <FormText name="note" label="Note" />
    </FormDialog>
  );
}
