import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { Followers } from './Followers.tsx';
import { readPeople, type Follower, type FollowerAccount, type Note } from './followersApi.ts';

vi.setConfig({ testTimeout: 40_000 });
const F = `${API}/social/followers`;
const AT = '2026-12-01T10:00:00.000Z';
const show = (tab = 'people', session = owner) => renderPage(<Followers title="Followers" />, { definition, session, path: `/o/acme/followers?selectedtab=${tab}` });
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const pick = async (label: string, option: string, from: HTMLElement = document.body) => {
  await userEvent.click(within(from).getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

const follower = (over: Partial<Follower> = {}): Follower => ({
  id: 'f1', rev: 1, connection: 'k1', network: 'instagram', person: 'p1', handle: 'asha', name: 'Asha', picture: '', url: 'https://instagram.com/asha',
  sources: ['chat'], state: 'following', followedAt: null, leftAt: null, doNotMessage: false, lastMessaged: 0, messagesSent: 0, chat: 'c1',
  reach: 'now', reason: 'ready', windowClosesAt: AT, account: 'Acme Café', limit: 1000, ...over,
});
const account = (over: Partial<FollowerAccount> = {}): FollowerAccount => ({
  connection: 'k1', network: 'instagram', name: 'Acme Café', picture: 'https://cdn.x/a.png', followers: 1200, listed: 3, reachable: 1, left30Days: 0, canMessage: true,
  lastFile: { id: 'r1', connection: 'k1', network: 'instagram', fileName: '', found: 2, added: 2, returned: 0, left: 0, skipped: 0, by: 'owner@acme.com', createdAt: AT }, ...over,
});
const page = (followers: Follower[], over: Record<string, unknown> = {}) => ({ followers, total: followers.length, pageSize: 50, counts: { now: 1, by_hand: 1 }, accounts: [account()], ...over });
const note = (over: Partial<Note> = {}): Note => ({
  id: 'n1', follower: 'f1', connection: 'k1', network: 'instagram', handle: 'asha', name: 'Asha', text: 'Hello', way: 'bulk', status: 'queued', reason: '',
  reasonText: null, error: '', batch: 'b1', dueAt: AT, finishedAt: null, sender: 'owner@acme.com', createdAt: AT, ...over,
});
const SETTINGS = { bulkEnabled: true, bulkMax: 50, bulkGapSeconds: 30, personGapDays: 7, accountDailyLimit: 100 };
const people = [
  follower(),
  follower({ id: 'f2', name: '', handle: 'ravi', reach: 'by_hand', reason: 'window_closed', windowClosesAt: null, sources: ['chat', 'file'], messagesSent: 2, lastMessaged: Date.parse(AT), account: null }),
  follower({ id: 'f3', name: '', handle: '', url: '', reach: 'none', reason: 'odd_reason', state: 'left', sources: ['file'], doNotMessage: true, windowClosesAt: null }),
];

describe('The people of the accounts', () => {
  it('shows the accounts, filters, pages and marks who may be messaged', async () => {
    const api = mockApi({
      [`GET ${F}`]: page(people, { total: 120, accounts: [account(), account({ connection: 'k2', network: 'facebook', name: 'Acme Page', picture: '', followers: null, canMessage: false, lastFile: null })] }),
      [`POST ${F}/f1`]: follower({ doNotMessage: true }),
      [`POST ${F}/f3`]: { status: 500, body: { error: 'Down' } },
    });
    show();
    expect(await screen.findByText('Asha')).toBeInTheDocument();
    expect(screen.getByText('1,200 follow on Instagram.', { exact: false })).toBeInTheDocument();
    expect(screen.getByText('The network does not say how many follow.', { exact: false })).toBeInTheDocument();
    expect(screen.getByText('Cannot message')).toBeInTheDocument();
    expect(screen.getByText(/^Last file: without a name/)).toBeInTheDocument();
    expect(screen.getByText('@ravi')).toBeInTheDocument();
    expect(screen.getByText('Somebody')).toBeInTheDocument();
    expect(screen.getByText('odd_reason')).toBeInTheDocument();
    expect(screen.getByText('file · left')).toBeInTheDocument();
    expect(screen.getByText('wrote and file')).toBeInTheDocument();
    expect(screen.getByText(/^2, last /)).toBeInTheDocument();
    expect(screen.getByText('Instagram')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(`GET ${F}`).at(-1)?.query.get('page')).toBe('2'));
    await pick('Account', 'Acme Page (Facebook)');
    await pick('Can be written to', 'Write by hand');
    await pick('Following', 'Left');
    await pick('Known from', 'A follower file');
    await userEvent.type(screen.getByRole('textbox', { name: 'Search people' }), 'a');
    await waitFor(() => expect(api.to(`GET ${F}`).at(-1)?.query.get('search')).toBe('a'));
    const last = api.to(`GET ${F}`).at(-1)!.query;
    expect([last.get('account'), last.get('reach'), last.get('state'), last.get('source'), last.get('page')]).toEqual(['k2', 'by_hand', 'left', 'file', '1']);
    await press('Do not message Asha');
    expect(await screen.findByText('They will not be messaged.')).toBeInTheDocument();
    await press('Allow messages to Somebody');
    expect(await screen.findByText('Down')).toBeInTheDocument();
  });

  it('says when nobody fits, when no account can message, and why it could not load', async () => {
    const api = mockApi({ [`GET ${F}`]: { status: 500, body: { error: 'People are down' } } });
    show('people', member);
    expect(await screen.findByText('People are down')).toBeInTheDocument();
    api.set(`GET ${F}`, page([], { accounts: [], counts: {} }));
    await press('Try again');
    expect(await screen.findByText(/^Nobody fits/)).toBeInTheDocument();
    expect(screen.getByText(/^No account can send direct messages yet/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Message / })).not.toBeInTheDocument();
  });

  it('messages one person now, or notes a message written by hand', async () => {
    const api = mockApi({ [`GET ${F}`]: page(people), [`POST ${F}/f1/message`]: { message: note() }, [`POST ${F}/f2/by-hand`]: { message: note(), profile: '' } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Message' }));
    const one = await screen.findByRole('dialog', { name: 'Message Asha' });
    await userEvent.click(within(one).getByRole('button', { name: 'Send' }));
    expect(await within(one).findByText('Write the message')).toBeInTheDocument();
    await userEvent.type(within(one).getByRole('textbox', { name: 'Message' }), 'Hi {{name}');
    await userEvent.click(within(one).getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${F}/f1/message`)[0].body).toEqual({ text: 'Hi {name}' });
    await press('Write by hand');
    const hand = await screen.findByRole('dialog', { name: 'Write to @ravi by hand' });
    expect(within(hand).getByText(/^Window closed: write in the network's app/)).toBeInTheDocument();
    expect(within(hand).getByRole('link', { name: 'Open the profile' })).toBeInTheDocument();
    await userEvent.type(within(hand).getByRole('textbox', { name: 'Message' }), 'Wrote hi');
    await userEvent.click(within(hand).getByRole('button', { name: 'Note it' }));
    await waitFor(() => expect(api.to(`POST ${F}/f2/by-hand`)).toHaveLength(1));
  });

  it('writes by hand to somebody without a profile address, and closes', async () => {
    mockApi({ [`GET ${F}`]: page([follower({ reach: 'by_hand', reason: 'never_wrote', url: '' })]) });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Write by hand' }));
    const hand = await screen.findByRole('dialog');
    expect(within(hand).queryByRole('link')).not.toBeInTheDocument();
    await userEvent.click(within(hand).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('messages many: checks first, then sends', async () => {
    const api = mockApi({
      [`GET ${F}`]: page(people),
      [`POST ${F}/bulk`]: ({ body }: { body: unknown }) => ((body as { dryRun: boolean }).dryRun
        ? { batch: null, queued: 1, leftOut: [{ reason: 'gone', count: 1, text: 'Not on the list' }], dryRun: true, minutes: 1 }
        : { batch: 'b1', queued: 1, leftOut: [], dryRun: false, minutes: 1 }),
    });
    show();
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Pick Asha' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick @ravi' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick @ravi' }));
    await press('Message 1 person');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Message 1 person' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await press('Message 1 person');
    const d = await screen.findByRole('dialog', { name: 'Message 1 person' });
    await userEvent.type(within(d).getByRole('textbox', { name: 'Message' }), 'News');
    await userEvent.click(within(d).getByRole('button', { name: 'Check who gets it' }));
    expect(await within(d).findByText(/1 person gets it, over about 1 minute\./)).toBeInTheDocument();
    expect(within(d).getByText('1 left out: Not on the list', { exact: false })).toBeInTheDocument();
    await userEvent.click(within(d).getByRole('switch', { name: 'Only check who would get it' }));
    await userEvent.click(within(d).getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${F}/bulk`).at(-1)?.body).toEqual({ ids: ['f1'], text: 'News', dryRun: false });
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Pick Asha' })).not.toBeChecked());
    expect(screen.getByRole('button', { name: 'Message 0 people' })).toBeDisabled();
  });
});

describe('A follower file', () => {
  it('reads a file, refuses one it cannot read, and brings the people', async () => {
    const api = mockApi({ [`GET ${F}`]: page(people, { accounts: [account(), account({ connection: 'k2', name: 'Acme Page' })] }), [`POST ${F}/import`]: { id: 'r2' } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Bring a follower file' }));
    const d = await screen.findByRole('dialog', { name: 'Bring a follower file' });
    await userEvent.click(within(d).getByRole('button', { name: 'Bring them' }));
    expect(await within(d).findByText('Pick the account the file is of')).toBeInTheDocument();
    expect(within(d).getAllByText('Pick a file that names at least one person').length).toBeGreaterThan(0);
    const input = within(d).getByLabelText('Follower file');
    fireEvent.change(input, { target: { files: [] } });
    await userEvent.upload(input, new File(['{not json'], 'bad.json', { type: 'application/json' }));
    expect(await within(d).findByText(/^This file could not be read/)).toBeInTheDocument();
    await userEvent.upload(input, new File(['username,name\nasha,Asha\nravi,'], 'people.csv', { type: 'text/csv' }));
    expect(await within(d).findByText('2 people in people.csv.')).toBeInTheDocument();
    await pick('Account', 'Acme Page', d);
    await userEvent.click(within(d).getByRole('switch', { name: /^This is the whole list now/ }));
    await userEvent.click(within(d).getByRole('button', { name: 'Bring them' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${F}/import`)[0].body).toEqual({
      account: 'k2', fileName: 'people.csv', replace: true,
      people: [{ handle: 'asha', name: 'Asha', url: '', followedAt: '' }, { handle: 'ravi', name: '', url: '', followedAt: '' }],
    });
  });

  it('takes the only account by itself and closes', async () => {
    mockApi({ [`GET ${F}`]: page(people) });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Bring a follower file' }));
    const d = await screen.findByRole('dialog');
    expect(within(d).getByRole('combobox', { name: 'Account' })).toHaveTextContent('Acme Café');
    await userEvent.click(within(d).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('reads the network download, JSON lists, CSV and plain lines', () => {
    expect(readPeople('  ')).toEqual([]);
    const download = { relationships_followers: [{ string_list_data: [{ value: 'asha', href: 'https://www.instagram.com/asha', timestamp: 1_700_000_000 }] }, { string_list_data: [{ href: 'https://www.instagram.com/ravi/' }] }, { string_list_data: [] }] };
    expect(readPeople(JSON.stringify(download))).toEqual([
      { handle: 'asha', name: '', url: 'https://www.instagram.com/asha', followedAt: new Date(1_700_000_000_000).toISOString() },
      { handle: 'ravi', name: '', url: 'https://www.instagram.com/ravi/', followedAt: '' },
    ]);
    expect(readPeople(JSON.stringify({ nothing: 1 }))).toEqual([]);
    expect(readPeople(JSON.stringify([{ username: '@zoe', name: 'Zoe' }, { handle: 'li' }, { title: 'mo', url: 'https://x/mo' }, {}]))).toEqual([
      { handle: 'zoe', name: 'Zoe', url: '', followedAt: '' }, { handle: 'li', name: '', url: '', followedAt: '' }, { handle: 'mo', name: '', url: 'https://x/mo', followedAt: '' },
    ]);
    expect(readPeople('Handle,"Full Name",Profile,Followed\nzoe,"Zoe, Z",https://x/zoe,2026-01-01\n,No one,,\nli')).toEqual([
      { handle: 'zoe', name: 'Zoe, Z', url: 'https://x/zoe', followedAt: '2026-01-01' }, { handle: 'li', name: '', url: '', followedAt: '' },
    ]);
    expect(readPeople('@asha\r\nhttps://instagram.com/ravi/\n\n')).toEqual([
      { handle: 'asha', name: '', url: '', followedAt: '' }, { handle: 'ravi', name: '', url: '', followedAt: '' },
    ]);
  });
});

describe('The messages to followers', () => {
  it('filters, pages, shows reasons and stops a send', async () => {
    const api = mockApi({
      [`GET ${F}/messages`]: {
        total: 40, pageSize: 20,
        messages: [
          note(),
          note({ id: 'n2', name: '', status: 'skipped', reasonText: 'Messaged too recently', batch: null, dueAt: null, finishedAt: AT, way: 'direct' }),
          note({ id: 'n3', name: '', handle: '', status: 'failed', error: 'Refused', dueAt: null, way: 'by_hand' }),
          note({ id: 'n4', name: 'Li', status: 'queued', batch: null }),
        ],
      },
      [`POST ${F}/batches/b1/cancel`]: { cancelled: 1 },
    });
    show('messages');
    expect(await screen.findByRole('article', { name: 'To Asha' })).toBeInTheDocument();
    expect(screen.getByText('Messaged too recently')).toBeInTheDocument();
    expect(screen.getByText('Refused')).toBeInTheDocument();
    expect(screen.getByRole('article', { name: 'To Somebody' })).toBeInTheDocument();
    expect(within(screen.getByRole('article', { name: 'To Li' })).queryByRole('button')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(`GET ${F}/messages`).at(-1)?.query.get('page')).toBe('2'));
    await pick('Status', 'Left out');
    await pick('How', 'By hand');
    const q = api.to(`GET ${F}/messages`).at(-1)!.query;
    expect([q.get('status'), q.get('way'), q.get('page')]).toEqual(['skipped', 'by_hand', '1']);
    await press('Stop the rest of this send');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop this message to many?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${F}/batches/b1/cancel`)).toHaveLength(0);
    await press('Stop the rest of this send');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Stop this message to many?' })).getByRole('button', { name: 'Stop it' }));
    expect(await screen.findByText('Stopped.')).toBeInTheDocument();
  });

  it('is empty at first, says why it could not load, and members cannot stop', async () => {
    const api = mockApi({ [`GET ${F}/messages`]: { status: 500, body: { error: 'Log is down' } } });
    show('messages', member);
    expect(await screen.findByText('Log is down')).toBeInTheDocument();
    api.set(`GET ${F}/messages`, { total: 0, pageSize: 20, messages: [] });
    await press('Try again');
    expect(await screen.findByText('No message to followers yet.')).toBeInTheDocument();
    api.set(`GET ${F}/messages`, { total: 1, pageSize: 20, messages: [note()] });
    await pick('Status', 'Waiting');
    expect(await screen.findByRole('article', { name: 'To Asha' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Stop the rest of this send' })).not.toBeInTheDocument();
  });
});

describe('Files and settings', () => {
  it('lists the files brought', async () => {
    const api = mockApi({ [`GET ${F}/imports`]: { status: 500, body: { error: 'Files are down' } } });
    show('files');
    expect(await screen.findByText('Files are down')).toBeInTheDocument();
    api.set(`GET ${F}/imports`, { reads: [] });
    await press('Try again');
    expect(await screen.findByText('No follower file was brought yet.')).toBeInTheDocument();
  });

  it('shows each file', async () => {
    mockApi({ [`GET ${F}/imports`]: { reads: [account().lastFile, { ...account().lastFile, id: 'r2', fileName: 'all.json' }] } });
    show('files');
    expect(await screen.findByText('Without a name')).toBeInTheDocument();
    expect(screen.getByText('all.json')).toBeInTheDocument();
  });

  it('owners save the settings and see a wrong number', async () => {
    const api = mockApi({ [`GET ${F}/settings`]: { status: 500, body: { error: 'No settings' } }, [`PUT ${F}/settings`]: SETTINGS });
    show('settings');
    expect(await screen.findByText('No settings')).toBeInTheDocument();
    api.set(`GET ${F}/settings`, SETTINGS);
    await press('Try again');
    const max = await screen.findByRole('spinbutton', { name: 'People in one send' });
    await userEvent.clear(max);
    await userEvent.type(max, '900');
    await press('Save');
    expect(await screen.findByText('From 1 to 500')).toBeInTheDocument();
    await userEvent.clear(max);
    await userEvent.type(max, '20');
    await press('Save');
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${F}/settings`)[0].body).toEqual({ ...SETTINGS, bulkMax: 20 });
  });

  it('members only read them', async () => {
    mockApi({ [`GET ${F}/settings`]: SETTINGS });
    show('settings', member);
    expect(await screen.findByText('Only owners and admins change these.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
  });
});
