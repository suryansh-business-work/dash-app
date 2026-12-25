import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import type { OwnMailbox, OwnMailboxes } from './mailboxApi.ts';
import { MyMailboxes } from './MyMailboxes.tsx';

const LIST = `GET ${API}/my-mailboxes`;
const of = (id: string, more: Partial<OwnMailbox> = {}): OwnMailbox => ({ id, provider: 'Gmail', address: `${id}@gmail.com`, state: 'connected', problem: '', connectedAt: '2026-12-01T10:00:00Z', usual: false, ...more });
const all = (...items: OwnMailbox[]): OwnMailboxes => ({ items, apps: [{ id: 'c1', name: 'Gmail' }], integrations: 'https://integrations.example/o/acme/connections' });
const open = (answer: unknown, path = '/') => {
  const api = mockApi({ [LIST]: answer });
  renderPage(<MyMailboxes title="My mailboxes" />, { definition, session: member, path });
  return api;
};
const press = async (name: string) => userEvent.click(await screen.findByRole('button', { name }));
const leaving = () => {
  const assign = vi.fn();
  vi.stubGlobal('location', { ...window.location, assign });
  return assign;
};
afterEach(() => vi.unstubAllGlobals());

describe('my mailboxes', () => {
  it('connects the first one at the provider', async () => {
    const api = open({ status: 500, body: { error: 'Not now.' } });
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(LIST, { ...all(), apps: [] });
    await press('Try again');
    expect(await screen.findByRole('link', { name: 'Integrations, Connections' })).toHaveAttribute('href', all().integrations);
  });

  it('goes to the sign-in page, and says why it cannot', async () => {
    const assign = leaving();
    const api = open(all(of('old', { state: 'error', problem: 'The permission was taken back.', connectedAt: null })));
    api.set(`POST ${API}/my-mailboxes`, { status: 400, body: { error: 'You can connect at most 5 mailboxes.' } });
    await press('Connect Gmail');
    expect(await screen.findByText('You can connect at most 5 mailboxes.')).toBeInTheDocument();
    api.set(`POST ${API}/my-mailboxes`, { id: 'n', url: 'https://accounts.google.com/a' });
    await press('Connect Gmail');
    await waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/a'));
    expect(api.to(`POST ${API}/my-mailboxes`)[0]!.body).toEqual({ like: 'c1' });
    expect(screen.getByText('The permission was taken back.')).toBeInTheDocument();
    api.set(`POST ${API}/my-mailboxes/old/connect`, { id: 'old', url: 'https://accounts.google.com/b' });
    await press('Connect again: old@gmail.com');
    await waitFor(() => expect(assign).toHaveBeenCalledWith('https://accounts.google.com/b'));
  });

  it('tests, chooses and disconnects', async () => {
    const api = open(all(of('one', { usual: true }), of('two')));
    const act = (what: string) => `POST ${API}/my-mailboxes/two/${what}`;
    expect(await screen.findByText('Used for your emails')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Use for my emails: one@gmail.com' })).not.toBeInTheDocument();
    api.set(act('test'), { status: 400, body: { error: 'Sign in again.' } });
    await press('Send a test: two@gmail.com');
    expect(await screen.findByText('Sign in again.')).toBeInTheDocument();
    api.set(act('test'), { to: 'two@gmail.com' });
    await press('Send a test: two@gmail.com');
    expect(await screen.findByText('A test email is on its way to two@gmail.com.')).toBeInTheDocument();
    api.set(act('usual'), { usual: true });
    api.set(LIST, all(of('one'), of('two', { usual: true })));
    await press('Use for my emails: two@gmail.com');
    expect(await screen.findByRole('button', { name: 'Use for my emails: one@gmail.com' })).toBeInTheDocument();
    const confirm = async (name: string) => {
      await press('Disconnect: two@gmail.com');
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await confirm('Cancel');
    expect(api.to(act('disconnect'))).toHaveLength(0);
    api.set(act('disconnect'), { note: 'Google did not answer. Remove the permission there too.' });
    await confirm('Disconnect');
    expect(await screen.findByText(/^Google did not answer/)).toBeInTheDocument();
    api.set(act('disconnect'), { note: '' });
    api.set(LIST, all());
    await confirm('Disconnect');
    expect(await screen.findByText('two@gmail.com is disconnected.')).toBeInTheDocument();
    expect(await screen.findByText(/^No mailbox yet/)).toBeInTheDocument();
  });

  it('says how the sign-in ended', async () => {
    open(all(of('one')), '/?connected=one');
    expect(await screen.findByText(/^Your mailbox is connected/)).toBeInTheDocument();
    await press('Close');
    expect(screen.queryByText(/^Your mailbox is connected/)).not.toBeInTheDocument();
  });

  it('says why a sign-in failed', async () => {
    open(all(), '/?error=Access%20denied');
    expect(await screen.findByText('The mailbox was not connected. Access denied')).toBeInTheDocument();
  });
});
