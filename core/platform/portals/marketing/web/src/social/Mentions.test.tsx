import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import type { Account, Hashtag, Mention } from './api.ts';
import { account, AT, mention, plain, SOCIAL } from './fixtures.ts';
import { Mentions } from './Mentions.tsx';

vi.setConfig({ testTimeout: 40_000 });
const show = (tab = 'mentions') => renderPage(<Mentions title="Mentions" />, { definition, session: member, path: `/o/acme/mentions?selectedtab=${tab}` });
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const pick = async (label: string, option: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const down = { status: 500, body: { error: 'It is down' } };

describe('Mentions', () => {
  const M = `${API}/mentions`;
  const page = (mentions: Mention[], accounts: Account[] = [account()], total = mentions.length) => ({ mentions, total, pageSize: 24, accounts });
  it('filters, turns pages and marks one as done', async () => {
    const bare = mention({ id: 'n2', kind: 'mention', text: '', author: '', url: '', picture: '', likes: null, comments: null, done: true });
    const api = mockApi({ [`GET ${M}`]: page([mention(), bare], [account()], 50), [`POST ${M}/n1`]: mention(), [`POST ${M}/n2`]: mention() });
    show();
    expect(await screen.findByText('Love this place')).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    expect(screen.getByText('4 likes · 2 comments')).toBeInTheDocument();
    expect(screen.getByText('No words')).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Open the post' })).toHaveLength(1);
    await press('Mark done: asha');
    expect(await screen.findByText('Marked as done.')).toBeInTheDocument();
    expect(api.to(`POST ${M}/n1`)[0]?.body).toEqual({ done: true });
    await waitFor(() => expect(screen.getByRole('button', { name: /^Put back/ })).toBeEnabled());
    await press(/^Put back/);
    expect(await screen.findByText('Back on the list.')).toBeInTheDocument();
    await press('Go to page 2');
    await waitFor(() => expect(api.to(`GET ${M}`).at(-1)?.query.get('page')).toBe('2'));
    await pick('Kind', 'Named in words');
    await waitFor(() => expect(api.to(`GET ${M}`).at(-1)?.query.get('kind')).toBe('mention'));
    await pick('Show', 'Also those marked as done');
    await waitFor(() => expect(api.to(`GET ${M}`).at(-1)?.query.get('all')).toBe('true'));
    expect(api.to(`GET ${M}`).at(-1)?.query.get('page')).toBe('1');
  });

  it('says when no account looks for them, and when it did not load', async () => {
    const api = mockApi({ [`GET ${M}`]: down });
    show();
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${M}`, page([], [plain]));
    await press('Try again');
    expect(await screen.findByText(/^No account looks for mentions yet/)).toBeInTheDocument();
    expect(screen.getByText('Nothing new. Mentions arrive by themselves.')).toBeInTheDocument();
  });
});

describe('Hashtags', () => {
  const H = `${API}/hashtags`;
  const tag = (more: Partial<Hashtag> = {}): Hashtag => ({ id: 'h1', tag: 'coffee', connection: 'k1', state: 'ready', error: '', asked: AT, posts: [mention({ author: '' }), mention({ author: '', url: '' })], ...more });
  it('looks one up with the chosen account and shows its posts', async () => {
    const api = mockApi({
      [`GET ${SOCIAL}/accounts`]: { accounts: [account(), account({ connection: 'k3', name: 'Second' }), plain], canManage: false }, [`POST ${H}`]: tag(),
      [`GET ${H}`]: { hashtags: [tag(), tag({ id: 'h2', tag: 'tea', state: 'asking', posts: [] }), tag({ id: 'h3', tag: 'milk', state: 'failed', error: 'Nobody uses it', posts: [] }), tag({ id: 'h4', tag: 'cake', posts: [] })] },
    });
    show('hashtags');
    expect(await screen.findByRole('region', { name: '#coffee' })).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Open the post' })).toHaveLength(1);
    expect(screen.getByText('Nobody uses it')).toBeInTheDocument();
    expect(screen.getByText('No posts were found.')).toBeInTheDocument();
    await press('Look up');
    expect(await screen.findByText('Write a hashtag')).toBeInTheDocument();
    const box = screen.getByRole('textbox', { name: /^Hashtag/ });
    await userEvent.type(box, 'two words');
    await press('Look up');
    expect(await screen.findByText('Write one hashtag, without spaces or signs')).toBeInTheDocument();
    await userEvent.clear(box);
    await userEvent.type(box, '#brunch');
    await pick('With account', 'Second');
    await press('Look up');
    await waitFor(() => expect(api.to(`POST ${H}`)[0]?.body).toEqual({ tag: 'brunch', account: 'k3' }));
    await waitFor(() => expect(box).toHaveValue(''));
  });

  it('says what it needs, and when it did not load', async () => {
    const api = mockApi({ [`GET ${SOCIAL}/accounts`]: { accounts: [plain], canManage: false }, [`GET ${H}`]: down });
    show('hashtags');
    expect(await screen.findByText(/^Looking up hashtags needs a Facebook connection/)).toBeInTheDocument();
    expect(await screen.findByText('It is down')).toBeInTheDocument();
    api.set(`GET ${H}`, { hashtags: [] });
    await press('Try again');
    expect(await screen.findByText(/^No hashtags yet/)).toBeInTheDocument();
  });
});
