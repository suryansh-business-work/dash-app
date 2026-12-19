import { dates } from '@dashapp/platform-ui';
import { checkForm } from '@dashapp/platform-ui/testing';
import { describe, expect, it } from 'vitest';
import { askSchema, settlePaymentSchema, figureSchema, invoiceSchema, profitSchema, rentalCloseSchema, startupSettingsSchema, taxSchema, ledgerSchema, optionSchema, payrollReleaseSchema, releaseSchema, toOptionKey, transferSchema, withdrawalSchema } from './schemas.ts';

const check = (schema: Parameters<typeof checkForm>[0], values: unknown) => {
  const { value, errors } = checkForm(schema, values);
  return { ok: !Object.keys(errors).length, value: value as Record<string, unknown>, errors };
};
type Values = Record<string, unknown>;
const withdrawal = ({ requested, verified, ...v }: Values) => check(withdrawalSchema(requested as number, verified as boolean), v);
const release = ({ requested, collected, ...v }: Values) => check(releaseSchema(requested as number, collected as number | null), v);
const ledger = ({ refunded, ...v }: Values) => check(ledgerSchema(refunded as number), v);

const transfer = {
  recipient: 'Ravi', recipientEmail: '', accountId: '', method: 'upi' as const, accountHolder: '', accountNumber: '', accountNumberConfirm: '', ifsc: '',
  upiId: 'ravi@okbank', acknowledgeCustom: true, amount: '100', category: 'reimbursement', reason: 'Cab fare', notes: '', supportingReference: '', supportingUrl: '',
};

describe('schemas', () => {
  it('makes option keys the way the server stores them', () => {
    expect(toOptionKey(' Food & Beverage ')).toBe('FOOD_BEVERAGE');
    expect(toOptionKey('bank transfer')).toBe('BANK_TRANSFER');
    expect(check(optionSchema, { key: '--', label: 'x', sortOrder: '1' }).errors.key).toBe('Use letters or digits.');
  });

  it('checks withdrawal decisions as the server does', () => {
    const base = { decision: 'approve' as const, approvedAmount: '', reason: '', acknowledgeUnverifiedAccount: false, requested: 100, verified: true };
    expect(withdrawal(base).ok).toBe(true);
    expect(withdrawal({ ...base, verified: false }).errors.acknowledgeUnverifiedAccount).toBeDefined();
    expect(withdrawal({ ...base, decision: 'partial', approvedAmount: '10.123', reason: 'Half' }).errors.approvedAmount).toBe('Use at most 2 decimals');
    expect(withdrawal({ ...base, decision: 'reject', reason: 'no' }).errors.reason).toBe('Say why: the payee reads this.');
  });

  it('checks release reviews', () => {
    const base = { status: 'approved' as const, approvalType: 'full' as const, approvedAmount: '', approvalReason: '', fundingNote: '', requested: 5000, collected: 5000 };
    expect(release(base).ok).toBe(true);
    expect(release({ ...base, collected: 4000 }).errors.fundingNote).toBeDefined();
    expect(release({ ...base, approvalType: 'partial', approvedAmount: '6000', approvalReason: 'x' }).errors.approvedAmount).toBe('Cannot exceed the requested amount.');
  });

  it('checks a UPI transfer and a link', () => {
    expect(check(transferSchema, transfer).ok).toBe(true);
    expect(check(transferSchema, { ...transfer, upiId: '' }).errors.upiId).toBeDefined();
    expect(check(transferSchema, { ...transfer, supportingUrl: 'ftp://x' }).errors.supportingUrl).toBe('Enter a full link starting with https://');
    expect(check(transferSchema, { ...transfer, category: 'gift' }).errors.category).toBe('Choose a category.');
  });

  it('keeps the pay date within 60 days', () => {
    const today = '2026-12-12';
    expect(check(payrollReleaseSchema(today), { payOn: dates.addDays(today, 60), note: '' }).ok).toBe(true);
    expect(check(payrollReleaseSchema(today), { payOn: '2026-12-11', note: '' }).errors.payOn).toBe('The pay date cannot be in the past.');
  });

  it('checks the partial amount of a withdrawal', () => {
    const base = { decision: 'partial' as const, approvedAmount: '50', reason: 'Half of it', acknowledgeUnverifiedAccount: false, requested: 100, verified: true };
    expect(withdrawal(base).ok).toBe(true);
    expect(withdrawal({ ...base, approvedAmount: ' ' }).errors.approvedAmount).toBe('Enter the amount to approve (at least 1).');
    expect(withdrawal({ ...base, approvedAmount: 'abc' }).errors.approvedAmount).toBe('Enter the amount to approve (at least 1).');
    expect(withdrawal({ ...base, approvedAmount: '0.5' }).errors.approvedAmount).toBe('Enter the amount to approve (at least 1).');
    expect(withdrawal({ ...base, approvedAmount: '100' }).errors.approvedAmount).toBe('A partial approval is less than what was asked for.');
    expect(withdrawal({ ...base, approvedAmount: '10.25' }).ok).toBe(true);
  });

  it('checks a partial release amount and a rejection', () => {
    const base = { status: 'approved' as const, approvalType: 'partial' as const, approvedAmount: '', approvalReason: 'Part', fundingNote: '', requested: 5000, collected: null };
    expect(release(base).errors.approvedAmount).toBe('Approved amount is required.');
    expect(release({ ...base, approvedAmount: 'x' }).errors.approvedAmount).toBe('Approved amount is required.');
    expect(release({ ...base, approvedAmount: '-1' }).errors.approvedAmount).toBe('Approved amount is required.');
    expect(release({ ...base, approvedAmount: '2000' }).ok).toBe(true);
    expect(release({ ...base, status: 'rejected', approvalReason: '' }).errors.approvalReason).toBe('A reason is required.');
  });

  it('checks a bank transfer to a typed account', () => {
    const bank = { ...transfer, method: 'neft' as const, upiId: '', accountHolder: 'Ravi Kumar', accountNumber: '123456789', accountNumberConfirm: '123456789', ifsc: 'hdfc0001234' };
    expect(check(transferSchema, bank).ok).toBe(true);
    const missing = check(transferSchema, { ...bank, accountHolder: '', accountNumber: '', ifsc: '' }).errors;
    expect(missing).toMatchObject({ accountHolder: 'Enter the name on the account.', accountNumber: 'Enter the number.', ifsc: "Enter the bank's code." });
    const iban = { ...bank, method: 'iban', accountNumber: 'DE89 3704 0044 0532 0130 00', accountNumberConfirm: 'de89370400440532013000', ifsc: '' };
    expect(check(transferSchema, iban).ok).toBe(true);
    expect(check(transferSchema, { ...iban, accountNumberConfirm: 'DE88' }).errors.accountNumberConfirm).toBe('The two numbers do not match.');
    expect(check(transferSchema, { ...bank, accountHolder: 'x'.repeat(121) }).errors.accountHolder).toBe('Use at most 120 characters');
    expect(check(transferSchema, { ...bank, acknowledgeCustom: false }).errors.acknowledgeCustom).toBe('Confirm you checked this account with the recipient.');
    expect(check(transferSchema, { ...bank, accountId: 'w1', accountHolder: '', ifsc: '' }).ok).toBe(true);
  });

  it('checks a ledger entry', () => {
    const entry = {
      description: 'Laptop', date: '2026-12-01', category: 'EQUIPMENT', amount: '1000', vendor: '', paymentMethod: 'CARD', reference: '', relatedType: '', relatedTo: '',
      paidBy: '', compensationMethod: '', compensatedAmount: '', compensationDate: '', compensationReference: '', compensationRejected: false, refunded: 0,
    };
    expect(ledger(entry).ok).toBe(true);
    expect(ledger({ ...entry, relatedType: 'project' }).errors.relatedTo).toBe('Say which one it was spent on.');
    expect(ledger({ ...entry, relatedType: 'project', relatedTo: 'Website' }).ok).toBe(true);
    expect(ledger({ ...entry, compensatedAmount: '-5' }).errors.compensatedAmount).toBe('Amounts cannot be negative');
    expect(ledger({ ...entry, compensatedAmount: 'abc' }).errors.compensatedAmount).toBe('Enter an amount of 0 or more.');
    expect(ledger({ ...entry, compensatedAmount: '2000' }).errors.compensatedAmount).toBe('Cannot be more than the expense.');
    expect(ledger({ ...entry, refunded: 2000 }).errors.amount).toBe('Cannot be less than the refunds already recorded.');
    expect(ledger({ ...entry, compensationDate: '2026-13-45' }).errors.compensationDate).toBe('Enter a date');
    expect(ledger({ ...entry, compensationDate: '2026-12-02' }).ok).toBe(true);
  });

  it('needs a number to turn a tax on, and leaves its format to the server', () => {
    const tax = (taxName: string, gstRegistered: boolean, gstin: string) => check(taxSchema, { taxKind: 'vat-eu', taxName, gstRegistered, gstin, gstPct: 18 });
    expect(tax('VAT', true, '').errors.gstin).toBe('Enter the VAT number to turn VAT on.');
    expect(tax('VAT', true, 'de136695976')).toMatchObject({ ok: true, value: { gstin: 'DE136695976' } });
    expect(tax('VAT', false, '').ok).toBe(true);
    expect(tax('', false, '').errors.taxName).toBe('Name the tax, like GST or VAT.');
  });

  it('keeps the old value of a hidden field out, and every amount to two decimals', () => {
    const closed = { outcome: 'returned', damageClaim: 'abc', notes: '' };
    expect(check(rentalCloseSchema, closed)).toMatchObject({ ok: true, value: { outcome: 'returned' } });
    expect(check(rentalCloseSchema, { ...closed, outcome: 'damaged' }).errors.damageClaim).toBe('Enter what the damage costs.');
    expect(check(startupSettingsSchema, { cashInBank: '', fixedExpensesMonthly: '10.5', adSpend: '0' }).value).toEqual({ cashInBank: 0, fixedExpensesMonthly: 10.5, adSpend: 0 });
  });

  it('checks an invoice line by line, and its days', () => {
    const line = { description: 'Design', unit: '', quantity: '1.5', unitPrice: '100', discountPct: '0', tax: '' };
    const invoice = {
      customer: 'Kiran', customerEmail: '', customerPhone: '', customerTaxId: '', billingAddress: '', reference: '', paymentUrl: '', issueDate: '', dueDate: '2026-12-01', items: [line], taxInclusive: false, terms: '', notes: '',
    };
    expect(check(invoiceSchema, invoice).ok).toBe(true);
    const wrong = check(invoiceSchema, { ...invoice, customer: ' ', issueDate: '2026-12-02', items: [{ ...line, description: '', quantity: '1.2345', unitPrice: '', discountPct: '101' }] }).errors;
    expect(wrong).toMatchObject({
      customer: 'Say who the invoice is for.', dueDate: 'The due day is before the invoice.', 'items.0.description': 'Say what this line is for.', 'items.0.quantity': 'Enter a quantity above 0, with up to 3 decimals.',
      'items.0.unitPrice': 'Enter a price of 0 or more.', 'items.0.discountPct': 'Enter a percentage from 0 to 100.',
    });
    expect(check(invoiceSchema, { ...invoice, issueDate: '2026-12-02', dueDate: '' }).ok).toBe(true);
  });

  it('checks a request for several payees: an amount of their own, or parts', () => {
    const row = { payee: 'Asha', payeeEmail: '', kind: 'partner', description: '', collected: '', amount: '', breakdown: [] as unknown[] };
    const ask = { title: 'December', terms: '', periodStart: '', periodEnd: '', rows: [row] };
    expect(check(askSchema, ask).errors['rows.0.amount']).toBe('Enter an amount greater than 0.');
    expect(check(askSchema, { ...ask, rows: [{ ...row, breakdown: [{ label: 'Clay', amount: '-100' }] }] }).ok).toBe(true);
    const split = (more: object) => check(askSchema, { ...ask, rows: [{ ...row, amount: '85', ...more }] }).errors['rows.0.gross'];
    expect(split({ gross: '100', commission: '10', tax: '5' })).toBeUndefined();
    expect(split({ gross: '100', commission: '10' })).toBe('This, less commission and tax, is not the amount.');
    expect(split({ tax: '5' })).toBe('Enter what was earned before commission and tax.');
    expect(split({ gross: '90', amount: '', breakdown: [{ label: 'Work', amount: '80' }, { label: 'Travel', amount: '10' }] })).toBeUndefined();
    expect(split({ gross: '90', amount: '' })).toBeUndefined();
    expect(check(askSchema, { ...ask, periodStart: '2026-12-02', periodEnd: '2026-12-01' }).errors.periodEnd).toBe('The end is before the start.');
    expect(check(askSchema, { ...ask, periodStart: '2026-12-02', rows: [{ ...row, amount: '5' }] }).ok).toBe(true);
  });

  it('needs the bank reference only for money that came', () => {
    const found = { outcome: 'failed', reference: '', note: 'Not at the bank' };
    expect(check(settlePaymentSchema, found).ok).toBe(true);
    expect(check(settlePaymentSchema, { ...found, outcome: 'received' }).errors).toEqual({ reference: 'Enter the bank reference.' });
  });

  it('checks a figure of your own, and an offering', () => {
    expect(check(figureSchema, { label: 'NPS', unit: 'number', group: '', meaning: '', formula: '', month: 'soon', value: '' }).errors).toEqual({ month: 'Pick a month.' });
    const entry = { label: 'A', unitPrice: '10', priceIncludes: 'both', units: '1.5', freeUnits: '0', batches: '1', taxPct: '', platformFeePct: '0', channelCutPct: '0', supplierAmount: '0', supplierCommissionPct: '0', partnerCommissionPct: '0', expenses: [] };
    expect(check(profitSchema, { name: '', entries: [entry] }).errors).toMatchObject({ 'entries.0.units': expect.stringMatching(/^Enter a whole number/) });
  });
});
