/**
 * Default deductions: the tax registration (GST, VAT or another) and its rate, and the percentages the business takes by default (its platform
 * fee, commissions from partners, suppliers and products, the channel's cut and what a cancellation keeps). The
 * profit calculator and new payouts start from these. A change of the registration is asked about first: every new
 * invoice carries it.
 */
import { SectionHeader } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import type { Settings } from './api.ts';
import { ReadOnlyNote, useManager } from './common.tsx';
import { deductionsSchema, taxSchema } from './schemas.ts';
import { SettingsForm, type SettingField } from './SettingsForm.tsx';

const KINDS = [
  { value: 'gst-in', label: 'GST, India (GSTIN)' }, { value: 'vat-eu', label: 'VAT, European Union' }, { value: 'vat-gb', label: 'VAT, United Kingdom' }, { value: 'ein-us', label: 'EIN, United States' },
  { value: 'abn-au', label: 'ABN, Australia' }, { value: 'gst-ca', label: 'GST/HST, Canada' }, { value: 'trn-ae', label: 'TRN, United Arab Emirates' }, { value: 'other', label: 'Another country' },
];
const INCLUDES = [
  { value: 'both', label: 'Tax and the platform fee' }, { value: 'tax', label: 'Tax only' }, { value: 'commission', label: 'The platform fee only' }, { value: 'none', label: 'Neither: both go on top' },
];

const TAX: SettingField[] = [
  { key: 'taxKind', label: 'Kind of registration', kind: 'select', options: KINDS, help: 'The number is checked the way its country writes it.' },
  { key: 'taxName', label: 'Tax name', kind: 'text', help: 'GST, VAT, Sales tax: what your invoices call it.' },
  { key: 'gstRegistered', label: 'Registered for this tax', kind: 'bool' },
  { key: 'gstin', label: 'Tax number', kind: 'text', help: 'New invoices carry it. Issued invoices keep the number they were issued with.' },
  { key: 'gstPct', label: 'Tax rate (%)', kind: 'number', help: 'The rate offered on invoices until tax rates are listed in Invoice settings.' },
];

const DEDUCTIONS: SettingField[] = [
  { key: 'priceIncludes', label: 'A price includes', kind: 'select', options: INCLUDES, help: 'What is inside the price a customer sees, and what is added to it.' },
  { key: 'platformFeePct', label: 'Platform fee (%)', kind: 'number', help: 'Up to 30%.' },
  { key: 'partnerCommissionPct', label: 'Partner commission (%)', kind: 'number' },
  { key: 'partnerCommissionDefault', label: 'Use it for partners without a commission of their own', kind: 'bool', help: 'A payment release that says what a partner earned, and not the commission, keeps this share.' },
  { key: 'supplierCommissionPct', label: 'Supplier commission (%)', kind: 'number' },
  { key: 'productCommissionPct', label: 'Product commission (%)', kind: 'number', help: 'Up to 50%.' },
  { key: 'channelCutPct', label: 'Channel cut (%)', kind: 'number', help: 'Up to 10%.' },
  { key: 'cancellationDeductionPct', label: 'Kept on cancellation (%)', kind: 'number' },
];

const REACHING = ['taxKind', 'taxName', 'gstRegistered', 'gstin'];

/** A question before the registration changes; the first one is simply saved. */
export const taxWarning = (was: Settings, next: Settings): string | null => {
  const known = was.gstRegistered === true || Boolean(was.gstin);
  if (!known || REACHING.every((k) => (was[k] ?? null) === (next[k] ?? null))) return null;
  return next.gstRegistered === true
    ? 'New invoices will carry the new registration. Invoices you issued already keep the old one.'
    : 'New invoices will carry no tax and no tax number. Invoices you issued already keep theirs.';
};

export function Deductions({ title }: Readonly<{ title: string }>) {
  const manager = useManager();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Your tax registration and the percentages taken by default." />
      {!manager && <ReadOnlyNote />}
      <SettingsForm title="Tax registration" fields={TAX} schema={taxSchema} warn={taxWarning} />
      <SettingsForm title="Deductions" fields={DEDUCTIONS} schema={deductionsSchema} />
    </Stack>
  );
}
