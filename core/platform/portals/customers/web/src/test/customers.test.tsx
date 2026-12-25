import { checkForm } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { joinSchema, schemas } from '../CustomerActions.tsx';
import { custom } from '../custom.tsx';
import { answer, API, click, find, here, ida, list, M, open, pick, rec, refused, type } from './fixtures.tsx';

const nothing = { customer: rec('c1', { name: 'Ida Moe', visits: 0, spent: 0, points: 0 }), activity: [], points: [], vouchers: [], feedback: [], signIns: [] };
const full = {
  customer: ida,
  activity: [rec('a1', { title: 'Haircut', portal: 'salon', status: 'done', amount: 900, at: '2026-12-20T10:00:00Z' }), rec('a2', { title: 'Called about Diwali', portal: 'customers', at: '2026-12-19T10:00:00Z' })],
  points: [rec('p1', { label: 'Haircut', points: 9, balance: 120 })],
  vouchers: [rec('v1', { code: 'ABCD2345', what: 'Free tea', until: '2027-01-20', status: 'ready' })],
  feedback: [rec('f1', { rating: 5, comment: 'Lovely', reply: 'Thank you', status: 'answered' }), rec('f2', { rating: 2, status: 'new' })],
  signIns: [rec('s1', { app: 'Salon', device: 'Pixel 9', status: 'active', until: '2027-06-01T10:00:00Z' }), rec('s2', { app: 'Food', status: 'ended', until: '2026-12-01T10:00:00Z' })],
};
const page = `GET ${API}/people/c1`;

describe('customers', () => {
  it('are found with everything about them', async () => {
    open(custom.customers!, 'customers', { [page]: full });
    await find(/^Customer/, /Ida Moe/);
    await waitFor(() => expect(here()).toBe('/customers?customer=c1'));
    expect(await screen.findByText('4.5 of 5')).toBeInTheDocument();
    for (const shown of ['Called about Diwali', 'ABCD2345', 'Lovely · Answer: Thank you', '2 of 5', 'Lucknow', 'No']) expect(screen.getByText(shown)).toBeInTheDocument();
    expect(screen.getByText(/^Pixel 9, until/)).toBeInTheDocument();
  });

  it('who are new have nothing yet, and can be let go of', async () => {
    open(custom.customers!, 'customers?customer=c1', { [page]: nothing }, 'member');
    expect(await screen.findByText('Not signed in to an app.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Give or take points' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Join a double record' })).not.toBeInTheDocument();
    fireEvent.click(await screen.findByLabelText('Clear'));
    await waitFor(() => expect(here()).toBe('/customers'));
  });

  it('are signed out of an app after asking', async () => {
    let fail = true;
    const { api } = open(custom.customers!, 'customers?customer=c1', { [page]: full, [`POST ${API}/sign-ins/s1/end`]: () => { const now = fail; fail = false; return now ? refused('Try again.') : rec('s1', {}); } });
    await click('Sign out');
    await answer('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    for (const said of ['Try again.', 'Signed out.']) {
      await click('Sign out');
      await answer('Sign out');
      expect(await screen.findByText(said)).toBeInTheDocument();
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    }
    expect(api.to(`POST ${API}/sign-ins/s1/end`)).toHaveLength(2);
    expect(api.to(page)).toHaveLength(2);
  });

  it('are all listed', async () => {
    open(custom.customers!, 'customers?selectedtab=all');
    expect(await screen.findByText('Ida M')).toBeInTheDocument();
  });
});

describe('work for one customer', () => {
  it('needs what it is about', () => {
    expect(checkForm(schemas.notes, { text: ' ' }).errors).toEqual({ text: 'Write the note.' });
    expect(checkForm(schemas.points, { points: '0', reason: '' }).errors).toEqual({ points: 'Enter the points to give or take.', reason: 'Say why.' });
    expect(checkForm(schemas.rewards, { reward: '' }).errors).toEqual({ reward: 'Choose the reward.' });
    expect(checkForm(schemas.feedback, { rating: '6' }).errors).toEqual({ rating: 'Choose 1 to 5.' });
    expect(checkForm(joinSchema, { customer: '' }).errors).toEqual({ customer: 'Find the other record.' });
  });

  it('gives points, saying why', async () => {
    let fail = true;
    const { api } = open(custom.customers!, 'customers?customer=c1', { [page]: full, [`POST ${API}/people/c1/points`]: () => { const now = fail; fail = false; return now ? refused('Too many.') : ida; } });
    await click('Give or take points');
    type(/^Points\s\*/, '-20');
    type(/^Why/, 'Wrong bill');
    await click('Save');
    expect(await screen.findByText('Too many.')).toBeInTheDocument();
    await click('Save');
    expect(await screen.findByText('Points changed.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/people/c1/points`)[1]!.body).toEqual({ points: -20, reason: 'Wrong bill' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('gives a reward there are points for', async () => {
    const rewards = list(rec('r1', { name: 'Free tea', points: 100, active: true }), rec('r2', { name: 'Free cut', points: 500 }), rec('r3', { name: 'Old gift', points: 10, active: false }));
    const { api } = open(custom.customers!, 'customers?customer=c1', { [page]: full, [`GET ${M}/rewards`]: rewards, [`POST ${API}/people/c1/rewards`]: rec('v2', {}) });
    await click('Give a reward');
    await waitFor(() => expect(api.to(`GET ${M}/rewards`)).toHaveLength(1));
    await pick(/^Reward/, 'Free tea (100 points)');
    await click('Save');
    expect(await screen.findByText('Voucher made. The customer gets its code.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/people/c1/rewards`)[0]!.body).toEqual({ reward: 'r1' });
  });

  it('writes notes and feedback down, or closes', async () => {
    const { api } = open(custom.customers!, 'customers?customer=c1', { [page]: nothing, [`POST ${API}/people/c1/feedback`]: rec('f3', {}) }, 'member');
    await click('Write a note');
    await click('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await click('Write down feedback');
    await pick(/^Rating/, '4 of 5');
    await click('Save');
    expect(await screen.findByText('Feedback saved.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/people/c1/feedback`)[0]!.body).toEqual({ rating: 4, comment: '', about: '' });
  });

  it('joins two records of one person after asking', async () => {
    let fail = true;
    const { api } = open(custom.customers!, 'customers?customer=c1', { [page]: full, [`POST ${API}/people/c1/merge`]: () => { const now = fail; fail = false; return now ? refused('This is the same customer.') : ida; } });
    await click('Join a double record');
    await find(/^The other record/, /Ida M\b(?!oe)/);
    const join = async (choice: string) => {
      await click('Join');
      await screen.findByText('Join these records?');
      const asked = screen.getAllByRole('dialog').at(-1)!;
      fireEvent.click(Array.from(asked.querySelectorAll('button')).find((b) => b.textContent === choice)!);
      await waitFor(() => expect(screen.queryByText('Join these records?')).not.toBeInTheDocument());
    };
    await join('Cancel');
    expect(api.to(`POST ${API}/people/c1/merge`)).toHaveLength(0);
    await join('Join');
    expect(await screen.findByText('This is the same customer.')).toBeInTheDocument();
    await join('Join');
    expect(await screen.findByText('Joined.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/people/c1/merge`)[1]!.body).toEqual({ from: 'c2' });
  });
});
