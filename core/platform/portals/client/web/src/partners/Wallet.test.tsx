import { checkForm, mockApi } from '@dashapp/platform-ui/testing';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { OwnWallet, Wallet, Withdrawal } from './api.ts';
import { Money } from './Money.tsx';
import { withdrawSchema } from './schemas.ts';

const own: OwnWallet = {
  available: 900, currency: 'USD', minimum: 100,
  accounts: [{ id: 'a0', label: 'Gita (UPI)', last4: 'gita', verified: false }, { id: 'a1', label: 'Gita (bank account)', last4: '9012', verified: true }],
};
const asked = (more: Partial<Withdrawal> = {}): Withdrawal => ({ id: 'w1', asked: 400, amount: 400, status: 'pending', reason: '', note: '', label: 'Gita (bank account)', last4: '9012', at: '2026-12-01T10:00:00Z', ...more });
const money = (more: Partial<Wallet> = {}): Wallet => ({ currency: 'USD', paid: 0, coming: 0, waiting: 0, items: [], trend: { months: [], earned: [], paid: [] }, wallet: own, requests: [], ...more }) as Wallet;
const at = '/api/partner/acme/rao';
const open = () => render(<Money path={at} email="gita@rao.test" />);

describe('the wallet', () => {
  it('asks for money once, to a checked account, and shows the request', async () => {
    const api = mockApi({ [`GET ${at}/money`]: money(), [`POST ${at}/withdrawals`]: { status: 422, body: { error: 'Check the fields.', fields: { amount: 'You can withdraw up to $500.00.' } } } });
    open();
    expect(await screen.findByText('You have not asked for money yet.')).toBeInTheDocument();
    expect(screen.getByText('Of gita@rao.test')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Withdraw money' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Withdraw money' }));
    const form = screen.getByRole('form', { name: 'Withdraw money' });
    const send = () => userEvent.click(within(form).getByRole('button', { name: 'Ask for the money' }));
    await send();
    expect(await within(form).findByText('Enter an amount.')).toBeInTheDocument();
    const amount = within(form).getByLabelText(/Amount/);
    for (const [typed, says] of [['20', 'The minimum withdrawal is $100.00.'], ['900.01', 'You can withdraw up to $900.00.'], ['600', '']] as const) {
      await userEvent.clear(amount);
      await userEvent.type(amount, typed);
      if (says) expect(await within(form).findByText(says)).toBeInTheDocument();
    }
    await userEvent.click(within(form).getByLabelText(/^To/));
    expect(await screen.findByRole('option', { name: 'Gita (UPI) ••gita (not checked yet)' })).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(screen.getByRole('option', { name: 'Gita (bank account) ••9012' }));
    await send();
    expect(await within(form).findByText('You can withdraw up to $500.00.')).toBeInTheDocument();
    await userEvent.clear(amount);
    await userEvent.type(amount, '400');
    api.set(`POST ${at}/withdrawals`, asked({ status: 'sent' }));
    api.set(`GET ${at}/money`, money({ requests: [asked({ status: 'sent' })] }));
    await send();
    expect(await screen.findByText('Sent')).toBeInTheDocument();
    const [first, second] = api.to(`POST ${at}/withdrawals`).map((c) => c.body as { key: string });
    expect(second).toEqual({ key: first!.key, amount: 400, accountId: 'a1', note: '' });
    // Finance answers a moment later, and the page hears of it by itself.
    api.set(`GET ${at}/money`, money({ requests: [asked()] }));
    await waitFor(() => expect(within(screen.getByRole('list', { name: 'Your withdrawals' })).getByText('Waits for approval')).toBeInTheDocument(), { timeout: 10_000 });
  }, 30_000);

  it('says what became of a request, and why nothing can be withdrawn', async () => {
    const requests = [asked({ status: 'rejected', reason: 'Wrong account', note: 'Rent' }), asked({ id: 'w2', status: 'partially-approved', amount: 300 }), asked({ id: 'w3', status: 'odd' })];
    const api = mockApi({ [`GET ${at}/money`]: money({ wallet: { ...own, available: 50 }, requests }) });
    const first = open();
    const list = await screen.findByRole('list', { name: 'Your withdrawals' });
    for (const text of ['Not approved', 'Reason: Wrong account', 'Your note: Rent', 'On its way, in part', 'You asked for $400.00.', 'odd']) expect(within(list).getByText(text)).toBeInTheDocument();
    expect(screen.getByText('You can withdraw from $100.00 on.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${at}/money`, money({ wallet: { ...own, accounts: [own.accounts[0]!] } }));
    const second = open();
    expect(await screen.findByText(/There is no checked account of yours yet/)).toBeInTheDocument();
    second.unmount();
    api.set(`GET ${at}/money`, money({ wallet: { ...own, minimum: 0 } }));
    const third = open();
    await userEvent.click(await screen.findByRole('button', { name: 'Withdraw money' }));
    expect(screen.getByText('Up to $900.00')).toBeInTheDocument();
    third.unmount();
    api.set(`GET ${at}/money`, money({ wallet: null, requests }));
    const fourth = open();
    expect(await screen.findByRole('list', { name: 'Your withdrawals' })).toBeInTheDocument();
    fourth.unmount();
    api.set(`GET ${at}/money`, money({ wallet: null }));
    open();
    expect(await screen.findByText('Nothing was paid yet.')).toBeInTheDocument();
    expect(screen.queryByText('Your wallet')).toBeNull();
  });

  it('checks the form as the server does', () => {
    const check = (amount: string, accountId = 'a1') => checkForm(withdrawSchema(own), { amount, accountId, note: '' }).errors;
    expect(check('100')).toEqual({});
    expect(checkForm(withdrawSchema({ ...own, minimum: 0 }), { amount: '0', accountId: 'a1', note: '' }).errors.amount).toBe('The minimum withdrawal is $0.01.');
    expect(check('abc').amount).toBe('Enter an amount.');
    expect(check('100.001').amount).toBe('Use at most 2 decimals');
    expect(check('100', 'a0').accountId).toBe('Choose one of your accounts.');
  });
});
