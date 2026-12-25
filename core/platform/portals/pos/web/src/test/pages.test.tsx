import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { vi } from 'vitest';
import { Sales, refundSchema, voidSchema } from '../Sales.tsx';
import { answerSchema } from '../RefundRequests.tsx';
import { Settings, settingsSchema } from '../Settings.tsx';
import { checksSchema, closeSchema, Shifts } from '../Shifts.tsx';
import { personSchema, pinSchema, Staff } from '../Staff.tsx';
import { API, catalog, click, dialog, here, list, M, open, pick, press, record, rules, sale, shift, type } from './fixtures.tsx';

const bill = (id: string, values: Record<string, unknown> = {}) => record(id, { number: `BILL-${id}`, soldAt: '2026-12-22T10:00:00Z', customerName: 'Ida', paymentType: 'cash', total: 460, status: 'completed', ...values });
const sales = { [`GET ${M}/sales`]: list(bill('sa1'), bill('sa2', { status: 'voided', paymentType: 'split' })), [`GET ${API}/catalog`]: catalog() };
const A = `${API}/sales/sa1`;

describe('what the pages check', () => {
  it('want a reason, an amount that is left and a manager', () => {
    const empty = { reason: '', note: '', amount: '', method: '', staff: '', pin: '' };
    expect(checkForm(voidSchema, empty).errors).toEqual({ reason: 'Choose why.', staff: 'Choose the manager.', pin: 'Enter the PIN.' });
    const give = { ...empty, what: 'amount', later: false, line0: '0' };
    const back = refundSchema([{ ...sale().detail.lines[0]!, returned: 1 }], 100);
    expect(checkForm(back, give).errors).toMatchObject({ amount: 'Enter the amount', method: 'Choose how it goes back.', pin: 'Enter the PIN.' });
    expect(checkForm(back, { ...give, amount: '101' }).errors).toMatchObject({ amount: 'This is more than is left to give back.' });
    const later = { ...give, what: 'items', method: 'cash', reason: 'other', later: true };
    expect(checkForm(back, later).errors).toEqual({ line0: 'Choose what goes back.' });
    expect(checkForm(back, { ...later, line0: '2' }).errors).toMatchObject({ line0: 'At most 1' });
    expect(checkForm(back, { ...later, line0: '1' }).errors).toEqual({});
    expect(checkForm(answerSchema, { note: '', staff: '', pin: '' }).errors).toEqual({ staff: 'Choose the manager.', pin: 'Enter the PIN.' });
    expect(checkForm(closeSchema, { closingCash: '' }).errors).toEqual({ closingCash: 'Count the cash in the drawer.' });
    expect(checkForm(pinSchema, { pin: 'abc' }).errors).toEqual({ pin: 'A PIN is 4 to 8 digits.' });
    expect(checkForm(pinSchema, { pin: '' }).errors).toEqual({ pin: 'Enter a PIN.' });
    expect(checkForm(personSchema, { name: '', email: 'x', role: '' }).errors).toEqual({ name: 'Enter the name.', email: 'Use an email address.', role: 'Choose a role.' });
    const base = { shopName: 'Cafe', address: '', phone: '', taxNumber: '', defaultTax: '', discountLimit: '10', requireShift: true, receiptFooter: '', orderLink: '',
      tableService: true, qrOrdering: false, payOnline: false, tellGuests: false, utcOffset: '', cashFloat: '0', printer: '', counterQr: false, paper: '80', autoReceipt: false };
    expect(checkForm(settingsSchema, { ...base, utcOffset: '5:30', cashFloat: '-1' }).errors).toEqual({ utcOffset: 'Use an offset like +05:30 or -04:00.', cashFloat: 'Use 0 or more' });
    expect(checkForm(settingsSchema, { ...base, utcOffset: '-04:00' }).errors).toEqual({});
    expect(checkForm(settingsSchema, { ...base, shopName: '', discountLimit: '120', orderLink: 'ftp://x' }).errors).toEqual({
      shopName: 'Write the name that goes on the bill.', discountLimit: 'Use 0 to 100', orderLink: 'Use an address that starts with https://',
    });
    expect(checkForm(settingsSchema, { ...base, orderLink: 'https://cafe.example/order' }).errors).toEqual({});
  });
});

describe('bills', () => {
  it('are listed and opened', async () => {
    open(Sales, 'sales', { ...sales, [`GET ${A}`]: sale() });
    fireEvent.click(await screen.findByText('BILL-sa1'));
    expect(here()).toBe('/sales/sa1');
    expect(await screen.findByText('Corner Cafe')).toBeInTheDocument();
    await press('Back');
    expect(here()).toBe('/sales');
  });

  it('are voided with a reason and a manager', async () => {
    const { api } = open(Sales, 'sales/sa1', { ...sales, [`GET ${A}`]: sale({ approvedBy: 'Mina' }), [`POST ${A}/void`]: sale({ status: 'voided' }) });
    await press('Void');
    await pick(/^Why/, 'Wrong bill');
    await pick(/^Approved by/, 'Mina');
    type(/^Manager's PIN/, '2468');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Void' }));
    await waitFor(() => expect(api.to(`POST ${A}/void`)).toHaveLength(1));
    expect(api.to(`POST ${A}/void`)[0]!.body).toMatchObject({ reason: 'wrong-bill', approval: { staff: 'st2', pin: '2468' } });
    expect(screen.getByText('Approved by Mina')).toBeInTheDocument();
  });

  it('are given back in part, and a bill that is given back in part cannot be voided', async () => {
    const { api } = open(Sales, 'sales/sa1', { ...sales, [`GET ${A}`]: sale({ status: 'partly-refunded', refunded: 100 }), [`POST ${A}/refund`]: sale() });
    expect(await screen.findByRole('button', { name: 'Void' })).toBeDisabled();
    expect(screen.getByText(/^Given back/)).toBeInTheDocument();
    click('Refund');
    await pick(/^What goes back/, 'An amount');
    await pick(/^Why/, 'Defective');
    type(/^Amount/, '50');
    await pick(/^Approved by/, 'Mina');
    type(/^Manager's PIN/, '2468');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Give back' }));
    await waitFor(() => expect(api.to(`POST ${A}/refund`)).toHaveLength(1));
    expect(api.to(`POST ${A}/refund`)[0]!.body).toMatchObject({ amount: 50, method: 'cash', reason: 'defective' });
  });

  it('give chosen items back to the online payment, or ask a manager to answer later', async () => {
    const online = sale({ refunding: 20 }, { onlineLeft: 440 });
    const { api } = open(Sales, 'sales/sa1', { ...sales, [`GET ${A}`]: online, [`POST ${A}/refund`]: online, [`POST ${A}/refund/ask`]: {} });
    expect(await screen.findByText(/^On its way back/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Bill PDF' })).toHaveAttribute('href', `${A}/bill.pdf`);
    click('Refund');
    type(/^Tea \(of 2\)/, '1');
    await pick(/^Why/, 'Defective');
    await pick(/^Approved by/, 'Mina');
    type(/^Manager's PIN/, '2468');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Give back' }));
    await waitFor(() => expect(api.to(`POST ${A}/refund`)).toHaveLength(1));
    expect(api.to(`POST ${A}/refund`)[0]!.body).toEqual({ items: [{ line: 0, qty: 1 }], method: 'original', reason: 'defective', note: '', approval: { staff: 'st2', pin: '2468' } });
    await press('Refund');
    type(/^Tea \(of 2\)/, '2');
    await pick(/^Why/, 'Other');
    fireEvent.click((await dialog()).getByRole('switch', { name: /^Ask a manager/ }));
    fireEvent.click((await dialog()).getByRole('button', { name: 'Ask a manager' }));
    await waitFor(() => expect(api.to(`POST ${A}/refund/ask`)).toHaveLength(1));
    expect(api.to(`POST ${A}/refund/ask`)[0]!.body).toEqual({ items: [{ line: 0, qty: 2 }], method: 'original', reason: 'other', note: '' });
  });

  it('that stand no more show no buttons, and notes of an offline sale', async () => {
    open(Sales, 'sales/sa1', { ...sales, [`GET ${A}`]: sale({ status: 'voided' }, { detail: { ...sale().detail, warnings: ['Tea now costs more.'] }, rules: undefined }) });
    expect(await screen.findByText('Tea now costs more.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Refund' })).toBeNull();
  });
});

describe('shifts', () => {
  it('close with the cash counted and say how the drawer stands', async () => {
    const closed = (variance: number) => shift({ status: 'closed', variance });
    const { api } = open(Shifts, 'shifts', {
      [`GET ${M}/shifts`]: list(record('sh1', { title: 'Till 1', status: 'open', openingCash: 100 }), record('sh2', { title: 'Till 2', status: 'closed', openingCash: 0, closingCash: 50, variance: -5 })),
      [`GET ${API}/shifts/sh1`]: shift(), [`POST ${API}/shifts/sh1/close`]: closed(-5),
    });
    await screen.findByLabelText(/^Cash counted/);
    type(/^Cash counted/, '95');
    click('Close the shift');
    expect(await screen.findByText(/short by/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/shifts/sh1/close`)[0]!.body).toEqual({ closingCash: 95, note: '' });
    api.set(`POST ${API}/shifts/sh1/close`, closed(0));
    click('Close the shift');
    expect(await screen.findByText('Closed. The drawer is right.')).toBeInTheDocument();
    api.set(`POST ${API}/shifts/sh1/close`, closed(7));
    click('Close the shift');
    expect(await screen.findByText(/is over by/)).toBeInTheDocument();
  });

  it('are checked before one opens', async () => {
    expect(checkForm(checksSchema, { register: '', cash: '' }).errors).toEqual({ register: 'Choose the register.', cash: 'Count the cash in the drawer.' });
    const checks = [{ id: 'device', label: 'A paired device', ok: true, problem: '' }, { id: 'cash', label: 'Cash in the drawer', ok: false, problem: 'It should hold 100.' }];
    const { api } = open(Shifts, 'shifts', {
      [`GET ${M}/shifts`]: list(), [`GET ${M}/registers`]: list(record('r1', { name: 'Till 1' })), [`GET ${API}/shifts/checks`]: { checks, summary: '1 of 5 not OK: Cash in the drawer' },
    });
    await pick(/^Register/, 'Till 1');
    type(/^Cash in the drawer/, '80');
    click('Run the checks');
    expect(await screen.findByText('1 of 5 not OK: Cash in the drawer')).toBeInTheDocument();
    expect(screen.getByText('It should hold 100.')).toBeInTheDocument();
    expect(screen.getByText('Not OK')).toBeInTheDocument();
    const q = api.to(`GET ${API}/shifts/checks`)[0]!.query;
    expect([q.get('register'), q.get('cash')]).toEqual(['r1', '80']);
  });

  it('say so when none was opened', async () => {
    open(Shifts, 'shifts', { [`GET ${M}/shifts`]: list() });
    expect(await screen.findByText('No shift has been opened yet.')).toBeInTheDocument();
  });
});

describe('staff', () => {
  it('get a PIN from an owner or admin', async () => {
    const { api } = open(Staff, 'staff', { [`POST ${API}/staff/st1/pin`]: {} });
    click((await screen.findAllByRole('button', { name: 'Change PIN' }))[0]!.textContent!);
    type(/^New PIN/, '1357');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Set the PIN' }));
    await waitFor(() => expect(api.to(`POST ${API}/staff/st1/pin`)).toHaveLength(1));
    expect(api.to(`POST ${API}/staff/st1/pin`)[0]!.body).toEqual({ pin: '1357' });
    expect(screen.getByText(/no longer working/)).toBeInTheDocument();
  });

  it('are added by an owner', async () => {
    const { api } = open(Staff, 'staff', { [`POST ${M}/staff`]: { id: 'st9' } });
    await press('Add a person');
    type(/^Name/, 'Zed');
    await pick(/^Role/, 'Manager');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(api.to(`POST ${M}/staff`)).toHaveLength(1));
    expect(api.to(`POST ${M}/staff`)[0]!.body).toEqual({ values: { name: 'Zed', email: '', role: 'manager', active: true } });
  });

  it('are shown to a member, who cannot set a PIN', async () => {
    open(Staff, 'staff', {}, 'member');
    expect(await screen.findByText('Only owners and admins set PINs.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add a person' })).toBeNull();
    expect((await screen.findAllByRole('button', { name: 'Set PIN' }))[0]).toBeDisabled();
  });
});

describe('settings', () => {
  it('are saved with the version they were read at', async () => {
    const { api } = open(Settings, 'settings', { [`GET ${API}/settings`]: rules, [`PUT ${API}/settings`]: { ...rules, version: 2 } });
    const name = await screen.findByLabelText(/^Name/);
    expect(name).toHaveValue('Corner Cafe');
    type(/^Name/, 'Corner Cafe 2');
    click('Save');
    await waitFor(() => expect(api.to(`PUT ${API}/settings`)).toHaveLength(1));
    expect(api.to(`PUT ${API}/settings`)[0]!.body).toMatchObject({ shopName: 'Corner Cafe 2', discountLimit: 10, version: 1, tableService: true, utcOffset: '+05:30', cashFloat: 100 });
  });

  it('print a test on the paper that is chosen', async () => {
    const paper: string[] = [];
    vi.spyOn(window, 'print').mockImplementation(() => { paper.push(document.body.textContent!); });
    open(Settings, 'settings', { [`GET ${API}/settings`]: rules });
    await pick(/^Width of the paper/, '58 mm');
    click('Print a test');
    await waitFor(() => expect(paper).toHaveLength(1));
    expect(paper[0]).toContain('Printer test · 58 mm');
    expect(screen.queryByText(/^Printer test/)).toBeNull();
  });

  it('cannot be saved by a member', async () => {
    open(Settings, 'settings', { [`GET ${API}/settings`]: rules }, 'member');
    expect(await screen.findByText('Only owners and admins change these.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
    vi.fn();
  });
});
