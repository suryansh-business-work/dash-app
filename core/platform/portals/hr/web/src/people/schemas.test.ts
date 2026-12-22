import { checkForm } from '@dashapp/platform-ui/testing';
import { describe, expect, it } from 'vitest';
import {
  bankChangeSchema, EMPTY_BANK, EMPTY_PERSONAL, emptyPay, exitSchema, hireBody, hireSchema, jobChangeSchema, MSG, paySchema, payTotals, personalBody, personalSchema,
  rehireSchema, yearsBetween, type HireValues, type PayValues,
} from './schemas.ts';

const TODAY = '2026-12-12';
const pay = (lines: PayValues['lines'], extra: Partial<PayValues> = {}): PayValues => ({ ...emptyPay('2026-12-01'), lines, ...extra });
const earning = (amount: string, label = 'Basic', targetLinked = false) => ({ label, kind: 'earning' as const, amount, targetLinked });
const job = { jobTitle: 'Engineer', department: '', location: '', managerId: '', employmentType: 'full-time', probationEndDate: '', noticePeriodDays: '30' };

describe('personal details', () => {
  const check = (over: object) => checkForm(personalSchema(TODAY), { ...EMPTY_PERSONAL, name: 'A', ...over });

  it('needs a name and leaves out what is empty', () => {
    expect(check({ name: ' ' }).errors).toEqual({ name: MSG.required });
    const { value } = check({ name: '  Asha Rao ', personalEmail: ' Asha@Mail.COM ' });
    expect(value).toEqual({ name: 'Asha Rao', personalEmail: 'asha@mail.com' });
    expect(personalBody({ ...value!, contactName: 'Ravi', contactPhone: '98765 43210' })).toEqual({ ...value, emergencyContact: 'Ravi, 98765 43210' });
  });

  it('checks the phone and the personal email', () => {
    expect(check({ phone: '12', personalEmail: 'nope' }).errors).toEqual({ phone: MSG.phoneInvalid, personalEmail: MSG.emailInvalid });
    expect(check({ phone: '+91 98765-43210' }).errors).toEqual({});
    expect(check({ address: 'x'.repeat(501) }).errors).toEqual({ address: 'Must be at most 500 characters' });
  });

  it('needs someone at least 14 years old', () => {
    const at = (dateOfBirth: string) => check({ dateOfBirth }).errors.dateOfBirth;
    expect(at('2012-12-13')).toBe('Must be at least 14 years old.');
    expect(at('2012-12-12')).toBeUndefined();
    expect(at('2027-01-01')).toBe('Must be at least 14 years old.');
    expect(at('2026-02-30')).toBe(MSG.dateInvalid);
  });

  it('counts years like a birthday', () => {
    expect(yearsBetween('2000-06-15', '2026-06-14')).toBe(25);
    expect(yearsBetween('2000-06-15', '2026-06-15')).toBe(26);
  });
});

describe('a job change', () => {
  const check = (over: object) => checkForm(jobChangeSchema('2026-12-01', TODAY), { ...job, reason: 'transfer', effectiveDate: TODAY, note: '', ...over });

  it('ends probation on or after joining and keeps the notice in whole days up to 365', () => {
    expect(check({ probationEndDate: '2026-11-30' }).errors).toEqual({ probationEndDate: MSG.probationBeforeJoining });
    for (const noticePeriodDays of ['366', '1.5', '']) expect(check({ noticePeriodDays }).errors).toEqual({ noticePeriodDays: 'Enter whole days from 0 to 365' });
  });

  it('is dated today or earlier, and sends only what is filled in', () => {
    expect(check({ effectiveDate: '2026-12-13' }).errors).toEqual({ effectiveDate: MSG.futureNotAllowed });
    expect(check({ department: 'Sales' }).value).toEqual({
      jobTitle: 'Engineer', department: 'Sales', employmentType: 'full-time', noticePeriodDays: 30, effectiveDate: TODAY, reason: 'transfer',
    });
  });
});

describe('pay', () => {
  const check = (values: PayValues) => checkForm(paySchema(), values);

  it('needs at least one earning above zero', () => {
    expect(check(pay([earning('0')])).errors).toEqual({ lines: MSG.earningRequired });
    expect(check(pay([{ label: 'PF', kind: 'deduction', amount: '1800', targetLinked: false }])).errors).toEqual({ lines: MSG.earningRequired });
  });

  it('names every line, keeps amounts in range and links only earnings to targets', () => {
    expect(check(pay([earning('50000'), { label: '', kind: 'deduction', amount: '-1', targetLinked: true }])).errors)
      .toEqual({ 'lines.1.label': MSG.payLabelRequired, 'lines.1.amount': MSG.amountInvalid, 'lines.1.targetLinked': MSG.targetOnlyEarning });
  });

  it('allows at most 20 lines and a 3-letter currency', () => {
    expect(check(pay(Array.from({ length: 21 }, () => earning('1')))).errors).toEqual({ lines: MSG.payLinesMax });
    expect(check(pay([earning('1')], { currency: 'RUPEE' })).errors).toEqual({ currency: MSG.currencyInvalid });
  });

  it('sends the lines with numbers and the note only when written', () => {
    expect(check(pay([earning('50000'), earning('5000', 'Incentive', true)], { currency: 'inr', note: '' })).value).toEqual({
      effectiveFrom: '2026-12-01', reason: 'revision', currency: 'INR',
      lines: [{ label: 'Basic', kind: 'earning', amount: 50000 }, { label: 'Incentive', kind: 'earning', amount: 5000, targetLinked: true }],
    });
    expect(check(pay([earning('100')], { note: ' Annual review ' })).value).toMatchObject({ note: 'Annual review' });
  });

  it('adds up fixed, variable, deductions, employer, net and the yearly cost', () => {
    expect(payTotals([
      { kind: 'earning', amount: '50000' }, { kind: 'earning', amount: '5000', targetLinked: true },
      { kind: 'deduction', amount: '1800' }, { kind: 'employer', amount: '1800' }, { kind: 'earning', amount: 'x' },
    ])).toEqual({ fixed: 50000, variable: 5000, deductions: 1800, employer: 1800, gross: 55000, net: 53200, annualCtc: 681600 });
  });
});

describe('bank and IDs', () => {
  const check = (over: object) => checkForm(bankChangeSchema(), { ...EMPTY_BANK, reason: 'New salary account', ...over });
  const account = { accountName: 'Asha Rao', accountNumber: '123456789012', ifsc: 'hdfc0001234' };

  it('needs the account and why it changes', () => {
    expect(check({ reason: 'x' }).errors)
      .toEqual({ accountName: 'Enter the name on the account', accountNumber: MSG.accountNumberInvalid, ifsc: MSG.ifscInvalid, reason: MSG.reasonRequired });
  });

  it('checks the account number and the bank code, tax ID and social security number of any country', () => {
    expect(check({ accountName: 'A', accountNumber: '12345', ifsc: 'bad', pan: '12_3', uan: '123' }).errors)
      .toEqual({ accountNumber: MSG.accountNumberInvalid, ifsc: MSG.ifscInvalid, pan: MSG.panInvalid, uan: MSG.uanInvalid });
  });

  it('takes the IDs of other countries', () => {
    const abroad = { accountName: 'Jo Smith', accountNumber: '12345678', ifsc: '12-34-56', pan: 'qq 12 34 56 c', uan: '123-45-6789' };
    expect(check(abroad).errors).toEqual({});
    expect(check(abroad).value).toMatchObject({ ifsc: '12-34-56', pan: 'QQ 12 34 56 C', uan: '123-45-6789' });
  });

  it('sends the codes in capitals and the rest when given', () => {
    expect(check({ ...account, bankName: ' HDFC Bank ', pan: 'abcde1234f', uan: '123456789012' }).value)
      .toEqual({ ...account, ifsc: 'HDFC0001234', bankName: 'HDFC Bank', pan: 'ABCDE1234F', uan: '123456789012', reason: 'New salary account' });
  });
});

describe('hire', () => {
  const hire = (over: Partial<HireValues> = {}): HireValues => ({
    ...EMPTY_PERSONAL, ...job, candidateId: '', employeeCode: '', name: 'Asha Rao', email: 'Asha@Acme.com', joinDate: '2026-12-01',
    includePay: false, compensation: emptyPay('2026-12-01', 'hire'), bank: EMPTY_BANK, askAccount: false, account: { role: 'member', portals: [] }, ...over,
  });
  const check = (over: Partial<HireValues>) => checkForm(hireSchema(TODAY), hire(over));
  const body = (over: Partial<HireValues>) => JSON.parse(JSON.stringify(hireBody(check(over).value!)));

  it('needs a name, a work email, a title and a joining date', () => {
    expect(check({ name: '', email: '', jobTitle: '', joinDate: '', employmentType: '' }).errors)
      .toEqual({ name: MSG.required, email: MSG.emailInvalid, jobTitle: MSG.required, joinDate: MSG.dateInvalid, employmentType: 'Choose an employment type' });
    expect(check({ employeeCode: 'EMP 01', probationEndDate: '2026-11-30' }).errors).toEqual({ employeeCode: MSG.codeInvalid, probationEndDate: MSG.probationBeforeJoining });
  });

  it('sends the personal details, the job and the code, and no pay or bank unless given', () => {
    expect(body({ employeeCode: 'emp-0007' })).toEqual({
      name: 'Asha Rao', email: 'asha@acme.com', jobTitle: 'Engineer', employmentType: 'full-time', joinDate: '2026-12-01', noticePeriodDays: 30, employeeCode: 'EMP-0007',
    });
  });

  it('takes no half account, but a tax number on its own', () => {
    expect(check({ bank: { ...EMPTY_BANK, ifsc: 'HDFC0001234' } }).errors).toEqual({ 'bank.accountName': MSG.holderRequired, 'bank.accountNumber': MSG.accountNumberInvalid });
    expect(body({ bank: { ...EMPTY_BANK, pan: 'abcde1234f' } }).bank).toEqual({ pan: 'ABCDE1234F' });
  });

  it('sends the pay as a hire and checks it against the joining date', () => {
    const compensation = { ...emptyPay('2026-12-01', 'hire'), lines: [earning('60000')] };
    expect(body({ includePay: true, compensation }).compensation).toEqual({
      effectiveFrom: '2026-12-01', reason: 'hire', currency: 'INR', lines: [{ label: 'Basic', kind: 'earning', amount: 60000 }],
    });
    expect(check({ includePay: true, compensation: { ...compensation, effectiveFrom: '2026-11-01' } }).errors).toEqual({ 'compensation.effectiveFrom': MSG.payBeforeJoining });
  });
});

describe('exit and rehire', () => {
  const exit = (joined: string, reports: boolean, over: object = {}) =>
    checkForm(exitSchema(joined, reports), { exitType: 'resignation', resignationDate: '2026-11-01', exitDate: '2026-12-31', reason: '', eligibleForRehire: true, handOverTo: '', ...over });

  it('keeps the last working day after the resignation and the joining date', () => {
    expect(exit('2026-01-01', false, { exitDate: '2026-10-31' }).errors).toEqual({ exitDate: MSG.lastDayBeforeResignation });
    expect(exit('2026-12-01', false, { resignationDate: '', exitDate: '2026-11-30' }).errors).toEqual({ exitDate: MSG.lastDayBeforeJoining });
    expect(exit('2026-01-01', false).value).toEqual({ exitType: 'resignation', resignationDate: '2026-11-01', exitDate: '2026-12-31', eligibleForRehire: true });
  });

  it('needs someone to take over a manager’s reports', () => {
    expect(exit('2026-01-01', true).errors).toEqual({ handOverTo: MSG.handOverRequired });
    expect(exit('2026-01-01', true, { handOverTo: 'e2' }).value).toMatchObject({ handOverTo: 'e2' });
  });

  it('rehires only after the last working day, with a reason', () => {
    const rehire = (last: string, reason = 'Coming back') => checkForm(rehireSchema(last), { ...job, joinDate: '2026-12-31', reason });
    expect(rehire('2026-12-31').errors).toEqual({ joinDate: MSG.rejoinAfterExit });
    expect(rehire('2026-06-30', 'no').errors).toEqual({ reason: MSG.reasonRequired });
    expect(rehire('').value).toEqual({ joinDate: '2026-12-31', jobTitle: 'Engineer', employmentType: 'full-time', noticePeriodDays: 30, reason: 'Coming back' });
  });
});
