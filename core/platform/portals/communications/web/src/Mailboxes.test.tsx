import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import type { Mailbox, Rule } from './mailboxApi.ts';
import { Mailboxes } from './Mailboxes.tsx';

const LIST = `GET ${API}/mailboxes`;
const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const rule = (address: string, more: Partial<Rule> = {}): Rule => ({ address, displayName: 'Acme help', opens: 'support', promise: '24 to 48 hours', ai: true, answers: true, takes: true, ...more });
const mailbox = (id: string, name: string, more: Partial<Mailbox> = {}): Mailbox => ({
  id, name, provider: 'Gmail / Google Workspace', kind: 'gmail', address: `${id}@acme.com`, state: 'connected', problem: '', reads: true, reading: false,
  lastReadAt: '2026-12-19T10:00:00Z', lastError: '', connectedAt: '2026-12-01T10:00:00Z', added: false, rule: null, ...more,
});
const help = mailbox('help', 'Main', { rule: rule('help@acme.com') });
const all = (items: Mailbox[], waiting: Rule[] = []) => ({ items, waiting, support: 'https://support.example/o/acme/mail-automation', integrations: 'https://integrations.example/o/acme/connections' });
const open = (answer: unknown = all([help]), session = boss, path = '/') => {
  const api = mockApi({ [LIST]: answer });
  renderPage(<Mailboxes title="Mail automation" />, { definition, session, path });
  return api;
};
const card = async (name: string) => within((await screen.findByRole('heading', { name })).closest('.MuiPaper-root') as HTMLElement);
const answerDialog = async (name: string) => {
  await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
};
const leaving = () => {
  const assign = vi.fn();
  vi.stubGlobal('location', { ...window.location, assign });
  return assign;
};
afterEach(() => vi.unstubAllGlobals());

describe('mail automation', () => {
  it('shows how each inbox stands and what Support does with its mails', async () => {
    open(all([
      help,
      mailbox('new', 'New', { lastReadAt: null, rule: rule('new@acme.com', { takes: false, ai: false, opens: 'problem', promise: '', answers: false }) }),
      mailbox('busy', 'Busy', { reading: true }),
      mailbox('sick', 'Sick', { lastError: 'Press Authorize again.' }),
      mailbox('sends', 'Sends', { reads: false }),
      mailbox('off', 'Off', { state: 'off', problem: 'It is switched off in Integrations.' }),
      mailbox('bad', 'Bad', { state: 'error', problem: '400 invalid_grant' }),
      mailbox('none', 'Nobody', { state: 'disconnected', address: '', connectedAt: null, reads: false }),
    ], [rule('old@acme.com'), rule('quiet@acme.com', { takes: false })]), member);
    const first = await card('help@acme.com');
    expect(first.getByText('Read for new emails')).toBeInTheDocument();
    expect(first.getByText(/^Main · Gmail \/ Google Workspace · connected /)).toBeInTheDocument();
    expect(first.getByText(/^Last read .*every two minutes/)).toBeInTheDocument();
    expect(first.getByText('A support ticket')).toBeInTheDocument();
    expect(first.getByText('24 to 48 hours')).toBeInTheDocument();
    expect(first.queryByText(/does not take its emails/)).not.toBeInTheDocument();
    const fresh = await card('new@acme.com');
    expect(fresh.getByText(/^Not read yet/)).toBeInTheDocument();
    expect(fresh.getByText('A reported problem')).toBeInTheDocument();
    expect(fresh.getByText('Switched off there')).toBeInTheDocument();
    expect(fresh.getByRole('link', { name: 'Support, Mail automation' })).toHaveAttribute('href', 'https://support.example/o/acme/mail-automation');
    expect((await card('busy@acme.com')).getByText('Being read now.')).toBeInTheDocument();
    expect((await card('sick@acme.com')).getByText('Cannot be read')).toBeInTheDocument();
    expect((await card('sends@acme.com')).getByText('Only sends')).toBeInTheDocument();
    expect((await card('off@acme.com')).getByText('Switched off')).toBeInTheDocument();
    expect((await card('bad@acme.com')).getByText('400 invalid_grant')).toBeInTheDocument();
    expect((await card('Nobody')).getByText('Gmail / Google Workspace')).toBeInTheDocument();
    expect((await card('old@acme.com')).getByText(/not connected, so no email arrives\.$/)).toBeInTheDocument();
    expect((await card('quiet@acme.com')).getByText(/not connected\.$/)).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
    expect(screen.getByText(/Only owners and admins/)).toBeInTheDocument();
  });

  it('leaves the password of a mailbox read over IMAP to Integrations', async () => {
    open(all([mailbox('shop', 'Shop', { kind: 'smtp', provider: 'SMTP' })]));
    const shop = await card('shop@acme.com');
    expect(shop.getByRole('link', { name: 'Settings in Integrations' })).toHaveAttribute('href', 'https://integrations.example/o/acme/connections');
    expect(shop.getByRole('button', { name: 'Stop reading: Shop' })).toBeInTheDocument();
    expect(shop.queryByRole('button', { name: /onnect/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Connect another mailbox' })).not.toBeInTheDocument();
  });

  it('goes to the sign-in page, and only to a safe one', async () => {
    const assign = leaving();
    const api = open(all([mailbox('none', 'Nobody', { state: 'disconnected' }), mailbox('sends', 'Sends', { reads: false }), mailbox('bad', 'Bad', { state: 'error' })]));
    const connect = await screen.findByRole('button', { name: 'Connect: Nobody' });
    expect(screen.getByRole('button', { name: 'Read its emails: Sends' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Connect again: Bad' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^(Disconnect|Remove): Nobody/ })).not.toBeInTheDocument();
    api.set(`POST ${API}/mailboxes/none/connect`, { id: 'none', url: 'javascript:alert(1)' });
    await userEvent.click(connect);
    expect(await screen.findByText('The address of the sign-in page is not safe.')).toBeInTheDocument();
    expect(assign).not.toHaveBeenCalled();
    api.set(`POST ${API}/mailboxes/none/connect`, { id: 'none', url: 'https://accounts.google.com/x' });
    await userEvent.click(connect);
    await waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/x'));
  });

  it('adds another through the same app', async () => {
    const assign = leaving();
    const api = open();
    const add = await screen.findByRole('button', { name: 'Connect another mailbox' });
    await userEvent.click(add);
    await answerDialog('Cancel');
    await userEvent.click(add);
    const dialog = within(screen.getByRole('dialog'));
    await userEvent.click(dialog.getByRole('button', { name: 'Go to sign-in' }));
    expect(await dialog.findByText('Give it a name')).toBeInTheDocument();
    await userEvent.type(dialog.getByLabelText(/^Name/), 'Sales');
    api.set(`POST ${API}/mailboxes`, { id: 'n', url: 'https://accounts.google.com/y' });
    await userEvent.click(dialog.getByRole('button', { name: 'Go to sign-in' }));
    await waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/y'));
    expect(api.to(`POST ${API}/mailboxes`)[0]!.body).toEqual({ like: 'help', name: 'Sales' });
  });

  it('reads one now and stops reading it', async () => {
    const api = open();
    const READ = `POST ${API}/mailboxes/help/read`;
    const read = await screen.findByRole('button', { name: 'Read now: Main' });
    for (const [answer, says] of [[{ told: 3, busy: false, started: false }, '3 new emails.'], [{ told: null, busy: true, started: false }, 'It is being read already.'], [{ told: 0, busy: false, started: true }, 'From now on new emails are read.']] as const) {
      api.set(READ, answer);
      await userEvent.click(read);
      expect(await screen.findByText(says)).toBeInTheDocument();
    }
    const STOP = `POST ${API}/mailboxes/help/stop`;
    const stop = screen.getByRole('button', { name: 'Stop reading: Main' });
    await userEvent.click(stop);
    await answerDialog('Cancel');
    expect(api.to(STOP)).toHaveLength(0);
    api.set(STOP, { stopped: true });
    api.set(LIST, all([{ ...help, reads: false }]));
    await userEvent.click(stop);
    await answerDialog('Stop reading');
    expect(await screen.findByText('Only sends')).toBeInTheDocument();
  });

  it('disconnects one and says what is left to do', async () => {
    const extra = mailbox('extra', 'Extra', { added: true });
    const half = mailbox('half', 'Half', { added: true, state: 'disconnected', address: '' });
    const api = open(all([help, extra, half]));
    const main = await screen.findByRole('button', { name: 'Disconnect: Main' });
    await userEvent.click(main);
    expect(await screen.findByText(/You can connect it again/)).toBeInTheDocument();
    await answerDialog('Cancel');
    api.set(`POST ${API}/mailboxes/help/disconnect`, { removed: false, note: 'Google did not confirm it.' });
    await userEvent.click(main);
    await answerDialog('Disconnect');
    expect(await screen.findByText('Google did not confirm it.')).toBeInTheDocument();
    api.set(`POST ${API}/mailboxes/extra/disconnect`, { removed: true, note: '' });
    api.set(LIST, all([help, half]));
    await userEvent.click(screen.getByRole('button', { name: 'Disconnect: Extra' }));
    expect(await screen.findByText(/goes from this list/)).toBeInTheDocument();
    await answerDialog('Disconnect');
    expect(await screen.findByText('Extra is disconnected.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'extra@acme.com' })).not.toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Remove: Half' })).toBeInTheDocument();
  });

  it('says how the sign-in ended', async () => {
    open(all([help, mailbox('bare', 'Bare', { address: '' })]), boss, '/?connected=help');
    const done = await screen.findByText(/^help@acme\.com is connected/);
    await userEvent.click(within(done.closest('[role="alert"]') as HTMLElement).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/is connected\. Emails/)).not.toBeInTheDocument();
  });

  it('names one without an address, and keeps why a sign-in failed', async () => {
    open(all([mailbox('bare', 'Bare', { address: '' })]), boss, '/?connected=bare');
    expect(await screen.findByText(/^Bare is connected/)).toBeInTheDocument();
  });

  it('keeps why a sign-in failed', async () => {
    open(all([help]), boss, '/?error=The+provider+said%3A+no');
    expect(await screen.findByText('The mailbox was not connected. The provider said: no')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/was not connected/)).not.toBeInTheDocument();
  });

  it('says where the first one comes from, and when they do not load', async () => {
    const api = open({ status: 504, body: { error: 'Integrations did not answer in time.' } });
    expect(await screen.findByText('Integrations did not answer in time.')).toBeInTheDocument();
    api.set(LIST, all([]));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('link', { name: 'Integrations, Connections' })).toHaveAttribute('href', 'https://integrations.example/o/acme/connections');
    expect(screen.queryByRole('button', { name: 'Connect another mailbox' })).not.toBeInTheDocument();
  });
});
