/** The leave, payroll, org chart and settings rules. */
import { checkForm } from '@dashapp/platform-ui/testing';
import { describe, expect, it } from 'vitest';
import { adjustmentSchema as leaveAdjustment } from './leave/schemas.ts';
import { noteSchema } from './rules.ts';
import { emptyKra, emptyKpi, EMPTY_SEAT, scorecardSchema, seatSchema, structureSchema } from './org/schemas.ts';
import { adjustmentSchema as payAdjustment } from './payroll/schemas.ts';
import { settingsSchema, toLine } from './settings/schemas.ts';

describe('notes', () => {
  it('may stay empty, or say why', () => {
    expect(checkForm(noteSchema(), { note: ' ' })).toEqual({ value: {}, errors: {} });
    for (const note of ['', 'no']) expect(checkForm(noteSchema('Say why'), { note }).errors).toEqual({ note: 'Say why' });
    expect(checkForm(noteSchema('Say why'), { note: ' Busy week ' }).value).toEqual({ note: 'Busy week' });
  });
});

describe('balance adjustments', () => {
  const base = { employeeId: 'e1', leaveType: 'casual', days: '1.5', note: 'Carried over' };

  it('needs the employee, the leave type and a reason', () => {
    expect(checkForm(leaveAdjustment, { ...base, employeeId: '', leaveType: '', note: 'x' }).errors)
      .toEqual({ employeeId: 'Choose the employee', leaveType: 'Choose a leave type', note: 'Say why the balance changes' });
  });

  it('moves the balance by half days, never zero and at most 365', () => {
    const days = (d: string) => checkForm(leaveAdjustment, { ...base, days: d }).errors.days;
    expect(days('')).toBe('Enter a number');
    expect(days('abc')).toBe('Enter a number');
    expect(days('0')).toBe('Adjust by more than zero days');
    expect(days('366')).toBe('Adjust by at most 365 days');
    expect(days('0.25')).toBe('Use steps of half a day');
    expect(days('-2.5')).toBeUndefined();
  });
});

describe('payroll', () => {
  it('checks a one-off adjustment', () => {
    const errors = (over: object) => checkForm(payAdjustment, { label: 'Bonus', kind: 'earning', amount: '1000', note: '', ...over }).errors;
    expect(errors({ label: ' ' })).toEqual({ label: 'Name the adjustment' });
    for (const amount of ['', '0']) expect(errors({ amount })).toEqual({ amount: 'Enter an amount above zero' });
    expect(errors({ amount: '100000001' })).toEqual({ amount: 'That amount is too large' });
    expect(errors({ amount: '10.555' })).toEqual({ amount: 'Use at most 2 decimals' });
    expect(errors({})).toEqual({});
  });
});

describe('org chart', () => {
  it('names a team structure', () => {
    expect(checkForm(structureSchema, { name: ' ', description: '', active: true }).errors).toEqual({ name: 'Give the team a name.' });
    expect(checkForm(structureSchema, { name: 'Sales', description: '', active: true }).value).toEqual({ name: 'Sales', active: true, description: null });
    expect(checkForm(structureSchema, { name: 'Sales', description: ' Field team ', active: false }).value).toEqual({ name: 'Sales', active: false, description: 'Field team' });
  });

  it('titles a seat, keeps its cost at 0 or more and names who fills it', () => {
    expect(checkForm(seatSchema(), EMPTY_SEAT).errors).toEqual({ title: 'Give the seat a title.' });
    expect(checkForm(seatSchema(), { ...EMPTY_SEAT, title: 'Lead', monthlyCost: '-1' }).errors).toEqual({ monthlyCost: 'Enter an amount of 0 or more.' });
    expect(checkForm(seatSchema(), { ...EMPTY_SEAT, title: 'Lead', status: 'filled' }).errors).toEqual({ person: 'Choose who fills this seat' });
    expect(checkForm(seatSchema(), { ...EMPTY_SEAT, title: 'Bot', kind: 'ai-agent', status: 'filled' }).errors).toEqual({});
  });

  it('keeps a scorecard’s empty boxes as null, and allows weights in hundredths', () => {
    const kpi = { ...emptyKpi(), name: 'Deals', weight: '100' };
    const check = (kras: object[]) => checkForm(scorecardSchema, { kras });
    expect(check([{ ...emptyKra(), title: 'Sales', weight: '100', kpis: [kpi] }]).value).toEqual({
      kras: [{ title: 'Sales', description: null, weight: 100, kpis: [{ name: 'Deals', unit: null, target: null, every: 'month', weight: 100 }] }],
    });
    const kra = (weight: string) => ({ ...emptyKra(), title: 'Sales', weight });
    expect(check([]).errors).toEqual({});
    expect(check([kra('33.33'), kra('33.33'), kra('33.34')]).errors).toEqual({});
    expect(check([kra('10'), kra('50')]).errors).toEqual({ kras: 'The weights of the key result areas must add up to 100.' });
    expect(check([{ ...kra('100'), kpis: [{ ...kpi, weight: '101' }] }]).errors).toEqual({ 'kras.0.kpis.0.weight': 'Enter a weight from 0 to 100', 'kras.0.kpis': 'The weights of these KPIs must add up to 100.' });
  });

  it('sends empty fields as null so an edit clears them', () => {
    expect(checkForm(seatSchema(), { ...EMPTY_SEAT, title: 'Lead', monthlyCost: '90000', sortOrder: '2' }).value).toEqual({
      title: 'Lead', kind: 'role', person: null, incomingName: null, department: null, employmentType: null, status: 'vacant',
      monthlyCost: 90000, sortOrder: 2, responsibilities: null, notes: null,
    });
    expect(checkForm(seatSchema(), { ...EMPTY_SEAT, title: 'Lead', status: 'filled', person: 'e1', department: 'Sales', notes: 'Hiring' }).value).toMatchObject({
      person: 'e1', department: 'Sales', status: 'filled', monthlyCost: null, sortOrder: null, notes: 'Hiring',
    });
  });
});

describe('settings', () => {
  const values = {
    codePrefix: 'emp', codeDigits: '4', nextCode: '12', defaultNoticeDays: '30', probationMonths: '6',
    hoursPerDay: '', country: '', runFromDay: '', weeklyOffDays: ['sat', 'sun'], leaveYearStartMonth: '4',
    backdateDays: '30', trackingStartYear: '', payTiming: 'same-month', payDay: '30', draftLeadDays: '5', autoDraft: false, managerDecides: false, emailPayslips: false, payslipAddress: '', payslipContact: '', timeZone: '', staffPolicies: [], targetReminders: true, targetRemindBefore: '3', targetRemindAfter: '0',
    salaryTemplate: [{ label: 'Basic', kind: 'earning', calc: 'fixed', amount: '', targetLinked: false }],
  };

  it('saves numbers, and nothing as null', () => {
    expect(checkForm(settingsSchema, values).value).toEqual({
      codePrefix: 'EMP', codeDigits: 4, nextCode: 12, defaultNoticeDays: 30, probationMonths: 6, hoursPerDay: null, country: '', runFromDay: null,
      weeklyOffDays: ['sat', 'sun'], leaveYearStartMonth: '4', backdateDays: 30, trackingStartYear: null, payTiming: 'same-month', payDay: 30,
      draftLeadDays: 5, autoDraft: false, managerDecides: false, emailPayslips: false, payslipAddress: '', payslipContact: '', timeZone: '', staffPolicies: [], targetReminders: true, targetRemindBefore: 3, targetRemindAfter: 0,
      salaryTemplate: [{ label: 'Basic', kind: 'earning', calc: 'fixed', targetLinked: false }],
    });
    expect(toLine({ label: 'Basic', kind: 'earning', calc: 'fixed', targetLinked: false })).toEqual({ label: 'Basic', kind: 'earning', amount: 0 });
    expect(checkForm(settingsSchema, { ...values, trackingStartYear: '2024', hoursPerDay: '7.5', runFromDay: '20' }).value).toMatchObject({ trackingStartYear: 2024, hoursPerDay: 7.5, runFromDay: 20 });
    expect(checkForm(settingsSchema, { ...values, trackingStartYear: '2200' }).errors).toEqual({ trackingStartYear: 'Between 2000 and 2100' });
  });

  it('checks each rule', () => {
    const errors = checkForm(settingsSchema, {
      ...values, codePrefix: 'EMP1', codeDigits: '9', defaultNoticeDays: '400', probationMonths: '25', backdateDays: '91',
      weeklyOffDays: ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'], trackingStartYear: '1999', payDay: '32', draftLeadDays: '26', targetRemindBefore: '29', targetRemindAfter: '', hoursPerDay: '25', runFromDay: '0',
      salaryTemplate: [{ label: '', kind: 'deduction', calc: 'fixed', amount: '100000001', targetLinked: false }],
    }).errors;
    expect(errors).toEqual({
      codePrefix: 'Capital letters only, at most 6', codeDigits: 'Between 2 and 8', defaultNoticeDays: 'Between 0 and 365', probationMonths: 'Between 0 and 24',
      backdateDays: 'Choose 0 to 90 days', weeklyOffDays: 'Keep at least one working day in the week', trackingStartYear: 'Between 2000 and 2100',
      payDay: 'Choose a day from 1 to 31', draftLeadDays: 'Choose 0 to 25 days', targetRemindBefore: 'Choose 0 to 28 days', targetRemindAfter: 'Choose 0 to 28 days',
      'salaryTemplate.0.label': 'Name this pay line', 'salaryTemplate.0.amount': 'Enter an amount from 0 to 100000000',
      hoursPerDay: 'Use 0.25 to 24 hours', runFromDay: 'Choose a day from 1 to 31',
    });
  });
});
