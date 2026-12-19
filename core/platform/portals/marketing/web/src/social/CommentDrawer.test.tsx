/** The inbox together with the networks and AI: what was read, the answer in private, and one comment opened. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { Inbox } from '../Inbox.tsx';
import { action, AT } from './fixtures.ts';

vi.setConfig({ testTimeout: 40_000 });
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const counts = { [`GET ${API}/inbox/summary`]: { open: 1, flagged: 0, unassigned: 1, mine: 0 } };
const lead = record({ message: 'Price for 20 people?', author: 'Asha', network: 'instagram', status: 'open', urgency: 'high', lead: true, suggestion: 'From 900 a head.', deliveryError: 'The comment is gone' }, { id: 'i1' });
const plain = record({ message: 'Nice', network: 'x', status: 'open', authorHandle: 'ravi', visibility: 'hidden', delivery: 'sending' }, { id: 'i2' });
const show = (session = owner) => renderPage(<Inbox title="Social inbox" />, { definition, session });
const press = async (name: string) => userEvent.click(await screen.findByRole('button', { name }));
const open = async (who: string) => userEvent.click(await screen.findByRole('button', { name: `More about the comment of ${who}` }));
const gone = (text: string | RegExp) => waitFor(() => expect(screen.queryByText(text)).toBeNull());

describe('What AI read', () => {
  it('shows it, answers with its suggestion in private and has new ones read', async () => {
    const api = mockApi({ ...counts, [`GET ${API}/m/inbox`]: page([lead, plain]), [`POST ${API}/inbox/read`]: { read: 1 }, [`POST ${API}/inbox/i1/reply`]: { item: lead } });
    show();
    expect(await screen.findByText('Urgent')).toBeInTheDocument();
    expect(screen.getByText('The comment is gone')).toBeInTheDocument();
    expect(screen.getByText('Hidden at the network')).toBeInTheDocument();
    expect(screen.getByText('The reply is on its way to the network.')).toBeInTheDocument();
    await press('Read with AI');
    expect(await screen.findByText('AI read 1 comment.')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Read new ones with AI' })).toBeEnabled());
    await press('Read new ones with AI');
    await waitFor(() => expect(api.to(`POST ${API}/inbox/read`).map((c) => c.body)).toEqual([{ ids: ['i2'] }, { ids: [] }]));
    await userEvent.click(screen.getByRole('tab', { name: 'Leads' }));
    expect(screen.queryByText('Nice')).toBeNull();
    await press('Use this');
    const dialog = within(screen.getByRole('dialog'));
    expect(dialog.getByLabelText('Your reply')).toHaveValue('From 900 a head.');
    await userEvent.click(dialog.getByRole('switch', { name: 'Send it as a direct message, only to them' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Send reply' }));
    await waitFor(() => expect(api.to(`POST ${API}/inbox/i1/reply`)[0]?.body).toEqual({ text: 'From 900 a head.', private: true }));
  });
});

describe('One comment', () => {
  const post = { id: 'p1', text: 'Winter menu', url: 'https://x.y/p1', picture: 'https://cdn.x/p1.png', at: AT, likes: 10, comments: 1, shares: null, views: null };
  const can = { reply: true, hide: true, remove: true, private: true };
  it('is hidden, shown again and deleted at the network', async () => {
    const info = {
      connected: true, text: 'Price for 20 people? And when?', account: 'Acme Café', decided: 'No rule fits.', post, can,
      actions: [action({ state: 'sent', sent: AT }), action({ id: 'a2', kind: 'hide', state: 'sending', text: '' }), action({ id: 'a3', state: 'failed', error: 'Not allowed' })],
    };
    const api = mockApi({
      ...counts, [`GET ${API}/m/inbox`]: page([lead, plain]), [`GET ${API}/inbox/i1/social`]: info,
      [`GET ${API}/inbox/i2/social`]: { ...info, text: '', decided: 'answer', post: { ...post, text: '', url: '', picture: '', likes: null, comments: null }, actions: [] },
      [`POST ${API}/inbox/i1/moderate`]: { item: lead }, [`POST ${API}/inbox/i2/moderate`]: { item: plain },
    });
    show();
    await open('Asha');
    expect(await screen.findByText('Price for 20 people? And when?')).toBeInTheDocument();
    expect(screen.getByText('No rule fits.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the post' })).toHaveAttribute('href', 'https://x.y/p1');
    expect(screen.getByText('Not allowed')).toBeInTheDocument();
    expect(screen.getByText(/10 likes · 1 comments$/)).toBeInTheDocument();
    expect(document.querySelector('img[src="https://cdn.x/p1.png"]')).toBeInTheDocument();
    await press('Hide at the network');
    await userEvent.click(await screen.findByRole('button', { name: 'Hide' }));
    expect(await screen.findByText('Sent to the network.')).toBeInTheDocument();
    await gone('Hide this comment?');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Delete at the network' })).toBeEnabled());
    await press('Delete at the network');
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`POST ${API}/inbox/i1/moderate`).map((c) => c.body)).toEqual([{ action: 'hide' }, { action: 'delete' }]));
    await gone('Delete this comment at the network?');
    await press('Close');
    await gone('No rule fits.');
    await open('ravi');
    expect(await screen.findByText('A post without words')).toBeInTheDocument();
    expect(screen.getByText('Nothing yet.')).toBeInTheDocument();
    expect(screen.queryByText('answer')).toBeNull();
    await press('Show again');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await gone('Everybody sees it under your post.');
    expect(api.to(`POST ${API}/inbox/i2/moderate`)).toHaveLength(0);
    await press('Show again');
    await userEvent.click(await screen.findByRole('button', { name: 'Show' }));
    await waitFor(() => expect(api.to(`POST ${API}/inbox/i2/moderate`)[0]?.body).toEqual({ action: 'unhide' }));
  });

  it('has nothing to send when it was written down by hand, is gone, or for a member', async () => {
    const rude = record({ message: 'Rude', network: 'x', status: 'done', visibility: 'deleted' }, { id: 'i3' });
    const api = mockApi({
      ...counts, [`GET ${API}/m/inbox`]: page([lead, rude]), [`GET ${API}/inbox/i1/social`]: { status: 500, body: { error: 'It is down' } },
      [`GET ${API}/inbox/i3/social`]: { connected: true, text: 'Very rude', post: null, can, actions: [] },
    });
    show(member);
    await open('Asha');
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${API}/inbox/i1/social`, { connected: false, actions: [] });
    await press('Try again');
    expect(await screen.findByText(/^Somebody wrote this down by hand/)).toBeInTheDocument();
    await press('Close');
    await gone(/^Somebody wrote this down by hand/);
    api.set(`GET ${API}/inbox/i1/social`, { connected: true, text: 'Price?', can: { ...can, hide: false }, actions: [] });
    await open('Asha');
    expect(await screen.findByText('Price?')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete at the network' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Hide at the network' })).toBeNull();
    await press('Close');
    await gone('Price?');
    await userEvent.click(screen.getByRole('tab', { name: 'All' }));
    await open('someone');
    expect(await screen.findByText('Very rude')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Hide at the network' })).toBeNull();
  });
});
