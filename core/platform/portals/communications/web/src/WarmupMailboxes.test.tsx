import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { definition } from './fixtures.ts';
import { reportLine, WarmupMailboxes } from './WarmupMailboxes.tsx';
import { mailbox, plan, W } from './warmupFixtures.ts';
import type { Account, WarmMailbox } from './warmupApi.ts';

const LIST = `GET ${W}/mailboxes`;
const ACCOUNTS = `GET ${W}/accounts`;
const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const pool = (items: WarmMailbox[], most = 100) => ({ items, most, plan });
const open = (answer: unknown = pool([mailbox('a')])) => {
  const api = mockApi({ [LIST]: answer });
  renderPage(<WarmupMailboxes />, { definition, session: boss });
  return api;
};
const card = async (email: string) => within((await screen.findByRole('heading', { name: email })).closest('.MuiPaper-root') as HTMLElement);
const leaving = () => {
  const assign = vi.fn();
  vi.stubGlobal('location', { ...window.location, assign });
  return assign;
};
afterEach(() => vi.unstubAllGlobals());
const answerDialog = async (name: string) => {
  await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
};

describe('warm-up mailboxes', () => {
  it('shows how each mailbox stands and what it may do', async () => {
    open(pool([
      mailbox('a', { maxPerDay: 10, replyRate: 0, languages: ['hindi'] }),
      mailbox('b', { status: 'ready', health: 85, languages: ['english', 'hindi'], kind: 'smtp' }),
      mailbox('c', { status: 'paused', enabled: false, health: null, startedAt: null }),
      mailbox('d', { status: 'error', lastError: 'Sign in again at Integrations.', health: 40 }),
      mailbox('e', { status: 'needs-recovery', lastError: 'Gmail answered slowly.', health: 60 }),
    ]));
    const a = await card('a@acme.com');
    expect(a.getByText('Warming up')).toBeInTheDocument();
    expect(a.getByText(/^Gmail mailbox · day 8 · sends up to 19 today · started /)).toBeInTheDocument();
    expect(a.getByText('96%')).toBeInTheDocument();
    expect(a.getByText(/^Last 7 days: 80 sent · 70 reached an inbox · 2 in spam · 20 answers/)).toBeInTheDocument();
    expect(a.getByText('Own limits: at most 10 a day · answers 0% · 1 own language')).toBeInTheDocument();
    expect(a.getByRole('button', { name: 'Switch off: a@acme.com' })).toBeInTheDocument();
    expect(a.getByRole('button', { name: 'Run now: a@acme.com' })).toBeInTheDocument();
    const b = await card('b@acme.com');
    expect(b.getByText('Ready')).toBeInTheDocument();
    expect(b.getByText(/^Email sender/)).toBeInTheDocument();
    expect(b.getByText('Own limits: 2 own languages')).toBeInTheDocument();
    const c = await card('c@acme.com');
    expect(c.getByText('Paused')).toBeInTheDocument();
    expect(c.getByText('Not enough mail yet')).toBeInTheDocument();
    expect(c.getByText(/^Gmail mailbox$/)).toBeInTheDocument();
    expect(c.getByRole('button', { name: 'Switch on: c@acme.com' })).toBeInTheDocument();
    expect(c.queryByRole('button', { name: /^Run now/ })).not.toBeInTheDocument();
    const d = await card('d@acme.com');
    expect(d.getByText('Sign in again at Integrations.')).toBeInTheDocument();
    expect(d.queryByRole('button', { name: /^(Switch|Run now)/ })).not.toBeInTheDocument();
    expect(d.getByRole('button', { name: 'Remove: d@acme.com' })).toBeInTheDocument();
    expect((await card('e@acme.com')).getByText('Needs recovery')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add a mailbox' })).toBeEnabled();
  });

  it('says what to do first when the pool is empty, and when it is full', async () => {
    open(pool([]));
    expect(await screen.findByText(/No mailbox yet/)).toBeInTheDocument();
  });

  it('does not take another when the pool is full', async () => {
    open(pool([mailbox('a'), mailbox('b')], 2));
    expect(await screen.findByText('The pool is full. Remove a mailbox to add another.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add a mailbox' })).toBeDisabled();
  });

  it('says when it does not load, and tries again', async () => {
    const api = open({ status: 403, body: { error: 'Only owners and admins can do this.' } });
    expect(await screen.findByText('Only owners and admins can do this.')).toBeInTheDocument();
    api.set(LIST, pool([mailbox('a')]));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { name: 'a@acme.com' })).toBeInTheDocument();
  });

  it('switches one on and off, and shows why it could not', async () => {
    const api = open(pool([mailbox('a', { status: 'paused', enabled: false })]));
    const on = await screen.findByRole('button', { name: 'Switch on: a@acme.com' });
    api.set(`POST ${W}/mailboxes/a/enable`, { status: 422, body: { error: 'Sign in again first.' } });
    await userEvent.click(on);
    expect(await screen.findByText('Sign in again first.')).toBeInTheDocument();
    api.set(`POST ${W}/mailboxes/a/enable`, mailbox('a'));
    api.set(LIST, pool([mailbox('a')]));
    await userEvent.click(screen.getByRole('button', { name: 'Switch on: a@acme.com' }));
    const off = await screen.findByRole('button', { name: 'Switch off: a@acme.com' });
    expect(screen.queryByText('Sign in again first.')).not.toBeInTheDocument();
    expect(api.to(`POST ${W}/mailboxes/a/enable`)).toHaveLength(2);
    api.set(`POST ${W}/mailboxes/a/disable`, mailbox('a', { enabled: false, status: 'paused' }));
    api.set(LIST, pool([mailbox('a', { enabled: false, status: 'paused' })]));
    await userEvent.click(off);
    expect(await screen.findByRole('button', { name: 'Switch on: a@acme.com' })).toBeInTheDocument();
    expect(api.to(`POST ${W}/mailboxes/a/disable`)).toHaveLength(1);
  });

  it('runs one now and says what it did', async () => {
    const api = open();
    const RUN = `POST ${W}/mailboxes/a/run`;
    const run = await screen.findByRole('button', { name: 'Run now: a@acme.com' });
    api.set(RUN, { sent: 4, failed: 0, skipped: 0, found: 2, rescued: 1, replies: 1, paused: 0 });
    await userEvent.click(run);
    expect(await screen.findByText('4 sent · 2 found · 1 answered')).toBeInTheDocument();
    api.set(RUN, { status: 409, body: { error: 'It is running already.' } });
    await userEvent.click(run);
    expect(await screen.findByText('It is running already.')).toBeInTheDocument();
    expect(reportLine({ sent: 1, failed: 2, skipped: 0, found: 0, rescued: 0, replies: 0, paused: 0 })).toBe('1 sent · 0 found · 0 answered · 2 failed');
  });

  it('removes one only after it is confirmed', async () => {
    const api = open(pool([mailbox('a'), mailbox('b')]));
    const DELETE = `DELETE ${W}/mailboxes/a`;
    const remove = await screen.findByRole('button', { name: 'Remove: a@acme.com' });
    await userEvent.click(remove);
    expect(await screen.findByText(/Its warm-up history goes too/)).toBeInTheDocument();
    await answerDialog('Cancel');
    expect(api.to(DELETE)).toHaveLength(0);
    api.set(DELETE, { status: 500, body: { error: 'Could not remove it.' } });
    await userEvent.click(remove);
    await answerDialog('Remove');
    expect(await screen.findByText('Could not remove it.')).toBeInTheDocument();
    api.set(DELETE, { removed: true });
    api.set(LIST, pool([mailbox('b')]));
    await userEvent.click(remove);
    await answerDialog('Remove');
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'a@acme.com' })).not.toBeInTheDocument());
    expect(screen.getByRole('heading', { name: 'b@acme.com' })).toBeInTheDocument();
  });

  it('gives one its own limits, and leaves what is empty to the plan', async () => {
    const api = open(pool([mailbox('a', { maxPerDay: 10, replyRate: 20, languages: ['hindi'] })]));
    const PUT = `PUT ${W}/mailboxes/a`;
    await userEvent.click(await screen.findByRole('button', { name: 'Limits: a@acme.com' }));
    const dialog = within(await screen.findByRole('dialog'));
    expect(dialog.getByText('Limits of a@acme.com')).toBeInTheDocument();
    expect(dialog.getByLabelText('Most emails a day')).toHaveValue(10);
    expect(dialog.getByLabelText('Answers to what it receives (%)')).toHaveValue(20);
    expect(dialog.getByRole('checkbox', { name: /^Hindi/ })).toBeChecked();
    await userEvent.clear(dialog.getByLabelText('Most emails a day'));
    await userEvent.type(dialog.getByLabelText('Answers to what it receives (%)'), '5');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('The reply rate is a percentage, 0 to 100.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
    await userEvent.clear(dialog.getByLabelText('Answers to what it receives (%)'));
    await userEvent.click(dialog.getByRole('checkbox', { name: /^Hindi/ }));
    await userEvent.click(dialog.getByRole('checkbox', { name: /^English/ }));
    api.set(PUT, mailbox('a'));
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(PUT)[0]!.body).toEqual({ maxPerDay: null, replyRate: null, languages: ['english'] });
    expect(await screen.findByText('Limits saved.')).toBeInTheDocument();
  });

  it('refuses limits that are too high, and can be closed', async () => {
    open(pool([mailbox('a')]));
    await userEvent.click(await screen.findByRole('button', { name: 'Limits: a@acme.com' }));
    const dialog = within(await screen.findByRole('dialog'));
    expect(dialog.getByLabelText('Most emails a day')).toHaveValue(null);
    await userEvent.type(dialog.getByLabelText('Most emails a day'), '101');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Use 0 to 100 emails a day, or leave it empty.')).toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await answerDialog('Yes, close');
  });

  describe('adding one', () => {
    const accounts = { gmail: [{ id: 'g1', name: 'Sales', address: 'sales@acme.com', warmup: 'ready' as const }], senders: [{ id: 's1', name: 'Smtp', address: 'noreply@acme.com', warmup: null }], note: '' };

    it('adds a connected Gmail mailbox, and an email sender', async () => {
      const api = open(pool([]));
      api.set(ACCOUNTS, accounts);
      await userEvent.click(await screen.findByRole('button', { name: 'Add a mailbox' }));
      let dialog = within(await screen.findByRole('dialog'));
      await userEvent.click(await dialog.findByRole('button', { name: 'Add' }));
      expect(await dialog.findByText('Choose a mailbox.')).toBeInTheDocument();
      await userEvent.click(dialog.getByRole('combobox', { name: /^Mailbox/ }));
      await userEvent.click(await screen.findByRole('option', { name: 'sales@acme.com · Allowed for warm-up' }));
      api.set(`POST ${W}/mailboxes`, mailbox('g1'));
      api.set(LIST, pool([mailbox('g1')]));
      await userEvent.click(dialog.getByRole('button', { name: 'Add' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
      expect(api.to(`POST ${W}/mailboxes`)[0]!.body).toEqual({ kind: 'gmail', connection: 'g1' });
      expect(await screen.findByRole('heading', { name: 'g1@acme.com' })).toBeInTheDocument();
      await userEvent.click(screen.getByRole('button', { name: 'Add a mailbox' }));
      dialog = within(await screen.findByRole('dialog'));
      await userEvent.click(await dialog.findByRole('combobox', { name: 'Kind' }));
      await userEvent.click(await screen.findByRole('option', { name: /^Email sender/ }));
      await userEvent.click(dialog.getByRole('combobox', { name: /^Mailbox/ }));
      expect(await screen.findByRole('option', { name: 'noreply@acme.com' })).toBeInTheDocument();
      expect(screen.queryByRole('option', { name: /^sales@acme.com/ })).not.toBeInTheDocument();
    });

    it('says when nothing is connected, with what Integrations said', async () => {
      const api = open(pool([]));
      api.set(ACCOUNTS, { gmail: [], senders: [], note: 'Integrations did not answer in time.' });
      await userEvent.click(await screen.findByRole('button', { name: 'Add a mailbox' }));
      const dialog = within(await screen.findByRole('dialog'));
      expect(await dialog.findByText('Integrations did not answer in time.')).toBeInTheDocument();
      expect(dialog.getByText('Connect one under Integrations first.')).toBeInTheDocument();
      await answerDialog('Cancel');
    });

    it('says when the list of mailboxes does not load', async () => {
      const api = open(pool([]));
      api.set(ACCOUNTS, { status: 502, body: { error: 'Integrations is not reachable.' } });
      await userEvent.click(await screen.findByRole('button', { name: 'Add a mailbox' }));
      const dialog = within(await screen.findByRole('dialog'));
      expect(await dialog.findByText('Integrations is not reachable.')).toBeInTheDocument();
      api.set(ACCOUNTS, accounts);
      await userEvent.click(dialog.getByRole('button', { name: 'Try again' }));
      expect(await dialog.findByRole('combobox', { name: 'Kind' })).toBeInTheDocument();
    });
  });

  describe('the permission the warm-up needs from Google', () => {
    const gmail = (id: string, warmup: Account['warmup']): Account => ({ id, name: id, address: `${id}@acme.com`, warmup });
    const accounts = (...list: Account[]) => ({ gmail: list, senders: [{ id: 's1', name: 'Smtp', address: 'noreply@acme.com', warmup: null }], note: '' });
    const AUTHORIZE = (id: string) => `POST ${W}/accounts/${id}/authorize`;
    const SIGN_IN = 'https://accounts.google.com/authorize';

    it('says on each pool mailbox what it may do, in plain words', async () => {
      open(pool([
        mailbox('a', { warmup: 'ready' }),
        mailbox('b', { warmup: 'reauthorize' }),
        mailbox('c', { warmup: 'off' }),
        mailbox('d', { warmup: null }),
        mailbox('e', { kind: 'smtp', warmup: null }),
      ]));
      const a = await card('a@acme.com');
      expect(a.getByText('Allowed for warm-up')).toBeInTheDocument();
      expect(a.queryByRole('button', { name: /^Authorize/ })).not.toBeInTheDocument();
      const b = await card('b@acme.com');
      expect(b.getByText('Needs permission, authorize again')).toBeInTheDocument();
      expect(b.getByRole('button', { name: 'Authorize again: b@acme.com' })).toBeInTheDocument();
      const c = await card('c@acme.com');
      expect(c.getByText('Not allowed for warm-up yet')).toBeInTheDocument();
      expect(c.getByRole('button', { name: 'Authorize: c@acme.com' })).toBeInTheDocument();
      expect((await card('d@acme.com')).queryByText('Permission')).not.toBeInTheDocument();
      expect((await card('e@acme.com')).queryByText('Permission')).not.toBeInTheDocument();
    });

    it('opens the sign-in again from a pool mailbox, with its connection', async () => {
      const assign = leaving();
      const api = open(pool([mailbox('b', { warmup: 'reauthorize' })]));
      api.set(AUTHORIZE('c-b'), { id: 'c-b', url: SIGN_IN });
      await userEvent.click(await screen.findByRole('button', { name: 'Authorize again: b@acme.com' }));
      await waitFor(() => expect(assign).toHaveBeenCalledWith(SIGN_IN));
      expect(api.to(AUTHORIZE('c-b'))).toHaveLength(1);
    });

    it('says why it could not, and does not leave for an address that is not safe', async () => {
      const assign = leaving();
      const api = open(pool([mailbox('b', { warmup: 'reauthorize' })]));
      const again = await screen.findByRole('button', { name: 'Authorize again: b@acme.com' });
      api.set(AUTHORIZE('c-b'), { status: 404, body: { error: 'That Gmail mailbox is not connected.' } });
      await userEvent.click(again);
      expect(await screen.findByText('That Gmail mailbox is not connected.')).toBeInTheDocument();
      api.set(AUTHORIZE('c-b'), { id: 'c-b', url: 'http://evil.example/x' });
      await userEvent.click(again);
      expect(await screen.findByText('The address of the sign-in page is not safe.')).toBeInTheDocument();
      expect(assign).not.toHaveBeenCalled();
    });

    it('lets only the mailboxes that gave their permission be chosen, and shows the others with a way to fix it', async () => {
      const assign = leaving();
      const api = open(pool([]));
      api.set(ACCOUNTS, accounts(gmail('ok', 'ready'), gmail('old', 'reauthorize'), gmail('new', 'off'), gmail('blank', null)));
      await userEvent.click(await screen.findByRole('button', { name: 'Add a mailbox' }));
      const dialog = within(await screen.findByRole('dialog'));
      await userEvent.click(await dialog.findByRole('combobox', { name: /^Mailbox/ }));
      expect(await screen.findByRole('option', { name: 'ok@acme.com · Allowed for warm-up' })).not.toHaveAttribute('aria-disabled');
      expect(screen.getByRole('option', { name: 'old@acme.com · Needs permission, authorize again' })).toHaveAttribute('aria-disabled', 'true');
      expect(screen.getByRole('option', { name: 'new@acme.com · Not allowed for warm-up yet' })).toHaveAttribute('aria-disabled', 'true');
      expect(screen.getByRole('option', { name: 'blank@acme.com · Not allowed for warm-up yet' })).toHaveAttribute('aria-disabled', 'true');
      await userEvent.keyboard('{Escape}');
      expect(dialog.getByText('old@acme.com')).toBeInTheDocument();
      expect(dialog.getByText('new@acme.com')).toBeInTheDocument();
      api.set(AUTHORIZE('old'), { id: 'old', url: SIGN_IN });
      await userEvent.click(dialog.getByRole('button', { name: 'Authorize again: old@acme.com' }));
      await waitFor(() => expect(assign).toHaveBeenCalledWith(SIGN_IN));
      api.set(AUTHORIZE('new'), { status: 502, body: { error: 'Integrations is not reachable.' } });
      await userEvent.click(dialog.getByRole('button', { name: 'Authorize: new@acme.com' }));
      expect(await dialog.findByText('Integrations is not reachable.')).toBeInTheDocument();
    });

    it('says so when none of the mailboxes may join yet, and an email sender needs no permission', async () => {
      const api = open(pool([]));
      api.set(ACCOUNTS, accounts(gmail('new', 'off')));
      await userEvent.click(await screen.findByRole('button', { name: 'Add a mailbox' }));
      const dialog = within(await screen.findByRole('dialog'));
      expect(await dialog.findByText('None of them has given the warm-up its permission yet. Authorize one below.')).toBeInTheDocument();
      await userEvent.click(dialog.getByRole('combobox', { name: 'Kind' }));
      await userEvent.click(await screen.findByRole('option', { name: /^Email sender/ }));
      expect(dialog.queryByRole('button', { name: /^Authorize/ })).not.toBeInTheDocument();
      expect(dialog.queryByRole('button', { name: 'Connect another Gmail mailbox' })).not.toBeInTheDocument();
      await userEvent.click(dialog.getByRole('combobox', { name: /^Mailbox/ }));
      expect(await screen.findByRole('option', { name: 'noreply@acme.com' })).not.toHaveAttribute('aria-disabled');
    });

    it('connects another Gmail mailbox for the pool through Google', async () => {
      const assign = leaving();
      const api = open(pool([]));
      api.set(ACCOUNTS, accounts(gmail('ok', 'ready'), gmail('two', 'ready')));
      await userEvent.click(await screen.findByRole('button', { name: 'Add a mailbox' }));
      await userEvent.click(await screen.findByRole('button', { name: 'Connect another Gmail mailbox' }));
      await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
      const dialog = within(await screen.findByRole('dialog', { name: 'Connect another Gmail mailbox' }));
      await userEvent.click(dialog.getByRole('button', { name: 'Go to sign-in' }));
      expect(await dialog.findByText('Give it a name')).toBeInTheDocument();
      expect(api.to(`POST ${W}/accounts`)).toHaveLength(0);
      await userEvent.type(dialog.getByLabelText(/^Name/), 'Warm-up two');
      await userEvent.click(dialog.getByRole('combobox', { name: /^Sign in through the app of/ }));
      await userEvent.click(await screen.findByRole('option', { name: 'two@acme.com' }));
      api.set(`POST ${W}/accounts`, { id: 'n1', url: SIGN_IN });
      await userEvent.click(dialog.getByRole('button', { name: 'Go to sign-in' }));
      await waitFor(() => expect(assign).toHaveBeenCalledWith(SIGN_IN));
      expect(api.to(`POST ${W}/accounts`)[0]!.body).toEqual({ like: 'two', name: 'Warm-up two' });
    });

    it('can be closed without leaving, and is not offered when no Gmail mailbox is connected', async () => {
      const api = open(pool([]));
      api.set(ACCOUNTS, accounts(gmail('ok', 'ready')));
      await userEvent.click(await screen.findByRole('button', { name: 'Add a mailbox' }));
      await userEvent.click(await screen.findByRole('button', { name: 'Connect another Gmail mailbox' }));
      await answerDialog('Cancel');
      api.set(ACCOUNTS, accounts());
      await userEvent.click(screen.getByRole('button', { name: 'Add a mailbox' }));
      const dialog = within(await screen.findByRole('dialog'));
      expect(await dialog.findByText('Connect one under Integrations first.')).toBeInTheDocument();
      expect(dialog.queryByRole('button', { name: 'Connect another Gmail mailbox' })).not.toBeInTheDocument();
    });
  });
});
