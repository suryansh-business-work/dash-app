/** What HR reaches from a profile: the account at Admin, papers of Legal, confirmed addresses, emails, pay types and tax choices. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Emails, Profile as ProfileData, Rec } from '../api.ts';
import { admin, asha, details, HR, M, page, ravi, settings } from '../fixtures.ts';
import { payRules } from '../payrules/fixtures.ts';
import type { Access, AccessAsk } from './access.ts';
import type { Papers } from './PapersPanel.tsx';
import type { PersonRules } from './PayChoice.tsx';
import { People } from './People.tsx';

const SLOW = 40_000;
const E1 = `${HR}/employees/e1`;
const LATE = { timeout: 10_000 };
const emails: Emails = {
  work: { address: 'asha@acme.com', verified: false, verifiedAt: null, waiting: false }, personal: { address: 'asha@home.io', verified: true, verifiedAt: '2026-12-01T10:00:00Z', waiting: false },
};
const profile = (more: Partial<ProfileData> = {}): ProfileData => ({
  employee: asha, history: [], compensation: [], current: null, balances: null, adjustments: [], leave: [], targets: [], lines: [], manager: null, reports: [], seats: [], details, emails, ...more,
});
const routes = (more: Partial<ProfileData> = {}) => ({
  [`GET ${M('employees')}`]: page([asha, ravi]), [`GET ${HR}/settings`]: { settings, nextCode: 'EMP-0003' }, [`GET ${E1}/profile`]: profile(more), [`GET ${HR}/pay-rules`]: payRules(),
});
const open = (tab = '') => renderPage(<People title="People" />, { ...admin, path: `/o/acme/people?employee=e1${tab && `&selectedtab=${tab}`}` });
const dialog = () => within(screen.getByRole('dialog'));
const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));
const pressIn = (name: string) => userEvent.click(dialog().getByRole('button', { name }));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const choose = async (field: HTMLElement, option: string) => {
  await userEvent.click(field);
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

const ask = (more: Partial<AccessAsk>): AccessAsk => ({
  id: 'a1', action: 'access', role: 'member', portals: ['employee', 'gone'], note: 'New team', status: 'asked', by: 'hr@acme.com', at: '2026-12-01T10:00:00Z', answer: '', answeredBy: '', answeredAt: '', due: '', accessStatus: '', accessAnswer: '', accessAt: '', ...more,
});
const PORTALS = [{ value: 'employee', label: 'Employee' }, { value: 'projects', label: 'Projects' }, { value: 'it', label: 'IT' }];
const access = (more: Partial<Access> = {}): Access => ({ member: { email: 'asha@acme.com', role: 'member', portals: ['employee'] }, blocked: false, requests: [], portals: PORTALS, admin: 'https://admin.test/', ...more });

describe('The account of an employee', () => {
  it('asks Admin for an account when they have none', async () => {
    const api = mockApi({ ...routes(), [`GET ${E1}/access`]: access({ member: null }), [`POST ${E1}/access`]: access() });
    open('account');
    expect(await screen.findByText(/They have no account in this organization/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send sign-in help' })).not.toBeInTheDocument();
    await press('Ask for an account');
    await choose(dialog().getByRole('combobox', { name: /^Portals/ }), 'IT');
    await pressIn('Ask Admin');
    await closed();
    expect(api.to(`POST ${E1}/access`)[0]!.body).toEqual({ action: 'invite', role: 'member', portals: ['employee', 'it'], note: '' });
  }, SLOW);

  it('asks for changes, takes a request back and sends sign-in help', async () => {
    const api = mockApi({ ...routes(), [`GET ${E1}/access`]: access(), [`POST ${E1}/access`]: {}, [`POST ${E1}/access/mail`]: { status: 429, body: { error: 'Try again later' } } });
    open('account');
    await userEvent.click(await screen.findByRole('button', { name: 'Ask for a change' }));
    await choose(dialog().getByRole('combobox', { name: 'What Admin should do' }), 'Block sign-in');
    expect(dialog().queryByRole('combobox', { name: /^Portals/ })).not.toBeInTheDocument();
    await pressIn('Ask Admin');
    await closed();
    expect(api.to(`POST ${E1}/access`)[0]!.body).toEqual({ action: 'suspend', role: 'member', portals: [], note: '' });

    await userEvent.click(await screen.findByRole('button', { name: 'Send sign-in help' }));
    await pressIn('Cancel');
    await closed();
    await press('Ask for a change');
    await pressIn('Cancel');
    await closed();
    await press('Send sign-in help');
    await pressIn('Send');
    expect(await screen.findByText('Try again later', undefined, LATE)).toBeInTheDocument();
    expect(api.to(`POST ${E1}/access/mail`)).toHaveLength(1);
  }, SLOW);

  it('shows what was asked and answered', async () => {
    const done = ask({ id: 'a2', action: 'remove', portals: [], note: '', status: 'declined', answer: 'Still needed', answeredBy: 'boss@acme.com', answeredAt: '2026-12-02T10:00:00Z' });
    const silent = ask({ id: 'a3', action: 'restore', portals: [], note: '', status: 'approved', answeredBy: 'boss@acme.com', answeredAt: '2026-12-02T10:00:00Z' });
    const api = mockApi({ ...routes(), [`GET ${E1}/access`]: access({ requests: [ask({}), done, silent], member: { email: 'asha@acme.com', role: 'owner', portals: [] } }), [`DELETE ${E1}/access`]: {} });
    open('account');
    expect(await screen.findByText('Change the portals: Employee, gone')).toBeInTheDocument();
    expect(screen.getByText(/New team/)).toBeInTheDocument();
    expect(screen.getByText(/Still needed/)).toBeInTheDocument();
    expect(screen.getByText('Owner')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask for a change' })).toBeDisabled();
    await press('Take back');
    await waitFor(() => expect(api.to(`DELETE ${E1}/access`)).toHaveLength(1));
    expect(api.to(`DELETE ${E1}/access`)[0]!.query.get('request')).toBe('a1');
    expect(await screen.findByText('The request is taken back.', undefined, LATE)).toBeInTheDocument();
  }, SLOW);

  it('shows what became of an approved change', async () => {
    const gone = { action: 'remove', portals: [], note: '', status: 'approved', due: '2027-01-31', answeredBy: 'boss@acme.com', answeredAt: '2026-12-02T10:00:00Z' };
    const requests = [
      ask({ ...gone, id: 'a1', accessStatus: 'planned' }), ask({ ...gone, id: 'a2', accessStatus: 'refused', accessAnswer: 'The plan is full' }),
      ask({ ...gone, id: 'a3', status: 'closed', accessStatus: 'cancelled' }), ask({ ...gone, id: 'a4', status: 'closed', accessStatus: 'done' }),
    ];
    mockApi({ ...routes(), [`GET ${E1}/access`]: access({ requests }) });
    open('account');
    for (const said of ['Approved, not due yet', 'Could not be done', 'The plan is full', 'Taken back', 'Done']) expect(await screen.findByText(said)).toBeInTheDocument();
    expect(screen.getAllByText(/ · for /)).toHaveLength(4);
    expect(screen.getAllByRole('button', { name: 'Take back' })).toHaveLength(1);
  });

  it('asks to let a blocked person in again', async () => {
    const api = mockApi({ ...routes(), [`GET ${E1}/access`]: access({ member: null, blocked: true }), [`POST ${E1}/access`]: access() });
    open('account');
    expect(await screen.findByText(/Their sign-in is blocked/)).toBeInTheDocument();
    await press('Ask for a change');
    await pressIn('Ask Admin');
    await closed();
    expect(api.to(`POST ${E1}/access`)[0]!.body).toMatchObject({ action: 'restore', portals: [] });
  }, SLOW);

  it('says when Admin was asked next to an exit, and when not', async () => {
    const api = mockApi({ ...routes(), [`POST ${E1}/exit`]: { employee: asha, access: { asked: true } } });
    open();
    for (const said of ['Admin was asked about their account.', 'Saved, but Admin was not asked about their account: They have no account']) {
      await userEvent.click(await screen.findByRole('button', { name: 'Record exit' }));
      await pressIn('Reason and follow-up');
      expect(dialog().getByRole('checkbox', { name: 'Ask Admin to remove their account' })).toBeChecked();
      fireEvent.change(dialog().getByLabelText(/Last working day/), { target: { value: '2027-01-31' } });
      await pressIn('Record exit');
      expect(await screen.findByText(said, undefined, LATE)).toBeInTheDocument();
      await closed();
      api.set(`POST ${E1}/exit`, { employee: asha, access: { asked: false, why: 'They have no account' } });
    }
    expect(api.to(`POST ${E1}/exit`)[0]!.body).toMatchObject({ removeAccess: true });
  }, SLOW);
});

describe('Papers to sign', () => {
  const paper = { id: 'p1', kind: 'contract', title: 'Employment contract' };
  const asked = { id: 's1', paper: 'p0', kind: 'policy', title: 'Travel policy', status: 'signed', ours: true, by: 'hr@acme.com', at: '2026-12-01T10:00:00Z', closedAt: '2026-12-02T10:00:00Z', reason: null };
  it('asks them to sign papers of Legal', async () => {
    const papers: Papers = { papers: [paper, { id: 'p2', kind: 'policy', title: 'Conduct' }], groups: [{ id: 'g1', name: 'Joining papers', papers: ['p1', 'p2'] }], asked: [asked, { ...asked, id: 's2', title: 'Old deal', status: 'expired', closedAt: null, reason: 'Too late' }] };
    const api = mockApi({ ...routes(), [`GET ${E1}/legal`]: papers, [`POST ${HR}/legal`]: { asked: 1, waiting: 0 } });
    open('papers');
    expect(await screen.findByText('Signed')).toBeInTheDocument();
    expect(screen.getByText(/Too late/)).toBeInTheDocument();
    for (const [answer, said] of [[{ asked: 1, waiting: 0 }, 'Asked for: 1.'], [{ asked: 0, waiting: 1 }, 'They were asked before and have not answered: 1.']] as const) {
      api.set(`POST ${HR}/legal`, answer);
      await press('Ask them to sign');
      await pressIn('Ask');
      expect(await screen.findByText('Choose at least one paper')).toBeInTheDocument();
      await pressIn('Cancel');
      await closed();
      await press('Ask them to sign');
      await choose(dialog().getByRole('combobox', { name: /^Papers/ }), 'Employment contract (Contract)');
      await pressIn('Ask');
      expect(await screen.findByText(said, undefined, LATE)).toBeInTheDocument();
      await closed();
    }
    expect(api.to(`POST ${HR}/legal`)[0]!.body).toEqual({ employees: ['e1'], papers: ['p1'], message: '', readOnly: false });
    await press('Ask them to sign');
    await pressIn('Joining papers');
    await pressIn('Ask');
    await closed();
    expect(api.to(`POST ${HR}/legal`)[2]!.body).toEqual({ employees: ['e1'], papers: ['p1', 'p2'], message: '', readOnly: false });
    for (const [answer, said] of [[{ asked: 1, waiting: 0 }, 'Given to read: 1.'], [{ asked: 0, waiting: 1 }, 'They have it to read already.']] as const) {
      api.set(`POST ${HR}/legal`, answer);
      await press('Ask them to sign');
      await choose(dialog().getByRole('combobox', { name: /^Papers/ }), 'Employment contract (Contract)');
      await userEvent.click(dialog().getByRole('checkbox', { name: 'Only to read: nothing to sign' }));
      await pressIn('Ask');
      expect(await screen.findByText(said, undefined, LATE)).toBeInTheDocument();
      await closed();
    }
    expect(api.to(`POST ${HR}/legal`)[3]!.body).toEqual({ employees: ['e1'], papers: ['p1'], message: '', readOnly: true });
  }, SLOW);

  it('takes back what is not answered, after asking', async () => {
    const asks = [{ ...asked, status: 'opened', closedAt: null }, { ...asked, id: 's2', title: 'Old deal' }, { ...asked, id: 's3', title: 'From Legal', status: 'sent', ours: false, by: 'Legal' }];
    const api = mockApi({ ...routes(), [`GET ${E1}/legal`]: { papers: [paper], groups: [], asked: asks } satisfies Papers, [`POST ${HR}/legal/s1/withdraw`]: { status: 409, body: { error: 'It is answered or closed already' } } });
    open('papers');
    const back = await screen.findByRole('button', { name: 'Take back' });
    await userEvent.click(back);
    await pressIn('Cancel');
    await closed();
    expect(api.to(`POST ${HR}/legal/s1/withdraw`)).toHaveLength(0);
    for (const said of ['It is answered or closed already', 'The request is taken back.']) {
      await press('Take back');
      await pressIn('Take back');
      expect(await screen.findByText(said, undefined, LATE)).toBeInTheDocument();
      await closed();
      api.set(`POST ${HR}/legal/s1/withdraw`, { withdrawn: true });
    }
  }, SLOW);

  it('says when Legal has none', async () => {
    mockApi({ ...routes(), [`GET ${E1}/legal`]: { papers: [], groups: [], asked: [] } satisfies Papers });
    open('papers');
    expect(await screen.findByText(/Legal has no contract/)).toBeInTheDocument();
    expect(screen.getByText('They were not asked to sign anything yet.')).toBeInTheDocument();
  });
});

describe('Addresses and emails', () => {
  it('confirms an address with the code they got', async () => {
    const api = mockApi({ ...routes(), [`POST ${E1}/emails/work/code`]: { status: 429, body: { error: 'Five codes were sent' } }, [`POST ${E1}/emails/work/verify`]: { status: 422, body: { error: 'Check', fields: { code: 'That is not the code' } } } });
    open();
    const work = () => within(screen.getByRole('group', { name: 'Work email' }));
    expect(within(await screen.findByRole('group', { name: 'Personal email' })).getByText('Confirmed')).toBeInTheDocument();
    await userEvent.click(work().getByRole('button', { name: 'Send a code' }));
    expect(await screen.findByText('Five codes were sent', undefined, LATE)).toBeInTheDocument();
    api.set(`POST ${E1}/emails/work/code`, {});
    api.set(`GET ${E1}/profile`, profile({ emails: { ...emails, work: { ...emails.work, waiting: true } } }));
    await userEvent.click(work().getByRole('button', { name: 'Send a code' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Enter the code' }));
    await userEvent.type(dialog().getByLabelText(/^Code/), '123456');
    await pressIn('Confirm');
    expect(await screen.findByText('That is not the code')).toBeInTheDocument();
    api.set(`POST ${E1}/emails/work/verify`, {});
    await pressIn('Confirm');
    await closed();
    expect(api.to(`POST ${E1}/emails/work/verify`)[1]!.body).toEqual({ code: '123456' });
    await press('Enter the code');
    await pressIn('Cancel');
    await closed();
  }, SLOW);

  it('sends one email from the page', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/mails`]: { queued: 0, skipped: [], failed: [] } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Send an email' }));
    await userEvent.type(dialog().getByRole('textbox', { name: /^Subject/ }), 'Welcome');
    await userEvent.type(dialog().getByRole('textbox', { name: /^Message/ }), 'Glad you are here.');
    await pressIn('Send');
    expect(await screen.findByText('There was nobody to email.', undefined, LATE)).toBeInTheDocument();
    expect(api.to(`POST ${HR}/mails`)[0]!.body).toEqual({ employees: ['e1'], subject: 'Welcome', message: 'Glad you are here.', personal: false });
  }, SLOW);
});

describe('Pay by rate and tax choices', () => {
  const rate = (basis: string, more: object = {}): Rec => record({ effectiveFrom: '2026-01-01', reason: 'hire', currency: 'INR', payType: 'Hourly', payTypeId: 'p2', basis, rate: 500, ...more }, { id: `c-${basis}` });
  const rules = (more: Partial<PersonRules> = {}): PersonRules => ({
    choice: { version: 2, taxExempt: false, taxPercent: null, regime: '', skip: ['d1'], note: '' }, tables: ['Standard'], deductions: [{ value: 'd1', label: 'Pension' }], mode: 'slabs', month: '2026-12',
    estimate: { gross: 80000, taxable: 79000, tax: 4000, deductions: 5000, net: 75000 }, ...more,
  });

  it('shows the rate and revises it to a day rate', async () => {
    const api = mockApi({ ...routes({ compensation: [rate('hour'), rate('day', { currency: '' })] }), [`POST ${E1}/compensation`]: {}, [`GET ${E1}/pay-rules`]: rules() });
    open('pay');
    expect(await screen.findAllByText(/500.* for an hour/)).toHaveLength(2);
    expect(screen.getByText(/500.* for a day/)).toBeInTheDocument();
    await press('Revise pay');
    expect(await dialog().findByRole('textbox', { name: /^Rate for an hour/ })).toHaveValue('500');
    expect(dialog().queryByLabelText('Monthly amount')).not.toBeInTheDocument();
    await choose(dialog().getByRole('combobox', { name: /^Pay type/ }), 'Day rate');
    await userEvent.clear(dialog().getByRole('textbox', { name: /^Rate for a day/ }));
    await pressIn('Save');
    expect(await screen.findByText('Enter a rate above zero')).toBeInTheDocument();
    await userEvent.type(dialog().getByRole('textbox', { name: /^Rate for a day/ }), '4000');
    await pressIn('Save');
    await closed();
    expect(api.to(`POST ${E1}/compensation`)[0]!.body).toMatchObject({ payType: 'p3', rate: 4000, lines: [] });
    expect(api.to(`POST ${E1}/compensation`)[0]!.body).not.toHaveProperty('basis');
    await press('Revise pay');
    await choose(await dialog().findByRole('combobox', { name: /^Pay type/ }), 'The usual monthly salary');
    expect(await dialog().findByLabelText('Monthly amount')).toBeInTheDocument();
  }, SLOW);

  it('changes the tax table, the own percentage and the deductions of one person', async () => {
    const api = mockApi({ ...routes(), [`GET ${E1}/pay-rules`]: rules(), [`PUT ${E1}/pay-rules`]: {} });
    open('pay');
    expect(await screen.findByText('By tax table')).toBeInTheDocument();
    expect(screen.getByText(/75,000/)).toBeInTheDocument();
    await press('Change tax and deductions');
    await userEvent.type(dialog().getByLabelText('Own tax percentage'), '10');
    await pressIn('Save');
    await closed();
    expect(api.to(`PUT ${E1}/pay-rules`)[0]!.body).toEqual({ version: 2, taxExempt: false, taxPercent: 10, regime: '', skip: ['d1'], note: '' });
    await press('Change tax and deductions');
    await userEvent.click(dialog().getByRole('switch', { name: 'Pays no income tax' }));
    expect(dialog().queryByLabelText('Own tax percentage')).not.toBeInTheDocument();
    await pressIn('Cancel');
    await press('Yes, close');
    await closed();
  }, SLOW);

  it.each([
    [{ taxPercent: 10 }, '10% of the taxable pay'], [{ taxExempt: true }, 'None: exempt'], [{ regime: 'Old table' }, 'Old table'],
  ])('says whose tax it is: %o', async (own, said) => {
    mockApi({ ...routes(), [`GET ${E1}/pay-rules`]: rules({ choice: { ...rules().choice, ...own }, estimate: null }) });
    open('pay');
    expect(await screen.findByText(said)).toBeInTheDocument();
  });
});

describe('Hiring with an account', () => {
  const choices = { portals: PORTALS, usual: ['projects'], members: [{ email: 'nia@acme.com', role: 'member', portals: ['employee'] }] };
  const start = async () => {
    renderPage(<People title="People" />, { ...admin, path: '/o/acme/people?hire=1' });
    await userEvent.type(await screen.findByLabelText(/^Name/), 'Nia Roy');
    await press('Next');
    await userEvent.type(await screen.findByLabelText(/Job title/), 'Designer');
    fireEvent.change(screen.getByLabelText(/Date of joining/), { target: { value: '2026-12-07' } });
  };
  const finish = async (pay: () => Promise<void>) => {
    await press('Next');
    await pay();
    await press('Next');
    await screen.findByLabelText('Account holder name');
    await press('Next');
    await screen.findByText('Check the details, then hire.');
  };

  it('takes someone who has an account, and pays by the hour', async () => {
    const api = mockApi({ ...routes(), [`GET ${HR}/access`]: choices, [`POST ${HR}/hire`]: { status: 201, body: { employee: asha } } });
    await start();
    await choose(await screen.findByRole('combobox', { name: 'Someone with an account' }), 'nia@acme.com');
    expect(screen.getByLabelText(/Work email/)).toHaveValue('nia@acme.com');
    await press('Next');
    expect(await screen.findByText(/They have an account already/)).toBeInTheDocument();
    await finish(async () => {
      await choose(await screen.findByRole('combobox', { name: /^Pay type/ }), 'Hourly');
      await userEvent.type(screen.getByRole('textbox', { name: /^Rate for an hour/ }), '500');
    });
    expect(screen.getByText('Not asked for')).toBeInTheDocument();
    expect(screen.getByText(/500.* an hour, from 2026-12-07/)).toBeInTheDocument();
    await press('Hire employee');
    await waitFor(() => expect(api.to(`POST ${HR}/hire`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/hire`)[0]!.body).toMatchObject({ email: 'nia@acme.com', compensation: { payType: 'p2', rate: 500 } });
    expect(api.to(`POST ${HR}/hire`)[0]!.body).not.toHaveProperty('account');
  }, SLOW);

  it('asks Admin for a new one with the usual portals of the department', async () => {
    const api = mockApi({ ...routes(), [`GET ${HR}/access`]: choices, [`POST ${HR}/hire`]: { status: 201, body: { employee: asha, access: { asked: true } } } });
    await start();
    await userEvent.type(screen.getByLabelText(/Work email/), 'new@acme.com');
    await press('Next');
    expect(await screen.findByText('Most people of the department also have: Projects')).toBeInTheDocument();
    await press('Add them');
    expect(screen.queryByRole('button', { name: 'Add them' })).not.toBeInTheDocument();
    await finish(async () => {
      await choose(await screen.findByRole('combobox', { name: /^Pay type/ }), 'Day rate');
      await userEvent.type(screen.getByRole('textbox', { name: /^Rate for a day/ }), '4000');
    });
    expect(screen.getByText('Ask Admin: Member, 2 portals')).toBeInTheDocument();
    expect(screen.getByText(/4,000.* a day, from/)).toBeInTheDocument();
    await press('Hire employee');
    expect(await screen.findByText('Admin was asked about their account.', undefined, LATE)).toBeInTheDocument();
    expect(api.to(`POST ${HR}/hire`)[0]!.body).toMatchObject({ account: { role: 'member', portals: ['employee', 'projects'] } });
  }, SLOW);
});
