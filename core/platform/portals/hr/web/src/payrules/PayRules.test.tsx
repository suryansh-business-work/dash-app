import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, HR, member } from '../fixtures.ts';
import { levy, payRules, pension, table } from './fixtures.ts';
import { PayRules } from './PayRules.tsx';
import { choiceSchema, schemeSchema, shareText, tableSchema, taxSchema, trySchema, type Tried } from './rules.ts';

const SLOW = 40_000;
const RULES = `${HR}/pay-rules`;
const open = (tab = '') => renderPage(<PayRules title="Payroll rules" />, { ...admin, path: `/o/acme/pay-rules${tab && `?selectedtab=${tab}`}` });
const dialog = () => within(screen.getByRole('dialog'));
const save = () => userEvent.click(dialog().getByRole('button', { name: 'Save' }));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const choose = async (field: HTMLElement, option: string) => {
  await userEvent.click(field);
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const type = async (field: HTMLElement, value: string) => { await userEvent.clear(field); await userEvent.type(field, value); };

describe('Payroll rules', () => {
  it('adds, changes and removes pay types', async () => {
    const api = mockApi({ [`GET ${RULES}`]: payRules(), [`POST ${RULES}/pay-types`]: {}, [`PUT ${RULES}/pay-types/p4`]: {}, [`DELETE ${RULES}/pay-types/p1`]: { status: 409, body: { error: 'Four pay revisions use it' } } });
    open();
    expect(within(await screen.findByRole('table', { name: 'Pay types' })).getByText('Old stipend')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New pay type' }));
    await save();
    expect(await screen.findByText('Give it a name')).toBeInTheDocument();
    await userEvent.type(dialog().getByRole('textbox', { name: /^Name/ }), 'Night shift');
    await choose(dialog().getByRole('combobox', { name: 'How it is paid' }), 'A rate for each hour');
    await save();
    await closed();
    expect(api.to(`POST ${RULES}/pay-types`)[0]!.body).toEqual({ version: 3, value: { name: 'Night shift', basis: 'hour', active: true } });

    await userEvent.click(await screen.findByRole('button', { name: 'Edit Old stipend' }));
    expect(dialog().getByText('This stays as it is: pay that was set uses it.')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();

    await userEvent.click(screen.getByRole('button', { name: 'Remove Monthly salary' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();
    expect(api.to(`DELETE ${RULES}/pay-types/p1`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Remove Monthly salary' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('Four pay revisions use it', undefined, { timeout: 10_000 })).toBeInTheDocument();
    api.set(`DELETE ${RULES}/pay-types/p1`, {});
    await userEvent.click(screen.getByRole('button', { name: 'Remove Monthly salary' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(api.to(`GET ${RULES}`)).toHaveLength(3));
  }, SLOW);

  it('starts from the usual rules of India', async () => {
    const api = mockApi({ [`GET ${RULES}`]: payRules({ starter: 2026, deductions: [], taxTables: [] }), [`POST ${RULES}/starter`]: { status: 409, body: { error: 'Changed a moment ago' } } });
    open();
    const start = await screen.findByRole('button', { name: 'Start from India’s' });
    await userEvent.click(start);
    expect(dialog().getByText(/the tax year from April 2026/)).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();
    await userEvent.click(start);
    await userEvent.click(dialog().getByRole('button', { name: 'Add them' }));
    expect(await screen.findByText('Changed a moment ago')).toBeInTheDocument();
    api.set(`POST ${RULES}/starter`, {});
    api.set(`GET ${RULES}`, payRules());
    await userEvent.click(start);
    await userEvent.click(dialog().getByRole('button', { name: 'Add them' }));
    expect(await screen.findByText(/^The usual rules are added/)).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Start from India’s' })).not.toBeInTheDocument());
    expect(api.to(`POST ${RULES}/starter`)[1]!.body).toEqual({ version: 3 });
  }, SLOW);

  it('says which attendance marks count as time worked', async () => {
    const api = mockApi({ [`GET ${RULES}`]: payRules(), [`PUT ${RULES}/marks/rule`]: {} });
    open();
    await type(await screen.findByLabelText('Half day counts as'), '2');
    await userEvent.click(screen.getByRole('button', { name: 'Save what counts' }));
    expect(await screen.findByText('Use 0 to 1 of a day')).toBeInTheDocument();
    await type(screen.getByLabelText('Half day counts as'), '0.25');
    await userEvent.click(screen.getByRole('button', { name: 'Save what counts' }));
    await waitFor(() => expect(api.to(`PUT ${RULES}/marks/rule`)).toHaveLength(1));
    expect(api.to(`PUT ${RULES}/marks/rule`)[0]!.body).toEqual({ version: 3, value: [{ mark: 'present', part: 1 }, { mark: 'half-day', part: 0.25 }] });
  }, SLOW);

  it('keeps deductions by percentage and by wage band', async () => {
    const api = mockApi({ [`GET ${RULES}`]: payRules(), [`POST ${RULES}/deductions`]: {}, [`PUT ${RULES}/deductions/d1`]: {}, [`PUT ${RULES}/deductions/d2`]: {} });
    open('deductions');
    const list = within(await screen.findByRole('table', { name: 'Deductions' }));
    expect(list.getByText('Employee 5%, employer 8%')).toBeInTheDocument();
    expect(list.getByText('2 bands')).toBeInTheDocument();
    expect(list.getByText(/^Canada · Full-time · wages to .*50,000/)).toBeInTheDocument();
    expect(list.getByText('from 2026-01 until 2026-12')).toBeInTheDocument();
    expect(list.getByText('Basic, HRA')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Edit Pension' }));
    await save();
    await closed();
    const { id: _id, ...kept } = pension;
    expect(api.to(`PUT ${RULES}/deductions/d1`)[0]!.body).toEqual({ version: 3, value: kept });

    await userEvent.click(await screen.findByRole('button', { name: 'Edit City levy' }));
    expect(dialog().getByText('Band 2')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Add band' }));
    await save();
    expect(await screen.findByText('Only the last step can be without an end')).toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await closed();

    await userEvent.click(screen.getByRole('button', { name: 'New deduction' }));
    await userEvent.type(dialog().getByRole('textbox', { name: /^Name/ }), 'Canteen');
    await save();
    expect(await screen.findByText('Give the employee or the employer a share')).toBeInTheDocument();
    await choose(dialog().getByRole('combobox', { name: 'Worked out as' }), 'An amount a month');
    await userEvent.type(dialog().getByRole('textbox', { name: 'Employee pays' }), '250.5');
    await save();
    await closed();
    expect(api.to(`POST ${RULES}/deductions`)[0]!.body).toMatchObject({ value: { name: 'Canteen', how: 'amount', employee: 250.5, employer: 0, ceiling: null, limit: null, bands: [], from: '' } });
  }, SLOW);

  it('sets how income tax is withheld and copies a table into the next year', async () => {
    const api = mockApi({ [`GET ${RULES}`]: payRules(), [`PUT ${RULES}/tax/rule`]: {}, [`POST ${RULES}/tax-tables`]: {}, [`PUT ${RULES}/tax-tables/t1`]: {} });
    open('tax');
    await screen.findByRole('table', { name: 'Tax tables' });
    expect(screen.getByRole('combobox', { name: 'Table for everyone' })).toHaveTextContent('Standard');
    await choose(screen.getByRole('combobox', { name: 'How it is withheld' }), 'One percentage for everyone');
    await type(screen.getByLabelText('Percent of the taxable pay'), '12.5');
    await userEvent.click(screen.getByRole('button', { name: 'Save income tax' }));
    await waitFor(() => expect(api.to(`PUT ${RULES}/tax/rule`)).toHaveLength(1));
    expect(api.to(`PUT ${RULES}/tax/rule`)[0]!.body).toEqual({ version: 3, value: { mode: 'flat', label: 'Income tax', percent: 12.5, regime: 'Standard', startMonth: 4, rounding: 'whole' } });

    await userEvent.click(await screen.findByRole('button', { name: 'Copy Standard 2026' }));
    expect(dialog().getByLabelText(/The tax year starts in/)).toHaveValue(2027);
    await userEvent.click(dialog().getByRole('button', { name: 'Add slab' }));
    await userEvent.type(dialog().getAllByLabelText('Income up to')[1]!, '600000');
    await userEvent.type(dialog().getAllByLabelText('Tax (%)')[2]!, '30');
    await save();
    await closed();
    expect(api.to(`POST ${RULES}/tax-tables`)[0]!.body).toMatchObject({ value: { name: 'Standard', year: 2027, slabs: [{ upTo: 300000, percent: 0 }, { upTo: 600000, percent: 20 }, { upTo: null, percent: 30 }] } });

    await userEvent.click(await screen.findByRole('button', { name: 'Edit Standard 2026' }));
    await save();
    await closed();
    expect(api.to(`PUT ${RULES}/tax-tables/t1`)).toHaveLength(1);
    await userEvent.click(await screen.findByRole('button', { name: 'New tax table' }));
    expect(dialog().getByLabelText(/The tax year starts in/)).toHaveValue(2026);
  }, SLOW);

  it('works out a made-up salary without saving it', async () => {
    const out: Tried = {
      deductions: [{ name: 'Pension', employee: 750, employer: 1200, note: '5% of 15,000' }, { name: 'Levy', employee: 0, employer: 90, note: '' }], gross: 60000, taxable: 59250, tax: 5000, taxLabel: 'Income tax',
      taxNote: 'Standard', noTable: false, taxYear: 2026, yearIncome: 711000, yearTax: 60000, net: 54250, employer: 1290,
    };
    const api = mockApi({ [`GET ${RULES}`]: payRules({ taxTables: [], log: [] }), [`POST ${RULES}/try`]: out });
    open('try');
    await userEvent.click(await screen.findByRole('button', { name: 'Work it out' }));
    expect(await screen.findByText('Enter an amount above zero')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: /^Gross pay a month/ }), '60000');
    await userEvent.click(screen.getByRole('button', { name: 'Work it out' }));
    const result = within(await screen.findByRole('status'));
    expect(result.getByText(/54,250/)).toBeInTheDocument();
    expect(result.getByText(/7,11,000|711,000/)).toBeInTheDocument();
    expect(api.to(`POST ${RULES}/try`)[0]!.body).toEqual({ month: '2026-12', gross: 60000, basic: null, country: '', employmentType: '', regime: '', taxExempt: false });
    api.set(`POST ${RULES}/try`, { ...out, noTable: true, yearIncome: null, yearTax: null });
    await userEvent.click(screen.getByRole('button', { name: 'Work it out' }));
    expect(await screen.findByText(/There is no tax table for the tax year from 2026/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Changes' }));
    expect(await screen.findByText('Nobody changed the rules yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Income tax' }));
    expect(await screen.findByText('Add a tax table first.')).toBeInTheDocument();
  }, SLOW);

  it('lists the changes, and is only for HR', async () => {
    mockApi({ [`GET ${RULES}`]: payRules() });
    const { unmount } = open('log');
    expect(await screen.findByText('Pension changed')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Try it' }));
    await userEvent.click(await screen.findByRole('combobox', { name: 'Tax table' }));
    expect(await screen.findByRole('option', { name: 'Standard' })).toBeInTheDocument();
    unmount();
    renderPage(<PayRules title="Payroll rules" />, member);
    expect(screen.getByText(/Only HR managers/)).toBeInTheDocument();
  });
});

describe('the checks of payroll rules', () => {
  const scheme = (over: object) => checkForm(schemeSchema, { ...pension, ...over }).errors;
  it('checks a deduction', () => {
    expect(scheme({})).toEqual({});
    expect(scheme({ employee: '101' })).toEqual({ employee: 'Use 0 to 100 percent' });
    expect(scheme({ how: 'amount', employee: '101' })).toEqual({});
    expect(scheme({ base: 'lines' })).toEqual({ lines: 'Name at least one earning' });
    expect(scheme({ from: '2026-13' })).toEqual({ from: 'Use a YYYY-MM month', until: 'The last month is before the first' });
    expect(scheme({ how: 'bands' })).toEqual({ bands: 'Add at least one band' });
    expect(scheme({ how: 'bands', bands: [{ upTo: '500' }, { upTo: '500' }] })).toEqual({ 'bands.1.upTo': 'Each step must end higher than the one before' });
  });

  it('checks tax, tables, the try and the choice of a person', () => {
    const tax = (over: object) => checkForm(taxSchema, { mode: 'flat', label: 'Tax', percent: '', regime: '', startMonth: '1', rounding: 'cent', ...over }).errors;
    expect(tax({})).toEqual({ percent: 'Use more than 0 percent' });
    expect(tax({ mode: 'slabs' })).toEqual({ regime: 'Choose a tax table' });
    expect(tax({ mode: 'none' })).toEqual({});
    expect(checkForm(tableSchema, { ...table, slabs: [{ upTo: '100', percent: '1' }] }).errors).toEqual({ 'slabs.0.upTo': 'Leave the last slab without an end' });
    expect(checkForm(trySchema, { month: '2026-01', gross: '10', basic: '11', taxExempt: false }).errors).toEqual({ basic: 'The basic is a part of the gross pay' });
    expect(checkForm(choiceSchema, { taxExempt: false, taxPercent: '101', regime: '', skip: [], note: '' }).errors).toEqual({ taxPercent: 'Use 0 to 100 percent' });
  });

  it('says a share in a few words', () => {
    const money = (n: number) => `$${n}`;
    expect(shareText({ ...pension, how: 'amount', employer: 0 }, money)).toBe('Employee $5');
    expect(shareText({ ...levy, bands: levy.bands.slice(1) }, money)).toBe('1 band');
  });
});
