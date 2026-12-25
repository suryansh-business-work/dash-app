import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick } from '../fixtures.ts';
import type { Mailbox, MailMessage, ThreadRow } from './api.ts';
import { MailPage } from './MailPage.tsx';

vi.setConfig({ testTimeout: 30_000 });

let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => { window.removeEventListener('dashapp:notify', onToast); vi.unstubAllGlobals(); });

const AT = `${CRM}/mail`;
const box = (id: string, more: Partial<Mailbox> = {}): Mailbox => ({ id, name: `Box ${id}`, account: `${id}@acme.com`, changes: true, problem: null, ...more });
const row = (id: string, more: Partial<ThreadRow> = {}): ThreadRow => ({ id, subject: `Subject ${id}`, people: ['Asha', 'Shop'], count: 2, snippet: 'Ten please', at: 1_700_000_000_000, unread: false, starred: false, ...more });
const mail = (id: string, more: Partial<MailMessage> = {}): MailMessage => ({ id, from: { name: 'Asha', address: 'asha@blue.example' }, to: ['g1@acme.com'], cc: [], at: 1_700_000_000_000, text: 'Ten please', unread: false, starred: false, files: [], ...more });
const talk = (id: string, more: Record<string, unknown> = {}) => ({ id, subject: `Subject ${id}`, messages: [mail('m1')], leads: [], ...more });

function open(answers: Record<string, unknown>, path = '/o/acme/mail', mailboxes = [box('g1'), box('g2', { account: '' }), box('g3', { problem: 'Press Authorize again.' })]) {
  const api = mockApi({ [`GET ${AT}`]: { mailboxes, canManage: true }, [`POST ${AT}/g1/threads/t1`]: { ok: true }, ...answers });
  renderPage(<MailPage title="Mail" />, { session: member, definition, path });
  return api;
}
const list = async () => within(await screen.findByRole('list', { name: 'Conversations' })).getAllByRole('button');
const click = (name: string) => userEvent.click(screen.getByRole('button', { name }));
const changes = (api: ReturnType<typeof open>) => api.to(`POST ${AT}/g1/threads/t1`).map((c) => (c.body as { what: string }).what);

describe('the mail page', () => {
  it('opens a conversation, its files and leads, and sorts it', async () => {
    const api = open({
      [`GET ${AT}/g1`]: { items: [row('t1', { unread: true }), row('t2', { subject: '', count: 1, at: null, starred: true })], next: 'n2' },
      [`GET ${AT}/g1/threads/t1`]: talk('t1', {
        messages: [mail('m1', { cc: ['boss@acme.com'], files: [{ id: 'f1', name: 'menu.pdf', type: 'application/pdf', size: 2048 }] }), mail('m2', { from: { name: '', address: 'g1@acme.com' }, text: '' })],
        leads: [{ id: 'l1', name: 'Blue Cafe', email: 'asha@blue.example' }, { id: 'l2', name: 'Green Cafe', email: 'asha@blue.example' }],
      }),
    });
    const rows = await list();
    expect(rows[0]).toHaveTextContent('Asha, Shop (2)New');
    expect(rows[1]).toHaveTextContent('Asha, ShopStarred(no subject)Ten please');
    // The second page repeats a conversation that moved meanwhile: it shows once.
    api.set(`GET ${AT}/g1`, { items: [row('t2'), row('t3')], next: '' });
    await click('Show more');
    await waitFor(async () => expect(await list()).toHaveLength(3));
    expect(screen.queryByRole('button', { name: 'Show more' })).not.toBeInTheDocument();

    await userEvent.click((await list())[0]!);
    const emails = within(await screen.findByRole('list', { name: 'Emails' })).getAllByRole('listitem');
    expect(emails[0]).toHaveTextContent('Asha (asha@blue.example)');
    expect(emails[0]).toHaveTextContent('Copy to boss@acme.com');
    expect(emails[1]).toHaveTextContent('This email has no text.');
    expect(screen.getByRole('link', { name: /menu\.pdf/ })).toHaveAttribute('href', `${AT}/g1/file?mail=m1&file=f1&name=menu.pdf`);
    expect(screen.getByRole('link', { name: 'Green Cafe' })).toHaveAttribute('href', '/o/acme/leads/l2');
    await waitFor(() => expect(changes(api)).toEqual(['read']));

    await click('Star');
    await click('Remove the star');
    expect(await screen.findByRole('button', { name: 'Star' })).toBeEnabled();
    await click('Mark as unread');
    expect((await list())[0]).toHaveTextContent('New');
    await userEvent.click((await list())[0]!);
    await waitFor(() => expect(changes(api)).toHaveLength(5));
    await click('Archive');
    await waitFor(async () => expect(await list()).toHaveLength(2));
    expect(changes(api)).toEqual(['read', 'star', 'unstar', 'unread', 'read', 'archive']);
  });

  it('says why a change or a conversation did not work', async () => {
    const api = open({
      [`GET ${AT}/g1`]: { items: [row('t1')], next: '' },
      [`GET ${AT}/g1/threads/t1`]: { status: 502, body: { error: 'Gmail is slow today.' } },
      [`POST ${AT}/g1/threads/t1`]: { status: 502, body: { error: 'Not allowed.' } },
    });
    await userEvent.click((await list())[0]!);
    expect(await screen.findByText('Gmail is slow today.')).toBeInTheDocument();
    await click('Move to the bin');
    await waitFor(() => expect(toasts).toContain('Not allowed.'));
    api.set(`GET ${AT}/g1/threads/t1`, talk('t1'));
    await click('Try again');
    expect(await screen.findByRole('list', { name: 'Emails' })).toBeInTheDocument();
    await click('Back to the list');
    expect(await list()).toHaveLength(1);
  });

  it('keeps the mailbox, folder and search in the address', async () => {
    const api = open({ [`GET ${AT}/g1`]: { items: [], next: '' }, [`GET ${AT}/g2`]: { status: 502, body: { error: 'Out of reach.' } } }, '/o/acme/mail?folder=sent&q=menu');
    expect(await screen.findByText('Nothing found')).toBeInTheDocument();
    const asked = () => api.calls.at(-1)!.query;
    expect([asked().get('folder'), asked().get('search')]).toEqual(['sent', 'menu']);
    await userEvent.clear(screen.getByLabelText('Search this folder'));
    await click('Search');
    expect(await screen.findByText('Nothing here')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Starred' }));
    await waitFor(() => expect(asked().get('folder')).toBe('starred'));
    await pick('Mailbox', 'Box g2');
    expect(await screen.findByText('Out of reach.')).toBeInTheDocument();
    api.set(`GET ${AT}/g2`, { items: [row('t1')], next: '' });
    await click('Try again');
    expect(await list()).toHaveLength(1);
    await pick('Mailbox', 'g3@acme.com');
    expect(await screen.findByText('Press Authorize again.')).toBeInTheDocument();
  });

  it('takes a conversation out of the bin and the archive', async () => {
    const answers = { [`GET ${AT}/g1`]: { items: [row('t1', { subject: '' })], next: '' }, [`GET ${AT}/g1/threads/t1`]: talk('t1') };
    const api = open(answers, '/o/acme/mail?folder=bin');
    await userEvent.click((await list())[0]!);
    await click('Take out of the bin');
    expect(await screen.findByText('Nothing here')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Archive' }));
    await userEvent.click((await list())[0]!);
    await click('Move to the inbox');
    expect(await screen.findByText('Nothing here')).toBeInTheDocument();
    expect(changes(api)).toEqual(['restore', 'inbox']);
  });

  it('only reads a mailbox that may not be changed', async () => {
    const api = open({ [`GET ${AT}/g1`]: { items: [row('t1', { unread: true })], next: '' }, [`GET ${AT}/g1/threads/t1`]: talk('t1') }, '/o/acme/mail', [box('g1', { changes: false })]);
    await userEvent.click((await list())[0]!);
    expect(await screen.findByRole('list', { name: 'Emails' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Star' })).not.toBeInTheDocument();
    expect(changes(api)).toEqual([]);
  });

  it('says what to do without a mailbox', async () => {
    const api = open({}, '/o/acme/mail', [box('g3', { problem: 'Press Authorize again.' })]);
    expect(await screen.findByText('Press Authorize again.')).toBeInTheDocument();
    api.set(`GET ${AT}`, { mailboxes: [], canManage: true });
    renderPage(<MailPage title="Mail" />, { session: member, definition });
    expect(await screen.findByText(/Connect Gmail or Microsoft 365/)).toBeInTheDocument();
    api.set(`GET ${AT}`, { mailboxes: [], canManage: false });
    renderPage(<MailPage title="Mail" />, { session: member, definition });
    expect(await screen.findByText(/An owner or admin sees all/)).toBeInTheDocument();
    api.set(`GET ${AT}`, { status: 500, body: { error: 'Broken.' } });
    renderPage(<MailPage title="Mail" />, { session: member, definition });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });
});
