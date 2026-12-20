import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, M, member, page } from './fixtures.ts';
import { SlackWorkspace } from './SlackWorkspace.tsx';

const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const support = record({ name: 'support', channelId: 'C01', topic: 'Tickets only', people: 3, joined: false, active: true }, { id: 'c1' });
const may = (scope: string, granted: boolean, needed = false) => ({ scope, what: `Do ${scope}`, granted, needed });
const workspace = { team: 'Acme', bot: 'alerts', permissions: [may('chat:write', true, true), may('users:read', false)], readAt: '2026-12-19T10:00:00Z', error: '', more: true };
const line = (ts: string, more: object = {}) => ({ ts, who: 'Ravi', app: false, mine: false, text: `Said ${ts}`, replies: 0, edited: false, files: [], event: false, ...more });
const at = `${API}/slack/channels/c1`;

const open = (more: Record<string, unknown> = {}, session = boss, channel: unknown = support, posted: unknown[] = []) => {
  const api = mockApi({
    [`GET ${M}/slack-channels`]: page([channel]),
    [`GET ${API}/logs/slack-messages`]: page(posted),
    [`GET ${API}/slack/summary`]: { total: 0, sent: 0, failed: 0, waiting: 0, by_origin: [] },
    [`GET ${API}/slack/workspace`]: workspace,
    ...more,
  });
  renderPage(<SlackWorkspace title="Slack workspace" />, { definition, session });
  return api;
};
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const dialog = () => within(screen.getByRole('dialog'));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('what the bot may do', () => {
  it('names the workspace and explains how to add what is missing', async () => {
    open();
    expect(await screen.findByText(/^Acme, as alerts\. Read /)).toBeInTheDocument();
    const missing = (await screen.findByText(/may not do everything yet/)).closest('[role="alert"]') as HTMLElement;
    expect(within(missing).getAllByRole('listitem').map((l) => l.textContent)).toEqual(['users:read: Do users:read']);
    expect(within(missing).getByRole('link', { name: 'api.slack.com/apps' })).toHaveAttribute('href', 'https://api.slack.com/apps');
    expect(screen.getByText(/more than 1,000 channels/)).toBeInTheDocument();
  });

  it('reads the channels again and says which were left out, or why it failed', async () => {
    const api = open({ [`GET ${API}/slack/workspace`]: { ...workspace, permissions: [may('chat:write', false, true)] }, [`POST ${API}/slack/workspace`]: { ...workspace, channels: 4, skipped: [] } });
    expect(await screen.findByText(/The bot cannot post yet/)).toBeInTheDocument();
    api.set(`GET ${API}/slack/workspace`, { ...workspace, permissions: [] });
    await press('Refresh from Slack');
    expect(await screen.findByText('4 channels read from Slack.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText(/The bot cannot post yet/)).not.toBeInTheDocument());
    api.set(`POST ${API}/slack/workspace`, { ...workspace, channels: 4, skipped: ['help'] });
    await press('Refresh from Slack');
    expect(await screen.findByText('Not listed, because another channel here has the name: help.')).toBeInTheDocument();
    api.set(`POST ${API}/slack/workspace`, { status: 400, body: { error: 'Slack refused the bot token.' } });
    api.set(`GET ${API}/slack/workspace`, { ...workspace, error: 'Slack refused the bot token.' });
    await press('Refresh from Slack');
    await waitFor(() => expect(screen.getAllByText('Slack refused the bot token.')).toHaveLength(2));
  });

  it('says when the workspace cannot be read', async () => {
    open({ [`GET ${API}/slack/workspace`]: { status: 500, body: { error: 'Not now.' } } });
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    expect(screen.getByText('The channels were not read from Slack yet.')).toBeInTheDocument();
  });
});

describe('managing channels', () => {
  it('creates one in Slack, checked first', async () => {
    const made = record({ name: 'ops', channelId: 'C02', people: 1, joined: true, active: true }, { id: 'c2' });
    const api = open({ [`POST ${API}/slack/channels`]: { status: 201, body: { record: made, note: null } } });
    await screen.findByRole('heading', { name: '#support' });
    await press('Create in Slack');
    await userEvent.type(dialog().getByLabelText(/Channel name/), 'two words');
    await userEvent.click(dialog().getByRole('button', { name: 'Create' }));
    expect(await dialog().findByText(/Slack channel names are lowercase/)).toBeInTheDocument();
    await userEvent.clear(dialog().getByLabelText(/Channel name/));
    await userEvent.type(dialog().getByLabelText(/Channel name/), '#Ops');
    await userEvent.type(dialog().getByLabelText('Topic'), 'Today');
    await userEvent.click(dialog().getByRole('switch', { name: 'Private channel' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Create' }));
    expect(await screen.findByRole('heading', { name: '#ops' })).toBeInTheDocument();
    expect(screen.getByText('1 person')).toBeInTheDocument();
    expect(api.to(`POST ${API}/slack/channels`)[0]?.body).toEqual({ name: 'ops', topic: 'Today', private: true });
    expect(screen.queryByRole('button', { name: 'Let the bot join' })).not.toBeInTheDocument();
    // What went wrong with a part of it is said; the channel is there all the same.
    api.set(`POST ${API}/slack/channels`, { record: null, note: 'The topic was not set.' });
    await press('Create in Slack');
    await userEvent.type(dialog().getByLabelText(/Channel name/), 'sales');
    await userEvent.click(dialog().getByRole('button', { name: 'Create' }));
    expect(await screen.findByText('The topic was not set.')).toBeInTheDocument();
    await closed();
  });

  it('renames, sets the topic and invites people', async () => {
    const answer = { record: support };
    const api = open({ [`POST ${at}/do/rename`]: answer, [`POST ${at}/do/topic`]: answer, [`POST ${at}/do/invite`]: { ...answer, invited: 2 } });
    expect(await screen.findByText('Topic: Tickets only')).toBeInTheDocument();
    expect(screen.getByText('3 people')).toBeInTheDocument();
    await press('Rename');
    await userEvent.type(dialog().getByLabelText(/Channel name/), '-eu');
    await userEvent.click(dialog().getByRole('button', { name: 'Rename' }));
    expect(await screen.findByText('Renamed in Slack.')).toBeInTheDocument();
    await closed();
    await press('Set topic');
    await userEvent.clear(dialog().getByLabelText('Topic'));
    await userEvent.click(dialog().getByRole('button', { name: 'Set' }));
    await closed();
    await press('Invite people');
    await userEvent.type(dialog().getByLabelText(/Email addresses/), 'asha');
    await userEvent.click(dialog().getByRole('button', { name: 'Invite' }));
    expect(await dialog().findByText('Enter email addresses with commas between them')).toBeInTheDocument();
    await userEvent.type(dialog().getByLabelText(/Email addresses/), '@acme.com, ravi@acme.com');
    await userEvent.click(dialog().getByRole('button', { name: 'Invite' }));
    await closed();
    expect(['rename', 'topic', 'invite'].map((a) => api.to(`POST ${at}/do/${a}`)[0]?.body)).toEqual([
      { name: 'support-eu' }, { topic: '' }, { emails: ['asha@acme.com', 'ravi@acme.com'] },
    ]);
    for (const name of ['Rename', 'Set topic', 'Invite people']) {
      await press(name);
      await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
      await closed();
    }
  });

  it('lets the bot join and archives only after a yes', async () => {
    const api = open({ [`POST ${at}/do/join`]: { status: 400, body: { error: 'Slack: the bot cannot join.' } }, [`POST ${at}/do/archive`]: { record: { ...support, values: { ...support.values, archived: true } } } });
    await userEvent.click(await screen.findByRole('button', { name: 'Let the bot join' }));
    expect(await screen.findByText('Slack: the bot cannot join.')).toBeInTheDocument();
    await press('Archive');
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();
    expect(api.to(`POST ${at}/do/archive`)).toHaveLength(0);
    const gone = record({ ...support.values, archived: true }, { id: 'c1' });
    api.set(`GET ${M}/slack-channels`, page([gone]));
    await press('Archive');
    await userEvent.click(dialog().getByRole('button', { name: 'Archive' }));
    expect(await screen.findByText('This channel is archived in Slack: nothing can be posted to it.')).toBeInTheDocument();
    await closed();
    expect(screen.queryByRole('button', { name: 'Post' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Archive' })).not.toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Channels' })).toHaveTextContent('Archived');
  });

  it('leaves managing, and private channels, to owners and admins', async () => {
    open({}, member, record({ ...support.values, private: true }, { id: 'c1' }));
    expect(await screen.findByRole('heading', { name: '#support' })).toBeInTheDocument();
    for (const name of ['Create in Slack', 'Rename', 'Archive', 'Said in Slack']) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
  });
});

describe('what was said', () => {
  it('reads the channel, older messages and a thread', async () => {
    const path = `GET ${at}/history`;
    const api = open({ [path]: { items: [line('1700000300.1', { replies: 2, files: ['a.pdf'], edited: true }), line('1700000200.1', { event: true, text: 'Asha joined' })], next: 'n2' } });
    await screen.findByRole('heading', { name: '#support' });
    await press('Said in Slack');
    const rows = async () => within(await screen.findByRole('list', { name: /Messages in Slack|Thread/ })).getAllByRole('listitem').map((l) => l.textContent);
    const first = await rows();
    expect(first[0]).toContain('Asha joined');
    expect(first[1]).toMatch(/Ravi.*edited.*Files: a\.pdf2 replies/);
    api.set(path, { items: [line('1700000100.1', { app: true, replies: 1 })], next: '' });
    await press('Older messages');
    await waitFor(async () => expect(await rows()).toHaveLength(3));
    expect((await rows())[0]).toContain('App');
    expect(api.to(path).at(-1)?.query.get('before')).toBe('n2');
    expect(screen.queryByRole('button', { name: 'Older messages' })).not.toBeInTheDocument();

    api.set(path, { items: [line('1700000300.1'), line('1700000301.1')], next: 'n3' });
    await press('2 replies');
    expect((await rows())[0]).toContain('Said 1700000300.1');
    expect(api.to(path).at(-1)?.query.get('thread')).toBe('1700000300.1');
    api.set(path, { status: 400, body: { error: 'Slack is busy.' } });
    await press('More replies');
    expect(await screen.findByText('Slack is busy.')).toBeInTheDocument();
    api.set(path, { items: [], next: '' });
    await press('Back to the channel');
    expect(await screen.findByText('Nothing was said in this channel yet.')).toBeInTheDocument();
    api.set(path, { status: 400, body: { error: 'The bot is not in that channel.' } });
    await press('Read again');
    expect(await screen.findByText('The bot is not in that channel.')).toBeInTheDocument();
    await press('Posted from here');
    expect(await screen.findByText('Nothing posted to this channel yet.')).toBeInTheDocument();
  });

  it('changes and deletes what one may change', async () => {
    const ts = '1700000300.1';
    const api = open({
      [`GET ${at}/history`]: { items: [line(ts, { mine: true, app: true })], next: '' },
      [`PUT ${at}/messages/${ts}`]: { record: null },
      [`DELETE ${at}/messages/${ts}`]: { status: 400, body: { error: 'Slack: that message is no longer there.' } },
    });
    await screen.findByRole('heading', { name: '#support' });
    await press('Said in Slack');
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    await userEvent.type(dialog().getByLabelText(/Message/), '!');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`PUT ${at}/messages/${ts}`)[0]?.body).toEqual({ text: `Said ${ts}!` });
    await press('Edit');
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();
    await press('Delete');
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await closed();
    expect(api.to(`DELETE ${at}/messages/${ts}`)).toHaveLength(0);
    await press('Delete');
    await userEvent.click(dialog().getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Slack: that message is no longer there.')).toBeInTheDocument();
    await closed();
    api.set(`DELETE ${at}/messages/${ts}`, { record: null });
    api.set(`GET ${at}/history`, { items: [], next: '' });
    await press('Delete');
    await userEvent.click(dialog().getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Nothing was said in this channel yet.')).toBeInTheDocument();
  });

  it('offers Edit for one’s own posts that Slack has', async () => {
    const sent = (id: string, values: object, createdBy: string) => record({ title: id, text: id, status: 'sent', reference: `C01/${id}.1`, ...values }, { id, createdBy });
    open({}, member, support, [
      sent('1', { editedAt: '2026-12-19T10:00:00Z' }, 'ravi@acme.com'),
      sent('2', {}, 'asha@acme.com'),
      sent('3', { status: 'deleted' }, 'ravi@acme.com'),
      sent('4', { reference: '' }, 'ravi@acme.com'),
    ]);
    const rows = await within(await screen.findByRole('list', { name: 'Messages' })).findAllByRole('listitem');
    expect(rows.map((r) => within(r).queryAllByRole('button').length)).toEqual([0, 0, 0, 2]);
    expect(rows[3]).toHaveTextContent('edited');
    expect(rows[1]).toHaveTextContent('Deleted in Slack');
  });
});
