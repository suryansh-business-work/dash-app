import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { custom } from '../custom.tsx';
import { answerSchema } from '../Feedback.tsx';
import { settingsSchema } from '../Settings.tsx';
import { codeSchema } from '../Vouchers.tsx';
import { answer, API, click, list, M, open, rec, refused, type } from './fixtures.tsx';

/** Refuses the first call, then answers. */
function second(error: string, then: unknown) {
  let fail = true;
  return () => { const now = fail; fail = false; return now ? refused(error) : then; };
}

describe('vouchers', () => {
  const all = { [`GET ${M}/vouchers`]: list(rec('v1', { code: 'ABCD2345', what: 'Free tea', points: 100, until: '2027-01-20', status: 'ready' }, { customer: 'Ida Moe' }), rec('v2', { code: 'WXYZ6789', what: 'Free cut', points: 500, until: '2026-12-01', status: 'used' })) };

  it('are taken by their code', async () => {
    expect(checkForm(codeSchema, { code: ' ' }).errors).toEqual({ code: 'Enter the code of the voucher.' });
    const { api } = open(custom.vouchers!, 'vouchers', { ...all, [`POST ${API}/vouchers/ABCD2345`]: second('No voucher has this code.', rec('v1', {})) }, 'member');
    expect(await screen.findByText('Ida Moe')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
    type(/^Code/, ' abcd2345 ');
    await click('Take it');
    expect(await screen.findByText('No voucher has this code.')).toBeInTheDocument();
    await click('Take it');
    expect(await screen.findByText('Voucher taken.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/vouchers/ABCD2345`)[1]!.body).toEqual({ status: 'used' });
    await waitFor(() => expect(screen.getByLabelText(/^Code/)).toHaveValue(''));
  });

  it('are called off by owners after asking', async () => {
    const { api } = open(custom.vouchers!, 'vouchers', { ...all, [`POST ${API}/vouchers/ABCD2345`]: rec('v1', {}) });
    await click('Cancel');
    await answer('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/vouchers/ABCD2345`)).toHaveLength(0);
    await click('Cancel');
    await answer('Cancel it');
    expect(await screen.findByText('Cancelled, and the points are back.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/vouchers/ABCD2345`)[0]!.body).toEqual({ status: 'cancelled' });
  });
});

describe('feedback', () => {
  const said = { [`GET ${M}/feedback`]: list(rec('f1', { rating: 2, comment: 'Waited an hour', about: 'S1001', portal: 'salon', status: 'new' }, { customer: 'Ida Moe' }), rec('f2', { rating: 4, portal: 'customers', status: 'new' }, { customer: 'Bo Li' }), rec('f3', { rating: 5, portal: 'pos', status: 'closed' })) };

  it('is answered', async () => {
    expect(checkForm(answerSchema, { reply: '' }).errors).toEqual({ reply: 'Write the answer.' });
    const { api } = open(custom.feedback!, 'feedback', { ...said, [`POST ${API}/feedback/f1/answer`]: second('Try again.', rec('f1', {})) });
    expect(await screen.findByText(/S1001 · Waited an hour$/)).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: 'Answer' })[1]!);
    expect(await screen.findByText('Answer Bo Li')).toBeInTheDocument();
    await click('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    fireEvent.click(screen.getAllByRole('button', { name: 'Answer' })[0]!);
    fireEvent.change(await screen.findByLabelText(/^Answer\s\*/), { target: { value: 'Sorry, it will not happen again.' } });
    await click('Send the answer');
    expect(await screen.findByText('Try again.')).toBeInTheDocument();
    await click('Send the answer');
    expect(await screen.findByText('Answered.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/feedback/f1/answer`)[1]!.body).toEqual({ reply: 'Sorry, it will not happen again.' });
  });

  it('is closed without an answer', async () => {
    const { api } = open(custom.feedback!, 'feedback', { ...said, [`POST ${API}/feedback/f1/answer`]: second('Try again.', rec('f1', {})) }, 'member');
    for (const says of ['Try again.', 'Closed.']) {
      fireEvent.click((await screen.findAllByRole('button', { name: 'Close without one' }))[0]!);
      expect(await screen.findByText(says)).toBeInTheDocument();
    }
    expect(api.to(`POST ${API}/feedback/f1/answer`)[1]!.body).toEqual({ reply: '' });
  });
});

describe('the rules', () => {
  const now = { loyaltyOn: false, spendPerPoint: 100, earnIn: ['pos'], expireDays: 0, remindDays: 7, welcomePoints: 0, birthdayPoints: 0, referralsOn: false, referralPoints: 50, friendPoints: 50, notifyCustomers: true, savedAt: '', savedBy: '' };

  it('are changed by owners', async () => {
    expect(checkForm(settingsSchema, { ...now, spendPerPoint: '', expireDays: '9999' }).errors).toEqual({ spendPerPoint: 'Use 0.01 to 1000000.', expireDays: 'Use 0 to 3650.' });
    expect(checkForm(settingsSchema, { ...now, referralsOn: true }).errors).toEqual({ referralsOn: 'Turn on points first.' });
    expect(checkForm(settingsSchema, { ...now, loyaltyOn: true, referralsOn: true }).errors).toEqual({});
    const { api } = open(custom.settings!, 'settings', { [`GET ${API}/settings`]: now, [`PUT ${API}/settings`]: second('Try again.', now) });
    await click(/^Customers earn points/, 'switch');
    await click('Salon', 'checkbox');
    await click('Customers can send friends for points', 'switch');
    type(/^Points on a birthday/, '50');
    for (const says of ['Try again.', 'Saved.']) {
      await click('Save');
      expect(await screen.findByText(says)).toBeInTheDocument();
    }
    expect(api.to(`PUT ${API}/settings`)[1]!.body).toEqual({ loyaltyOn: true, spendPerPoint: 100, earnIn: ['pos', 'salon'], expireDays: 0, remindDays: 7, welcomePoints: 0, birthdayPoints: 50,
      referralsOn: true, referralPoints: 50, friendPoints: 50, notifyCustomers: true });
  });

  it('are only read by members', async () => {
    open(custom.settings!, 'settings', { [`GET ${API}/settings`]: { ...now, savedAt: '2026-12-20T10:00:00Z', savedBy: 'asha@acme.com' } }, 'member');
    expect(await screen.findByText(/^Last saved .* by asha@acme.com\.$/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
  });
});
