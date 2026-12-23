/** Money that comes in or goes back: the same fields for a token, an installment, rent and a refund. */
import { FormDate, FormMoney, FormSelect, FormText, rules, y } from '@dashapp/platform-ui';
import { Side } from './common.tsx';

export const MODES = ['neft', 'rtgs', 'imps', 'upi', 'cheque', 'dd', 'cash', 'card', 'loan'].map((m) => ({ value: m, label: m.toUpperCase() }));

export const moneySchema = y.object({
  amount: rules.money().typeError('Enter a number').moreThan(0, 'Enter an amount above 0').required('Enter the amount'),
  tds: rules.money().typeError('Enter a number').optional(),
  receivedOn: rules.day().required('Enter the day'),
  mode: y.string().required('Choose how it was paid.'),
  reference: rules.text(100),
  bank: rules.text(100),
  account: y.string().oneOf(['collection', 'escrow']).default('collection'),
  note: rules.text(300),
});

export const today = () => new Date().toISOString().slice(0, 10);
export const moneyDefaults = () => ({ amount: '', tds: '', receivedOn: today(), mode: 'neft', reference: '', bank: '', account: 'collection', note: '' });

/** The fields of `moneySchema`, inside a form. */
export function MoneyFields({ tds = true }: Readonly<{ tds?: boolean }>) {
  return (
    <Side>
      <FormMoney name="amount" label="Amount" required />
      <FormDate name="receivedOn" label="Day" required />
      <FormSelect name="mode" label="How" options={MODES} required />
      <FormText name="reference" label="Cheque number or UTR" />
      <FormText name="bank" label="Bank" />
      <FormSelect name="account" label="Into account" options={[{ value: 'collection', label: 'Collection' }, { value: 'escrow', label: 'RERA escrow' }]} />
      {tds && <FormMoney name="tds" label="TDS deducted" />}
      <FormText name="note" label="Note" />
    </Side>
  );
}
