import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, M, member, page } from './fixtures.ts';
import { channelTarget, SlackWorkspace, titleOf } from './SlackWorkspace.tsx';

const support = record({ name: 'support', purpose: 'New tickets', active: true }, { id: 'c1' });
const ops = record({ name: 'ops', channelId: 'C0OPS', private: true, active: true }, { id: 'c2' });
const posted = record({ title: 'Ticket 42', channel: '#support', text: 'Ticket 42 is waiting', status: 'sent', permalink: 'https://acme.slack.com/archives/C1/p1', sentAt: '2026-12-11T10:00:00Z' }, { id: 's1' });
const refused = record({ title: 'Hello', channel: '#support', text: 'Hello', status: 'failed', error: 'Slack: the bot is not in that channel; invite it with /invite first.' }, { id: 's2' });
const summary = { total: 2, sent: 1, failed: 1, waiting: 0, by_origin: [{ key: 'support', count: 2 }] };
const routes = (channels: unknown[] = [support, ops]) => ({
  [`GET ${M}/slack-channels`]: page(channels),
  [`GET ${API}/logs/slack-messages`]: page([refused, posted]),
  [`GET ${API}/slack/summary`]: summary,
  [`GET ${API}/slack/workspace`]: { team: '', bot: '', permissions: [], readAt: null, error: '', more: false },
});
const open = () => renderPage(<SlackWorkspace title="Slack workspace" />, { definition, session: member });

describe('Slack workspace', () => {
  it("opens on the first channel with its conversation, oldest first, and Slack's answers", async () => {
    const api = mockApi(routes());
    open();
    const messages = await screen.findByRole('list', { name: 'Messages' });
    const items = await within(messages).findAllByRole('listitem');
    expect(items[0]).toHaveTextContent('Ticket 42 is waiting');
    expect(items[1]).toHaveTextContent('invite it with /invite first');
    expect(within(messages).getByRole('link', { name: 'Open in Slack' })).toHaveAttribute('href', 'https://acme.slack.com/archives/C1/p1');
    expect(api.to(`GET ${API}/logs/slack-messages`)[0]?.query.get('eq.channel')).toBe('#support');
    expect(screen.getByText('Posted')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('list', { name: 'Channels' })).getByText('#ops'));
    await waitFor(() => expect(api.to(`GET ${API}/logs/slack-messages`).at(-1)?.query.get('eq.channel')).toBe('C0OPS'));
  });

  it('queues a message for Integrations to post', async () => {
    const api = mockApi({ ...routes(), [`POST ${M}/slack-messages`]: record({ status: 'queued' }, { id: 's3' }) });
    open();
    await screen.findByRole('list', { name: 'Messages' });
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByText('Write a message')).toBeInTheDocument();
    expect(api.to(`POST ${M}/slack-messages`)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText('Message #support'), 'Deploy finished');
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    await waitFor(() => expect(api.to(`POST ${M}/slack-messages`)).toHaveLength(1));
    expect(api.to(`POST ${M}/slack-messages`)[0]?.body).toEqual({
      values: { title: 'Deploy finished', channel: '#support', text: 'Deploy finished', origin: 'manual', status: 'queued' },
    });
    await waitFor(() => expect(screen.getByLabelText('Message #support')).toHaveValue(''));
  });

  it('posts under another name with a layout, and answers in a thread', async () => {
    const seen = record({ name: 'team', channelId: 'C9', active: true }, { id: 'c9' });
    const line = { ts: '1700000000.1', who: 'Ravi', app: false, mine: false, text: 'Who is on call?', replies: 0, edited: false, files: [], event: false };
    const api = mockApi({ ...routes([seen]), [`POST ${M}/slack-messages`]: record({ status: 'queued' }, { id: 's3' }), [`GET ${API}/slack/channels/c9/history`]: { items: [line], next: '' } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Name, picture and layout' }));
    fireEvent.change(screen.getByLabelText('Message #team'), { target: { value: 'Released' } });
    fireEvent.change(screen.getByLabelText('Posted as'), { target: { value: 'Deploys' } });
    fireEvent.change(screen.getByLabelText('Picture'), { target: { value: 'rocket' } });
    const layout = screen.getByLabelText('Layout', { selector: 'textarea' });
    for (const bad of ['{', 'null', '{"blocks":[]}']) {
      fireEvent.change(layout, { target: { value: bad } });
      await userEvent.click(screen.getByRole('button', { name: 'Post' }));
      expect(await screen.findByText(/^Not a layout of Slack/)).toBeInTheDocument();
    }
    expect(screen.getByText('An emoji such as :bell:, or an https address')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Picture'), { target: { value: ':rocket:' } });
    fireEvent.change(layout, { target: { value: '[{"type":"divider"}]' } });
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    await waitFor(() => expect(api.to(`POST ${M}/slack-messages`)).toHaveLength(1));
    expect(api.to(`POST ${M}/slack-messages`)[0]?.body).toMatchObject({ values: { text: 'Released', senderName: 'Deploys', senderIcon: ':rocket:', layout: '[{"type":"divider"}]' } });
    await waitFor(() => expect(screen.getByLabelText('Message #team')).toHaveValue(''));
    expect(screen.getByLabelText('Posted as')).toHaveValue('Deploys');

    await userEvent.click(screen.getByRole('button', { name: 'Said in Slack' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Reply' }));
    await userEvent.type(screen.getByLabelText('Answer in the thread'), 'Me');
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByText(/^Your answer is on its way/)).toBeInTheDocument();
    expect(api.to(`POST ${M}/slack-messages`)[1]?.body).toMatchObject({ values: { channel: 'C9', text: 'Me', thread: '1700000000.1' } });
  });

  it('adds a channel, checking its name', async () => {
    const made = record({ name: 'alerts', active: true }, { id: 'c3' });
    const api = mockApi({ ...routes([]), [`POST ${M}/slack-channels`]: made });
    open();
    expect(await screen.findByText('No channels yet. Refresh from Slack, or add the channels the bot has been invited to.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add channel' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Channel name/), '#Big Alerts');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    expect(await within(dialog).findByText('Slack channel names are lowercase letters, digits, - and _ (at most 80)')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText(/Channel name/));
    await userEvent.type(within(dialog).getByLabelText(/Channel name/), 'Alerts');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M}/slack-channels`)[0]?.body).toEqual({ values: { name: 'alerts', channelId: '', purpose: '', private: false, active: true } });
    expect(await screen.findByRole('heading', { name: '#alerts' })).toBeInTheDocument();
  });

  it('adds a private channel with its ID and purpose next to the others', async () => {
    const made = record({ name: 'alerts', channelId: 'C0AL', purpose: 'Pager', private: true, active: true }, { id: 'c3' });
    const api = mockApi({ ...routes(), [`POST ${M}/slack-channels`]: made });
    open();
    await screen.findByRole('list', { name: 'Messages' });
    await userEvent.click(screen.getByRole('button', { name: 'Add channel' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Channel name/), 'alerts');
    await userEvent.type(within(dialog).getByLabelText(/Channel ID/), 'C0AL');
    await userEvent.type(within(dialog).getByLabelText('Purpose'), 'Pager');
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Private channel' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M}/slack-channels`)[0]?.body).toEqual({ values: { name: 'alerts', channelId: 'C0AL', purpose: 'Pager', private: true, active: true } });
    const channels = screen.getByRole('list', { name: 'Channels' });
    expect(within(channels).getAllByRole('button').map((b) => b.textContent)).toEqual(['#supportNew tickets', '#opsPrivate', '#alertsPrivate · Pager']);
    expect(await screen.findByRole('heading', { name: '#alerts' })).toBeInTheDocument();
  });

  it('warns about a switched-off channel with nothing posted, and says when a post fails', async () => {
    const old = record({ name: 'old', active: false }, { id: 'c4' });
    mockApi({
      ...routes([old]),
      [`GET ${API}/logs/slack-messages`]: page([]),
      [`GET ${API}/slack/summary`]: { ...summary, failed: 0 },
      [`POST ${M}/slack-messages`]: { status: 403, body: { error: 'Only members can post.' } },
    });
    open();
    expect(await screen.findByText('This channel is switched off: alerts do not go to it.')).toBeInTheDocument();
    expect(await screen.findByText('Nothing posted to this channel yet.')).toBeInTheDocument();
    expect(screen.queryByText('Usually the bot is not in the channel')).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Message #old'), 'Hello');
    await userEvent.click(screen.getByRole('button', { name: 'Post' }));
    expect(await screen.findByText('Only members can post.')).toBeInTheDocument();
    expect(screen.getByLabelText('Message #old')).toHaveValue('Hello');
  });

  it('shows failed channels and a failed conversation', async () => {
    const api = mockApi({ ...routes(), [`GET ${API}/logs/slack-messages`]: { status: 500, body: { error: 'The messages could not be read.' } } });
    const view = open();
    expect(await screen.findByText('The messages could not be read.')).toBeInTheDocument();
    view.unmount();
    api.set(`GET ${M}/slack-channels`, { status: 500, body: { error: 'The channels could not be read.' } });
    open();
    expect(await screen.findByText('The channels could not be read.')).toBeInTheDocument();
  });

  it('closes the new-channel form on Cancel without adding anything', async () => {
    const api = mockApi(routes());
    open();
    await screen.findByRole('list', { name: 'Messages' });
    await userEvent.click(screen.getByRole('button', { name: 'Add channel' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${M}/slack-channels`)).toHaveLength(0);
  });

  it('names a channel by its ID when known and titles a message by its first line', () => {
    expect(channelTarget(ops)).toBe('C0OPS');
    expect(channelTarget(support)).toBe('#support');
    expect(titleOf('First line\nsecond')).toBe('First line');
    expect(titleOf('x'.repeat(70))).toHaveLength(60);
  });
});
