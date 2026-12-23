import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { actSchema, bookSchema, Bookings, waiveSchema } from '../Bookings.tsx';
import { Collections, receiveSchema } from '../Collections.tsx';
import { Handover } from '../Handover.tsx';
import { loanSchema, Loans } from '../Loans.tsx';
import { custom } from '../custom.tsx';
import { moneySchema } from '../money.tsx';
import { settingsSchema, Settings } from '../Settings.tsx';
import { Stock } from '../Stock.tsx';
import { API, booking, click, collections, dialog, here, M, open, pick, press, settings, type } from './fixtures.tsx';

const B = `${API}/bookings/bk1`;

describe('forms of money', () => {
  it('check what people write', () => {
    expect(Object.keys(custom)).toHaveLength(9);
    expect(checkForm(moneySchema, { amount: '1', receivedOn: '2027-01-01', mode: 'upi', tds: '' }).value?.tds).toBeUndefined();
    expect(checkForm(moneySchema, { amount: '0', receivedOn: '', mode: '' }).errors).toMatchObject({ amount: 'Enter an amount above 0', receivedOn: 'Enter the day', mode: 'Choose how it was paid.' });
    expect(checkForm(bookSchema, { amount: '1', receivedOn: '2027-01-01', mode: 'upi', quote: '' }).errors).toEqual({ quote: 'Choose the cost sheet.' });
    expect(checkForm(actSchema, { forfeitPercent: '120' }).errors).toEqual({ forfeitPercent: 'Use 0 to 100' });
    expect(checkForm(actSchema, { forfeitPercent: '' }).value?.forfeitPercent).toBeUndefined();
    expect(checkForm(waiveSchema, { reason: '' }).errors).toEqual({ reason: 'Say why it is waived.' });
    expect(checkForm(receiveSchema, { amount: '1', receivedOn: '2027-01-01', mode: 'upi', to: 'lease' }).errors).toEqual({ lease: 'Choose the lease.' });
    expect(checkForm(loanSchema, { loanStatus: '', loanAmount: '' }).errors).toEqual({ loanStatus: 'Choose where it stands.' });
  });
});

describe('bookings', () => {
  it('are listed, opened and started', async () => {
    open(Bookings, 'bookings');
    fireEvent.click(await screen.findByText('BK-SKY-0001'));
    expect(here()).toBe('/bookings/bk1');
    open(Bookings, 'bookings');
    await press('Book a unit');
    expect(here()).toBe('/bookings/new');
  });

  it('book a unit on a cost sheet with the token', async () => {
    const { api } = open(Bookings, 'bookings/new?quote=q1', { [`POST ${API}/book`]: booking() });
    type(/^Amount/, '500000');
    type(/^Second applicant/, 'Ravi Rao');
    click('Book');
    await waitFor(() => expect(here()).toBe('/bookings/bk1'));
    expect(api.to(`POST ${API}/book`)[0]!.body).toMatchObject({ quote: 'q1', applicant2: 'Ravi Rao', token: { amount: 500000, mode: 'neft', account: 'collection' } });
    open(Bookings, 'bookings/new');
    await press('Back');
    expect(here()).toBe('/bookings');
  });

  it('move on step by step, with demands, receipts and payments', async () => {
    const { api } = open(Bookings, 'bookings/bk1', {
      [`GET ${B}`]: booking(), [`POST ${B}/allot`]: {}, [`POST ${API}/dues/d1/demand`]: {}, [`POST ${API}/receipts/r1/clear`]: {}, [`POST ${API}/receipts/r1/bounce`]: {}, [`POST ${API}/receipts`]: {},
      [`POST ${API}/dues/d2/waive`]: {},
    });
    await press('Allot');
    type(/^Allotment number/, 'AL-7');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Allot' }));
    await waitFor(() => expect(api.to(`POST ${B}/allot`)[0]!.body).toMatchObject({ number: 'AL-7' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Demand' })[0]!);
    await waitFor(() => expect(api.to(`POST ${API}/dues/d1/demand`)).toHaveLength(1));
    click('Cleared');
    click('Bounced');
    await waitFor(() => expect(api.to(`POST ${API}/receipts/r1/bounce`)).toHaveLength(1));
    click('Record a payment');
    type(/^Amount/, '1000');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(api.to(`POST ${API}/receipts`)[0]!.body).toMatchObject({ booking: 'bk1', amount: 1000 }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Waive' })[1]!);
    type(/^Why/, 'Goodwill');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Waive' }));
    await waitFor(() => expect(api.to(`POST ${API}/dues/d2/waive`)[0]!.body).toEqual({ reason: 'Goodwill' }));
    click('Back');
    expect(here()).toBe('/bookings');
  });

  it('hand over the keys', async () => {
    const b = booking({ status: 'possession', allotmentNumber: 'AL-1', registrationNumber: 'SD-1', loanStatus: 'sanctioned', loanBank: 'HDFC', brokerageStatus: 'due', brokerage: 10 }, {
      partner: { id: 'cp', name: 'Prime', email: '', phone: '' }, detail: { ...booking().detail, keysTo: 'Asha', allottedOn: '2026-01-01', registeredOn: '2026-02-01' },
    });
    const { api } = open(Bookings, 'bookings/bk1', { [`GET ${B}`]: b, [`POST ${B}/handover`]: {}, [`POST ${B}/brokerage-paid`]: {} });
    await press('Hand over the keys');
    type(/^Keys handed to/, 'Asha Rao');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Hand over the keys' }));
    await waitFor(() => expect(api.to(`POST ${B}/handover`)[0]!.body).toMatchObject({ keysTo: 'Asha Rao' }));
    // The hand-over dialog is still closing here, and hides the page from the roles until it is gone.
    await press('Brokerage paid');
    await waitFor(() => expect(api.to(`POST ${B}/brokerage-paid`)).toHaveLength(1));
    expect(screen.getByText('Prime')).toBeInTheDocument();
  });

  it('are cancelled by an owner, who gives money back', async () => {
    const { api } = open(Bookings, 'bookings/bk1', { [`GET ${B}`]: booking(), [`POST ${B}/cancel`]: {} });
    await press('Cancel');
    type(/^Why/, 'Changed mind');
    type(/^Percent of the agreement value kept/, '5');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Cancel the booking' }));
    await waitFor(() => expect(api.to(`POST ${B}/cancel`)[0]!.body).toMatchObject({ reason: 'Changed mind', forfeitPercent: 5 }));
  });

  it('cancelled give money back', async () => {
    const off = booking({ status: 'cancelled', refundDue: 400 }, { buyer: null, unit: null, plan: null, dues: [], receipts: [] });
    const { api } = open(Bookings, 'bookings/bk1', { [`GET ${B}`]: off, [`POST ${B}/refund`]: {} });
    await press('Give money back');
    type(/^Amount/, '400');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Give back' }));
    await waitFor(() => expect(api.to(`POST ${B}/refund`)[0]!.body).toMatchObject({ amount: 400, booking: 'bk1' }));
    expect(screen.queryByRole('button', { name: 'Record a payment' })).toBeNull();
    expect(screen.getByText('No dues.')).toBeInTheDocument();
  });

  it('show a member no owner steps', async () => {
    open(Bookings, 'bookings/bk1', { [`GET ${B}`]: booking({ status: 'agreement' }) }, 'member');
    expect(await screen.findByRole('button', { name: 'Registered' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Waive' })).toBeNull();
  });

  it('with an unknown status show nothing to do next', async () => {
    open(Bookings, 'bookings/bk1', { [`GET ${B}`]: booking({ status: 'odd', brokerage: undefined, brokerageStatus: undefined, loanStatus: undefined }) });
    expect(await screen.findByText('Booking BK-SKY-0001')).toBeInTheDocument();
  });
});

describe('collections', () => {
  it('show money due, escrow and defaulters, and run the clock', async () => {
    const { api } = open(Collections, 'collections', { [`GET ${API}/collections`]: collections(), [`POST ${API}/clock/run`]: {} });
    expect(await screen.findByText(/ short$/)).toBeInTheDocument();
    expect(screen.getByText('In order')).toBeInTheDocument();
    click('Run now');
    await waitFor(() => expect(api.to(`POST ${API}/clock/run`)).toHaveLength(1));
    click('BK-1');
    expect(here()).toBe('/bookings/bk1');
  });

  it('record rent of a lease and money of a booking', async () => {
    const { api } = open(Collections, 'collections', { [`GET ${API}/collections`]: collections({ buckets: [], escrow: [], defaulters: [], recent: [] }), [`POST ${API}/receipts`]: {} });
    await press('Record money');
    await pick('For', 'Rent of a lease');
    await pick(/^Lease/, 'Ravi');
    type(/^Amount/, '20000');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(api.to(`POST ${API}/receipts`)[0]!.body).toMatchObject({ lease: 'l1', amount: 20000 }));
    expect(api.to(`POST ${API}/receipts`)[0]!.body).not.toHaveProperty('booking');
    click('Record money');
    await pick(/^Booking/, 'BK-SKY-0001');
    type(/^Amount/, '5');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(api.to(`POST ${API}/receipts`)[1]!.body).toMatchObject({ booking: 'bk1' }));
    click('All dues');
    expect(here()).toBe('/dues');
    click('All receipts');
    expect(here()).toBe('/receipts');
  });

  it('cannot be run by a member', async () => {
    open(Collections, 'collections', { [`GET ${API}/collections`]: collections() }, 'member');
    expect(await screen.findByText('Due now')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Run now' })).toBeNull();
  });
});

describe('home loans', () => {
  const loan = { id: 'bk1', version: 3, number: 'BK-1', buyer: 'Asha', unit: 'A-101', loanStatus: 'applied', loanBank: '', loanAmount: 0, loanDisbursed: 0, loanReference: '', loanContact: '', agreementValue: 1, outstanding: 0 };

  it('are listed and updated', async () => {
    const { api } = open(Loans, 'loans', { [`GET ${API}/loans`]: { rows: [loan, { ...loan, id: 'bk2', loanAmount: 100, loanBank: 'hdfc' }] }, [`PUT ${M}/bookings/bk1`]: {} });
    fireEvent.click((await screen.findAllByRole('button', { name: 'Update' }))[0]!);
    type(/^Sanctioned/, '2500000');
    type(/^Application number/, 'HL-9');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${M}/bookings/bk1`)[0]!.body).toEqual({
      values: { loanStatus: 'applied', loanBank: null, loanAmount: 2500000, loanReference: 'HL-9', loanContact: '' }, version: 3,
    }));
  });

  it('keep a sanctioned amount, and say when there are none', async () => {
    const { api } = open(Loans, 'loans', { [`GET ${API}/loans`]: { rows: [{ ...loan, loanAmount: 100, loanBank: 'hdfc' }] }, [`PUT ${M}/bookings/bk1`]: {} });
    await press('Update');
    type(/^Sanctioned/, '');
    fireEvent.click((await dialog()).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${M}/bookings/bk1`)[0]!.body).toMatchObject({ values: { loanAmount: null, loanBank: 'hdfc' } }));
    open(Loans, 'loans', { [`GET ${API}/loans`]: { rows: [] } });
    expect(await screen.findByText('No buyer has a loan yet. Set it on a booking.')).toBeInTheDocument();
  });
});

describe('handover', () => {
  it('sorts units by what still stands before the keys', async () => {
    const row = { id: 'bk1', number: 'BK-1', status: 'possession', buyer: 'Asha', unit: 'A-101', left: 0, snags: 0, possessionOn: '2027-01-01', handedOverOn: '', ready: true, blockers: [] };
    open(Handover, 'handover', { [`GET ${API}/handover`]: { rows: [row, { ...row, id: 'bk2', unit: 'A-102', ready: false, status: 'agreement', blockers: ['₹5 to pay'] }, { ...row, id: 'bk3', unit: 'A-103', ready: false, status: 'handed-over', handedOverOn: '2027-02-01' }] } });
    expect(await screen.findByText('Possession offered on 2027-01-01')).toBeInTheDocument();
    expect(screen.getByText('₹5 to pay')).toBeInTheDocument();
    expect(screen.getByText('Keys on 2027-02-01')).toBeInTheDocument();
    click('A-101 · Asha');
    expect(here()).toBe('/bookings/bk1');
  });

  it('opens the snags', async () => {
    open(Handover, 'handover', { [`GET ${API}/handover`]: { rows: [] } });
    await press('Snags');
    expect(here()).toBe('/snags');
  });
});

describe('stock', () => {
  it('shows materials at a site', async () => {
    const r = { material: 'Cement', measure: 'bag', ordered: 100, received: 60, issued: 20, returned: 0, inStock: 40, waiting: 40 };
    open(Stock, 'stock', { [`GET ${API}/stock`]: { project: { id: 'p1', name: 'Skyline' }, rows: [r, { ...r, material: 'Sand', measure: '', inStock: 0 }] } });
    expect(await screen.findByText('Cement (bag)')).toBeInTheDocument();
    expect(screen.getByText('Sand')).toBeInTheDocument();
    click('Purchases');
    expect(here()).toBe('/purchases');
  });

  it('says when nothing is ordered, or there is no project', async () => {
    open(Stock, 'stock', { [`GET ${API}/stock`]: { project: { id: 'p1', name: 'Skyline' }, rows: [] } });
    expect(await screen.findByText('Nothing ordered for Skyline yet.')).toBeInTheDocument();
    open(Stock, 'stock', { [`GET ${M}/projects`]: { items: [], total: 0, page: 1, pageSize: 100 } });
    expect(await screen.findByText('Add a project first.')).toBeInTheDocument();
  });
});

describe('settings', () => {
  it('check the rules', () => {
    const ok = { holdHours: '48', holdsPerBuyer: '2', leadDays: '90', discountLimit: '2', quoteDays: '15', demandDays: '15', reminderDays: '-3, 0, 7', poLimit: '100000' };
    expect(checkForm(settingsSchema, ok).errors).toEqual({});
    expect(checkForm(settingsSchema, { ...ok, reminderDays: '1, x', discountLimit: '60' }).errors).toMatchObject({ reminderDays: 'Write up to 8 whole days between -30 and 365, apart by commas.', discountLimit: 'Use 0 to 50' });
  });

  it('are saved and make a key for portals', async () => {
    const { api } = open(Settings, 'settings', { [`GET ${API}/settings`]: settings(), [`PUT ${API}/settings`]: settings({ version: 2 }), [`POST ${API}/settings/lead-key`]: { key: 'est_abc' } });
    type(await screen.findByLabelText(/^Reminders/).then(() => /^Reminders/), '-3, 0, 7, 30');
    click('Save');
    await waitFor(() => expect(api.to(`PUT ${API}/settings`)[0]!.body).toMatchObject({ reminderDays: [-3, 0, 7, 30], holdHours: 48, version: 1 }));
    click('Make the key');
    expect(await screen.findByText('est_abc')).toBeInTheDocument();
  });

  it('are only read by a member', async () => {
    open(Settings, 'settings', { [`GET ${API}/settings`]: settings({ leadKeySet: true }) }, 'member');
    expect(await screen.findByText('Only owners and admins change these.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Make a new key' })).toBeDisabled();
    expect(within(screen.getByRole('form', { name: 'Settings' })).getByRole('button', { name: 'Save' })).toBeDisabled();
  });
});
