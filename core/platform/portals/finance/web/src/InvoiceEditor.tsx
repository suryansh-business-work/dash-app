/**
 * Writes an invoice draft, new or again: who it is for, its lines and terms. The server prices it while it is typed
 * (rates, discounts and rounding are its work), and it stays a draft without a number until it is issued.
 */
import { FormDate, FormDialog, formatMoney, FormNumber, FormRows, FormSelect, FormSwitch, FormText, KeyValues, moneyLabel, useApi, useDebounced, usePortal, useSchemaForm, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type ReactNode } from 'react';
import { jsonList, str } from './api.ts';
import { createInvoice, docSettingsPath, priceInvoice, updateInvoice, type DocSettingsAnswer, type InvoiceDraft, type Line, type LineDraft, type TaxRate, type Totals } from './billing.ts';
import { Two } from './Dialogs.tsx';
import { invoiceSchema } from './schemas.ts';

const newLine = (): LineDraft => ({ description: '', unit: '', quantity: '1', unitPrice: '', discountPct: '0', tax: '', hsn: '' });

/** A kept draft as the form types it; a new one starts with one empty line. */
export function draftFrom(record: PortalRecord | null, inclusive: boolean): InvoiceDraft {
  const v = record?.values ?? {};
  const lines = jsonList<Line>(v.items).map((l) => ({
    description: l.description, unit: l.unit ?? '', quantity: String(l.quantity), unitPrice: String(l.unitPrice ?? 0), discountPct: String(l.discountPct ?? 0), tax: l.tax ?? '', hsn: l.hsn ?? '',
  }));
  return {
    customer: str(v.customer), customerEmail: str(v.customerEmail), customerPhone: str(v.customerPhone), billingAddress: str(v.billingAddress), customerTaxId: str(v.customerTaxId),
    reference: str(v.reference), items: lines.length ? lines : [newLine()], taxInclusive: record ? v.taxInclusive === true : inclusive, issueDate: str(v.issueDate),
    dueDate: str(v.dueDate), paymentUrl: str(v.paymentUrl), terms: str(v.terms), notes: str(v.notes), placeOfSupply: str(v.placeOfSupply),
  };
}

/** The rates a line may take: none, the organization's, and one a kept line still has though it was removed since. */
export function rateChoices(rates: readonly TaxRate[], record: PortalRecord | null): Array<{ value: string; label: string }> {
  const kept = jsonList<Line>(record?.values.items).flatMap((l) => (l.tax ? [{ id: l.tax, name: l.taxName ?? l.tax, pct: l.taxPct ?? 0 }] : []));
  const all = new Map([...kept, ...rates].map((r) => [r.id, `${r.name} (${r.pct}%)`]));
  return [{ value: '', label: 'No tax' }, ...[...all].map(([value, label]) => ({ value, label }))];
}

/** What the draft comes to, priced by the server a moment after the last change; null while no line is written. */
function useTotals(draft: InvoiceDraft): Totals | null {
  const { org } = usePortal();
  const [totals, setTotals] = useState<Totals | null>(null);
  // As text: the form changes its values in place, so only their words tell that something is new.
  const typed = useDebounced(JSON.stringify(draft), 400);
  useEffect(() => {
    let live = true;
    const now = JSON.parse(typed) as InvoiceDraft;
    // A line still being written is left out: the server refuses one without a description or a price.
    const items = now.items.filter((l) => l.description.trim() && l.unitPrice);
    if (!items.length) {
      setTotals(null);
      return undefined;
    }
    priceInvoice(org.slug, { ...now, items }).then((t) => live && setTotals(t), () => live && setTotals(null));
    return () => { live = false; };
  }, [org.slug, typed]);
  return totals;
}

/** What an invoice says: who it is for, its lines, its tax and its words. `days` adds the days it carries itself. */
export function InvoiceFields({ settings, rates, days, lineHint }: Readonly<{ settings: DocSettingsAnswer; rates: Array<{ value: string; label: string }>; days?: ReactNode; lineHint?: string }>) {
  const states = settings.gstStates.map((s) => ({ value: s.code, label: `${s.name} (${s.code})` }));
  return (
    <>
      <FormText name="customer" label="Customer" />
      <FormRows name="items" label="Lines" newRow={newLine} min={1} max={100} addLabel="Add line" reorderable>
        {(nameOf) => (
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: 'repeat(2, minmax(0, 1fr))', sm: '2fr 1fr 1fr 1fr 1fr 1.4fr' }, '& > :first-of-type': { gridColumn: { xs: '1 / -1', sm: 'auto' } } }}>
            <FormText name={nameOf('description')} label="Description" hint={lineHint} />
            <FormNumber name={nameOf('quantity')} label="Quantity" />
            <FormText name={nameOf('unit')} label="Unit" />
            <FormNumber name={nameOf('unitPrice')} label={moneyLabel('Price ({currency})')} />
            <FormNumber name={nameOf('discountPct')} label="Discount (%)" />
            <FormSelect name={nameOf('tax')} label="Tax" options={rates} />
            {states.length > 0 && <FormText name={nameOf('hsn')} label="HSN/SAC" />}
          </Box>
        )}
      </FormRows>
      <FormSwitch name="taxInclusive" label="Prices include tax" />
      <MoreFields title={t('Customer details')}>
        <Stack spacing={2}>
          <Two>
            <FormText name="customerEmail" label="Customer email" type="email" hint="Where the invoice and its reminders go." />
            <FormText name="customerPhone" label="Customer phone" />
            <FormText name="customerTaxId" label={`Customer ${settings.taxLabel}`} />
          </Two>
          <FormText name="billingAddress" label="Billing address" multiline minRows={2} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Dates and payment')}>
        <Stack spacing={2}>
          <Two>
            <FormText name="reference" label="Reference" hint="An order or purchase number." />
            <FormText name="paymentUrl" label="Payment link" hint="A page where the customer pays." />
            {days}
            {states.length > 0 && <FormSelect name="placeOfSupply" label="Place of supply" none="From the customer's GST number, or your own state" hint="In your own state the tax is CGST and SGST, in another one IGST." options={states} />}
          </Two>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Terms and notes')}>
        <Stack spacing={2}>
          <FormText name="terms" label="Terms" hint="Empty: the terms from the invoice settings." multiline minRows={2} />
          <FormText name="notes" label="Notes to the customer" multiline minRows={2} />
        </Stack>
      </MoreFields>
    </>
  );
}

/** What a draft comes to, or that its lines are not written yet. */
export function Comes({ to: draft }: Readonly<{ to: InvoiceDraft }>) {
  const totals = useTotals(draft);
  if (!totals) return <Typography variant="body2" color="text.secondary">Fill in the lines to see the total.</Typography>;
  return (
    <Box aria-label="What it comes to" role="status">
      <KeyValues items={[['Subtotal', formatMoney(totals.subtotal)], ['Discount', formatMoney(totals.discount)], ['Tax', formatMoney(totals.tax)], ['Round-off', formatMoney(totals.roundOff)], ['Total', <b key="total">{formatMoney(totals.total)}</b>]]} />
    </Box>
  );
}

export function InvoiceEditor({ record, settings, onClose, onSaved }: Readonly<{ record: PortalRecord | null; settings: DocSettingsAnswer; onClose: () => void; onSaved: (r: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(invoiceSchema, {
    defaultValues: draftFrom(record, settings.settings.taxInclusive),
    onSubmit: async (values) => {
      const saved = record ? await updateInvoice(org.slug, record.id, record.version, values) : await createInvoice(org.slug, values);
      onSaved(saved.record);
    },
  });
  return (
    <FormDialog
      form={form} title={record ? 'Edit the draft' : 'New invoice'} submitLabel="Save draft" maxWidth="md" onClose={onClose}
      description="It stays a draft without a number until it is issued. An issued invoice is not changed: cancel it and make a copy."
    >
      <InvoiceFields
        settings={settings} rates={rateChoices(settings.rates, record)}
        days={(
          <>
            <FormDate name="issueDate" label="Invoice date" hint="Empty: the day it is issued." />
            <FormDate name="dueDate" label="Due date" hint={`Empty: ${settings.settings.paymentTermsDays} days after the invoice date.`} />
          </>
        )}
      />
      <Comes to={form.watch()} />
    </FormDialog>
  );
}

/** The editor once the rates and terms are loaded. */
export function useDocSettings(): DocSettingsAnswer | null {
  const { org } = usePortal();
  return useApi<DocSettingsAnswer>(docSettingsPath(org.slug)).data;
}
