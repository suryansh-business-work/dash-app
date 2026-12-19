import { formatDateTime, formatMoney } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Access } from './Access.tsx';
import { Alerts } from './Alerts.tsx';
import { BankChecks } from './BankChecks.tsx';
import { custom } from './custom.tsx';
import type { Payee } from './desk.ts';
import { admin, definition, FIN, M, member, toast } from './fixtures.ts';
import { cycleText, Payees } from './Payees.tsx';

const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const pick = async (box: HTMLElement, label: string, option: string) => {
  await userEvent.click(within(box).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('Payees', () => {
  const path = `GET ${FIN}/payees`;
  const payee = (over: Partial<Payee> = {}): Payee => ({
    key: 'asha@x.co', name: 'Asha', email: 'asha@x.co', kind: 'partner', asked: 100, toPay: 50, paid: 900, wallet: 25, balance: 175, cycle: 'default', day: '', next: '2026-12-25', account: null, items: [], ...over,
  });
  const account = { withdrawal: 'w1', holder: 'Asha Rao', method: 'iban', account: '••••3000', verified: true };
  const items: Payee['items'] = [
    { module: 'withdrawals', id: 'w1', amount: 100, status: 'pending', dueOn: null, day: '2026-12-01', what: null },
    { module: 'payouts', id: 'p1', amount: 50, status: 'approved', dueOn: '2026-12-25', day: '2026-12-02', what: 'Workshops' },
    { module: 'payouts', id: 'p2', amount: 5, status: 'paid', dueOn: null, day: '2026-12-02', what: null },
  ];
  const rows = [payee({ account, items }), payee({ key: 'om', name: 'Om', email: '', account: { ...account, verified: false }, cycle: 'weekly', day: 'mon' }), payee({ key: 'uma', name: 'Uma', email: '' })];
  const answer = { totals: { asked: 300, toPay: 150, paid: 2700, wallet: 75 }, rows };

  it('names a cycle', () => {
    expect(cycleText({ cycle: 'weekly', day: 'fri' })).toBe('Weekly, on Friday');
    expect(cycleText({ cycle: 'yearly', day: '' })).toBe('yearly');
  });

  it('groups the requests of each payee with the balance, and finds one by words', async () => {
    mockApi({ [path]: answer });
    renderPage(<Payees title="Payees" />, { session: member, definition });
    const table = await screen.findByRole('table', { name: 'Payees' });
    expect(within(table).getByText('Checked')).toBeInTheDocument();
    expect(within(table).getByText('Not checked')).toBeInTheDocument();
    expect(within(table).getByText('Weekly, on Monday')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Find a payee'), 'zzz');
    expect(screen.getByText('Nobody matches.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Find a payee'));
    await userEvent.type(screen.getByLabelText('Find a payee'), 'ASHA');
    await userEvent.click(screen.getByRole('button', { name: 'Open Asha' }));
    const drawer = await screen.findByRole('dialog', { name: 'Asha' });
    expect(within(drawer).getByText(formatMoney(175))).toBeInTheDocument();
    const all = within(drawer).getByRole('table', { name: 'All their requests' });
    for (const what of ['Withdrawal', 'Workshops', 'Payment release']) expect(within(all).getByText(what)).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Change the cycle' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await gone();
  });

  it('says when an account was not checked', async () => {
    mockApi({ [path]: answer });
    renderPage(<Payees title="Payees" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Open Om' }));
    expect(within(await screen.findByRole('dialog', { name: 'Om' })).getByText('Not yet')).toBeInTheDocument();
  });

  it('says when nobody asked for money', async () => {
    mockApi({ [path]: { totals: { asked: 0, toPay: 0, paid: 0, wallet: 0 }, rows: [] } });
    renderPage(<Payees title="Payees" />, { session: admin, definition });
    expect(await screen.findByText('Nobody asked for money yet.')).toBeInTheDocument();
  });

  it('gives a payee a cycle of their own, with a reason', async () => {
    const put = `PUT ${FIN}/payees/cycle`;
    const api = mockApi({ [path]: answer, [put]: answer });
    renderPage(<Payees title="Payees" />, { session: admin, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Open Uma' }));
    const drawer = await screen.findByRole('dialog', { name: 'Uma' });
    expect(within(drawer).getByText('No account is known. It comes with their first withdrawal.')).toBeInTheDocument();
    const start = async () => {
      await userEvent.click(await within(drawer).findByRole('button', { name: 'Change the cycle' }));
      return screen.findByRole('dialog', { name: 'Payout cycle of Uma' });
    };
    const closed = () => waitFor(() => expect(screen.queryByRole('dialog', { name: 'Payout cycle of Uma' })).not.toBeInTheDocument());
    const save = (dialog: HTMLElement) => userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    const dialog = await start();
    await save(dialog);
    expect(await within(dialog).findByText('Say why.')).toBeInTheDocument();
    await pick(dialog, 'Paid', 'Weekly');
    await pick(dialog, 'On', 'Tuesday');
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Agreed by phone');
    await save(dialog);
    await toast('The payout cycle is changed.');
    expect(api.to(put)[0]?.body).toEqual({ payee: 'uma', cycle: 'weekly', day: 'tue', note: 'Agreed by phone' });
    await closed();
    const second = await start();
    await pick(second, 'Paid', 'At month end');
    expect(within(second).queryByLabelText('On')).not.toBeInTheDocument();
    await userEvent.type(within(second).getByLabelText('Reason'), 'x');
    await save(second);
    await waitFor(() => expect(api.to(put)[1]?.body).toEqual({ payee: 'uma', cycle: 'month-end', day: '', note: 'x' }));
    await closed();
    await userEvent.click(within(await start()).getByRole('button', { name: 'Cancel' }));
    await closed();
  }, 40_000);
});

describe('BankChecks', () => {
  const path = `GET ${FIN}/bank-checks`;
  const waiting = [
    { withdrawal: 'w1', holder: 'Asha Rao', method: 'iban', account: '••••3000', verified: false, payee: 'Asha', amount: 100, day: '2026-12-01' },
    { withdrawal: 'w2', holder: null, method: 'upi', account: 'om@bank', verified: false, payee: 'Om', amount: 5, day: '2026-12-01' },
    { withdrawal: 'w3', holder: null, method: 'swift', account: null, verified: false, payee: 'Uma', amount: 5, day: '2026-12-01' },
  ];
  const made = (id: string, over: object) => ({ id, withdrawal: 'w9', payee: 'Kiln Co', holder: 'Kiln', registeredName: 'Kiln Company', account: '••••1', method: 'swift', outcome: 'verified', match: 92, reference: 'T-1', note: null, by: 'priya@acme.com', at: '2026-12-02T10:00:00Z', ...over });
  const checks = [made('c1', {}), made('c2', { match: 65 }), made('c3', { match: 20, reference: null, note: 'Maiden name' }), made('c4', { outcome: 'failed', registeredName: null, match: 0, reference: null, payee: null, account: null })];

  it('lists the accounts to check and the checks made; members only look', async () => {
    mockApi({ [path]: { waiting, checks } });
    renderPage(<BankChecks title="Bank account checks" />, { session: member, definition });
    const table = await screen.findByRole('table', { name: 'Checks made' });
    expect(within(table).getByText('92% match')).toBeInTheDocument();
    expect(within(table).getByText('65% match')).toBeInTheDocument();
    expect(within(table).getByText('Maiden name')).toBeInTheDocument();
    expect(within(table).getAllByText(formatDateTime('2026-12-02T10:00:00Z'))).toHaveLength(4);
    expect(screen.queryByRole('button', { name: /Check the account/ })).not.toBeInTheDocument();
  });

  it('asks the bank through the gateway where payouts go through it', async () => {
    const ask = `POST ${FIN}/withdrawals/w1/check-with-bank`;
    const api = mockApi({ [path]: { waiting, checks: [], byBank: true }, [ask]: { asked: true } });
    renderPage(<BankChecks title="Bank account checks" />, { session: admin, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Ask the bank about Asha' }));
    await toast('The bank is asked. Its answer shows here by itself.');
    expect(api.to(ask)).toHaveLength(1);
    expect(api.to(path)).toHaveLength(2);
  });

  it('records a check with the name at the bank, and one that failed', async () => {
    const check = (id: string) => `POST ${FIN}/withdrawals/${id}/check`;
    const api = mockApi({
      [path]: { waiting, checks: [] }, [`POST ${FIN}/withdrawals/w1/account`]: { accountNumber: 'DE89370400440532013000' },
      [check('w1')]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { reference: 'This reference was used before.' } } }, [check('w2')]: { record: {}, match: 0 },
    });
    renderPage(<BankChecks title="Bank account checks" />, { session: admin, definition });
    expect(await screen.findByText('No account was checked yet.')).toBeInTheDocument();
    const start = async (name: string) => {
      await userEvent.click(await screen.findByRole('button', { name: `Check the account of ${name}` }));
      return screen.findByRole('dialog', { name: `Check the account of ${name}` });
    };
    const send = (dialog: HTMLElement) => userEvent.click(within(dialog).getByRole('button', { name: 'Record the check' }));
    const dialog = await start('Asha');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reveal' }));
    expect(await within(dialog).findByText('DE89370400440532013000')).toBeInTheDocument();
    await send(dialog);
    expect(await within(dialog).findByText('Enter the name the bank holds.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name at the bank'), 'Asha R Rao');
    await userEvent.type(within(dialog).getByLabelText('Bank reference'), 'T-9');
    await send(dialog);
    expect(await within(dialog).findByText('This reference was used before.')).toBeInTheDocument();
    api.set(check('w1'), { record: {}, match: 88 });
    await send(dialog);
    await toast('The account is checked. The names match 88%.');
    expect(api.to(check('w1'))[1]?.body).toEqual({ outcome: 'verified', registeredName: 'Asha R Rao', reference: 'T-9', note: '' });
    await gone();
    const other = await start('Om');
    await pick(other, 'Result', 'It is not, or the bank does not know it');
    await userEvent.type(within(other).getByLabelText('What is wrong'), 'Closed');
    await send(other);
    await toast('The account did not pass.');
    expect(api.to(check('w2'))[0]?.body).toEqual({ outcome: 'failed', registeredName: '', reference: '', note: 'Closed' });
    await gone();
    await userEvent.click(within(await start('Uma')).getByRole('button', { name: 'Cancel' }));
    await gone();
  }, 40_000);
});

describe('Alerts', () => {
  const rule = record({ name: 'Stuck refunds', event: 'refund-stuck', channel: 'slack', destination: '#finance', enabled: true }, { id: 'a1' });
  const list = `GET ${M('alert-rules')}`;
  const routes = { [list]: { items: [rule], total: 1, page: 1, pageSize: 25 } };
  const test = `POST ${FIN}/alert-rules/a1/test`;

  it('sends a test of an alert and says when it may not', async () => {
    const api = mockApi({ ...routes, [test]: { to: '#finance', channel: 'slack' } });
    renderPage(<Alerts title="Alert settings" />, { session: admin, definition });
    const table = await screen.findByRole('table', { name: 'Alerts to try' });
    const send = () => userEvent.click(within(table).getByRole('button', { name: 'Send a test of Stuck refunds' }));
    await send();
    await toast('A test of Stuck refunds is on its way.');
    api.set(test, { status: 422, body: { error: 'A test went out a moment ago. Try again in a minute.' } });
    await send();
    await toast('A test went out a moment ago. Try again in a minute.');
  });

  it('keeps members to reading', async () => {
    mockApi(routes);
    renderPage(<Alerts title="Alert settings" />, { session: member, definition });
    await screen.findByRole('table', { name: 'Alerts to try' });
    expect(screen.queryByRole('button', { name: /Send a test/ })).not.toBeInTheDocument();
  });
});

describe('Access', () => {
  const path = `${FIN}/access`;
  const people = [
    { email: 'priya@acme.com', role: 'admin', readOnly: false, by: null, at: null },
    { email: 'dev@acme.com', role: 'member', readOnly: false, by: null, at: null },
    { email: 'lena@acme.com', role: 'member', readOnly: true, by: 'priya@acme.com', at: '2026-12-02T10:00:00Z' },
    { email: 'bot@acme.com', role: 'guest', readOnly: false, by: null, at: null },
  ];

  it('makes a member read-only with a reason, and gives their rights back', async () => {
    const api = mockApi({ [`GET ${path}`]: { people, readOnly: false }, [`PUT ${path}`]: { people, readOnly: false } });
    renderPage(<Access title="Read-only people" />, { session: admin, definition });
    const table = await screen.findByRole('table', { name: 'People with Finance' });
    expect(within(table).queryByRole('button', { name: 'Change priya@acme.com' })).not.toBeInTheDocument();
    await userEvent.click(within(table).getByRole('button', { name: 'Change dev@acme.com' }));
    const dialog = await screen.findByRole('dialog', { name: 'Make them read-only: dev@acme.com' });
    const send = () => userEvent.click(within(dialog).getByRole('button', { name: 'Make them read-only' }));
    await send();
    expect(await within(dialog).findByText('Say why.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Auditor');
    await send();
    await toast('Saved.');
    expect(api.to(`PUT ${path}`)[0]?.body).toEqual({ email: 'dev@acme.com', readOnly: true, note: 'Auditor' });
    await gone();
    await userEvent.click(within(table).getByRole('button', { name: 'Change lena@acme.com' }));
    const back = await screen.findByRole('dialog', { name: 'Let them write again: lena@acme.com' });
    await userEvent.click(within(back).getByRole('button', { name: 'Cancel' }));
    await gone();
  }, 20_000);

  it('tells a read-only person so', async () => {
    mockApi({ [`GET ${path}`]: { people, readOnly: true }, [`GET ${path}/me`]: { readOnly: true } });
    const Page = custom['access']!;
    renderPage(<Page title="Read-only people" />, { session: member, definition });
    await screen.findByRole('table', { name: 'People with Finance' });
    expect(await screen.findByText('You can read Finance but not change it. Ask an owner or admin for more.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Change/ })).not.toBeInTheDocument();
  });
});
