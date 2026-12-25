import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { LearnItem, LearnLibrary, Progress, WatchAnswer } from './api.ts';
import { agent, API, definition } from './fixtures.ts';
import { Learn } from './Learn.tsx';

const LIST = `GET ${API}/learn`;
const ONE = (id: string) => `GET ${API}/learn/${id}`;
const SAVE = (id: string) => `PUT ${API}/learn/${id}/progress`;
const AGAIN = (id: string) => `DELETE ${API}/learn/${id}/progress`;

const progress = (over: Partial<Progress> = {}): Progress => ({ positionSec: 0, resumeSec: 0, percent: 0, done: false, updatedAt: '2026-12-10T10:00:00Z', ...over });
const item = (id: string, over: Partial<LearnItem> = {}): LearnItem => ({
  id, title: `Video ${id}`, description: null, topic: 'tp1', topicLabel: null, area: '', areaLabel: null, language: 'en', languageLabel: 'English',
  durationSec: 125, audience: 'everyone', playlist: null, playlistTitle: null, position: null, thumbnail: null, vertical: null, chapters: 0, progress: null, ...over,
});
const library = (over: Partial<LearnLibrary> = {}): LearnLibrary => ({
  items: [item('a')], total: 1, page: 1, pageSize: 12, continue: [], next: [],
  facets: { topics: [{ value: 'tp1', label: 'Basics', count: 1 }], areas: [{ value: 'support', label: 'Support', count: 1 }], languages: [{ value: 'en', label: 'English', count: 1 }], playlists: [{ value: 'p1', label: 'Start here', count: 1, done: 0 }] },
  stats: { total: 1, done: 0, started: 0 }, ...over,
});
const watch = (id: string, over: Partial<WatchAnswer> = {}): WatchAnswer => ({
  item: item(id), videoUrl: `${API}/learn/${id}/video`, audioVersions: [], subtitles: [], chapters: [], progress: null, playlist: null, next: [], ...over,
});
const render = (path = '/o/acme') => renderPage(<Learn title="Learning console" />, { definition, session: agent, path });

type Media = HTMLMediaElement & { now?: number; stopped?: boolean };
beforeEach(() => {
  Object.defineProperties(HTMLMediaElement.prototype, {
    currentTime: { configurable: true, get(this: Media) { return this.now ?? 0; }, set(this: Media, at: number) { this.now = at; } },
    paused: { configurable: true, get(this: Media) { return this.stopped ?? true; } },
    play: { configurable: true, value: vi.fn(async () => undefined) },
    pause: { configurable: true, value: vi.fn() },
  });
});
afterEach(() => vi.restoreAllMocks());

describe('Learn', () => {
  it('shows the videos with how far the person got, and what to go on with', async () => {
    const half = item('b', { title: 'Tickets', topicLabel: 'Basics', areaLabel: 'Support', playlistTitle: 'Start here', position: 2, thumbnail: 'f1', progress: progress({ positionSec: 60, percent: 48 }) });
    const done = item('c', { title: 'Replies', durationSec: 0, progress: progress({ done: true, percent: 100 }) });
    mockApi({
      [LIST]: library({
        items: [half, done, item('a', { title: 'Sign in' })], total: 3, continue: [half], next: [item('a', { title: 'Sign in' })],
        stats: { total: 3, done: 1, started: 1 },
      }),
    });
    render();
    expect(await screen.findByText('1 of 3 finished')).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Continue watching' })).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Watch next' })).toBeInTheDocument();
    const all = within(screen.getByRole('list', { name: 'Videos' }));
    expect(all.getByText('Start here · 2')).toBeInTheDocument();
    expect(all.getAllByText('2:05').length).toBeGreaterThan(0);
    expect(all.getByText('No length')).toBeInTheDocument();
    expect(all.getByText('Finished')).toBeInTheDocument();
    expect(all.getByRole('progressbar', { name: 'Tickets: 48% watched' })).toBeInTheDocument();
    expect(all.getByRole('button', { name: /^Watch Tickets/ }).querySelector('img')).toHaveAttribute('src', expect.stringContaining('f1'));
    expect(screen.queryByRole('button', { name: 'Clear filters' })).not.toBeInTheDocument();
  });

  it('still shows the filters while the choices are not known', async () => {
    mockApi({ [LIST]: library({ facets: undefined as unknown as LearnLibrary['facets'] }) });
    render();
    expect((await screen.findAllByText('Topic')).length).toBeGreaterThan(0);
  });

  it('says so when there is nothing for the person yet', async () => {
    mockApi({ [LIST]: library({ items: [], total: 0, stats: { total: 0, done: 0, started: 0 } }) });
    render();
    expect(await screen.findByText('There are no videos for you yet.')).toBeInTheDocument();
    expect(screen.getByText('0 of 0 finished')).toBeInTheDocument();
    expect(screen.queryByText('Continue watching')).not.toBeInTheDocument();
  });

  it('shows what went wrong and tries again', async () => {
    const api = mockApi({ [LIST]: { status: 500, body: { error: 'The library is not there.' } } });
    render();
    expect(await screen.findByText('The library is not there.')).toBeInTheDocument();
    api.set(LIST, library());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Video a')).toBeInTheDocument();
  });

  it('narrows by words and by each filter, and clears them', async () => {
    const api = mockApi({ [LIST]: library() });
    render();
    await screen.findByText('Video a');
    const last = () => api.to(LIST).at(-1)!.query;
    await userEvent.type(screen.getByLabelText('Search'), 'bill');
    await waitFor(() => expect(last().get('q')).toBe('bill'));
    for (const [label, option, key, value] of [
      ['Topic', 'Basics (1)', 'topic', 'tp1'], ['Area', 'Support (1)', 'area', 'support'], ['Playlist', 'Start here (1)', 'playlist', 'p1'],
      ['Language', 'English (1)', 'language', 'en'], ['Show', 'Started', 'show', 'started'],
    ] as const) {
      await userEvent.click(screen.getByLabelText(label));
      await userEvent.click(await screen.findByRole('option', { name: option }));
      await waitFor(() => expect(last().get(key)).toBe(value));
    }
    api.set(LIST, library({ items: [], total: 0 }));
    await userEvent.type(screen.getByLabelText('Search'), 's');
    expect(await screen.findByText('No video matches. Change or clear the filters.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    await waitFor(() => expect(last().get('q')).toBeNull());
    expect(screen.queryByRole('button', { name: 'Clear filters' })).not.toBeInTheDocument();
  }, 30000);

  it('goes to the other pages of a long library', async () => {
    const api = mockApi({ [LIST]: library({ total: 30, pageSize: 12 }) });
    render();
    await userEvent.click(await screen.findByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(LIST).at(-1)!.query.get('page')).toBe('2'));
  });

  it('plays a video from where the person stopped and keeps their place', async () => {
    const api = mockApi({
      [LIST]: library(),
      [ONE('a')]: watch('a', { progress: progress({ positionSec: 30, resumeSec: 30, percent: 25 }), item: item('a', { description: 'Open the app first.', thumbnail: 'f1' }), subtitles: [{ language: 'hi', url: `${API}/learn/a/subtitles/hi` }] }),
      [SAVE('a')]: { progress: progress({ positionSec: 41, percent: 33 }) },
    });
    render('/o/acme?watch=a');
    const dialog = await screen.findByRole('dialog', { name: 'Video a' });
    expect(within(dialog).getByText('Open the app first.')).toBeInTheDocument();
    expect(within(dialog).getByText('25% watched.')).toBeInTheDocument();
    const video = within(dialog).getByLabelText<HTMLVideoElement>('Video: Video a');
    fireEvent.loadedMetadata(video);
    expect(video.currentTime).toBe(30);
    Object.assign(video, { now: 41.2 });
    fireEvent.timeUpdate(video);
    await waitFor(() => expect(api.to(SAVE('a'))[0]?.body).toEqual({ positionSec: 41 }));
    expect(await within(dialog).findByText('33% watched.')).toBeInTheDocument();
    // Closing goes back to the library, which is read again.
    const before = api.to(LIST).length;
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(LIST).length).toBeGreaterThan(before));
  });

  it('marks a video finished or not, and starts it again from the beginning', async () => {
    const api = mockApi({
      [LIST]: library(),
      [ONE('a')]: watch('a', { progress: progress({ positionSec: 30, resumeSec: 30, percent: 25 }) }),
      [SAVE('a')]: { progress: progress({ done: true, percent: 100 }) },
      [AGAIN('a')]: { status: 204 },
    });
    render('/o/acme?watch=a');
    const dialog = await screen.findByRole('dialog', { name: 'Video a' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark as finished' }));
    expect(await within(dialog).findByText('You finished this video.')).toBeInTheDocument();
    expect(api.to(SAVE('a'))[0]?.body).toEqual({ done: true });
    api.set(SAVE('a'), { progress: progress({ percent: 0 }) });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark as not finished' }));
    expect(await within(dialog).findByText('Not started.')).toBeInTheDocument();
    expect(api.to(SAVE('a'))[1]?.body).toEqual({ done: false });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start again' }));
    await waitFor(() => expect(api.to(AGAIN('a'))).toHaveLength(1));
    expect(within(dialog).queryByRole('button', { name: 'Start again' })).not.toBeInTheDocument();
    fireEvent.loadedMetadata(within(dialog).getByLabelText<HTMLVideoElement>('Video: Video a'));
    expect(within(dialog).getByLabelText<HTMLVideoElement>('Video: Video a').currentTime).toBe(0);
  });

  it('shows what the server refuses when the place or the start cannot be kept', async () => {
    mockApi({
      [LIST]: library(),
      [ONE('a')]: watch('a', { progress: progress({ percent: 10, positionSec: 10 }) }),
      [SAVE('a')]: { status: 422, body: { error: 'Use the second you are at' } },
      [AGAIN('a')]: { status: 500, body: { error: 'Could not start again' } },
    });
    render('/o/acme?watch=a');
    const dialog = await screen.findByRole('dialog', { name: 'Video a' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark as finished' }));
    expect(await within(dialog).findByText('Use the second you are at')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Start again' }));
    expect(await within(dialog).findByText('Could not start again')).toBeInTheDocument();
  });

  it('leads through a playlist, to the video before and after, and suggests what to watch next', async () => {
    const list = {
      id: 'p1', title: 'Start here', previous: 'a', next: 'c',
      items: [
        { id: 'a', title: 'Sign in', durationSec: 60, done: true, current: false },
        { id: 'b', title: 'Tickets', durationSec: 0, done: false, current: true },
        { id: 'c', title: 'Replies', durationSec: 90, done: false, current: false },
      ],
    };
    mockApi({
      [LIST]: library(),
      [ONE('b')]: watch('b', { playlist: list, next: [item('c'), item('d', { title: 'Billing', durationSec: 30 })], item: item('b', { title: 'Tickets' }) }),
      [ONE('d')]: watch('d', { item: item('d', { title: 'Billing' }) }),
    });
    render('/o/acme?watch=b');
    const dialog = await screen.findByRole('dialog', { name: 'Tickets' });
    const nav = within(within(dialog).getByRole('navigation', { name: 'Playlist: Start here' }));
    expect(nav.getByText('1. Sign in')).toBeInTheDocument();
    expect(nav.getByText('1:00 · Finished')).toBeInTheDocument();
    expect(nav.getByText('No length')).toBeInTheDocument();
    // Videos of the playlist are not offered again as what to watch next.
    const more = within(within(dialog).getByRole('navigation', { name: 'Watch next' }));
    expect(more.queryByText('Video c')).not.toBeInTheDocument();
    await userEvent.click(more.getByText('Billing'));
    expect(await screen.findByRole('dialog', { name: 'Billing' })).toBeInTheDocument();
  });

  it('moves along a playlist with the buttons and its list', async () => {
    const list = {
      id: 'p1', title: 'Start here', previous: 'a', next: 'c',
      items: [{ id: 'a', title: 'Sign in', durationSec: 60, done: false, current: false }, { id: 'b', title: 'Tickets', durationSec: 60, done: false, current: true }],
    };
    mockApi({
      [LIST]: library(),
      [ONE('b')]: watch('b', { playlist: list, item: item('b', { title: 'Tickets' }) }),
      [ONE('a')]: watch('a', { item: item('a', { title: 'Sign in' }) }),
      [ONE('c')]: watch('c', { item: item('c', { title: 'Replies' }) }),
    });
    render('/o/acme?watch=b');
    let dialog = await screen.findByRole('dialog', { name: 'Tickets' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Next video' }));
    dialog = await screen.findByRole('dialog', { name: 'Replies' });
    expect(within(dialog).queryByRole('button', { name: 'Next video' })).not.toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: 'Previous video' })).not.toBeInTheDocument();
  });

  it('goes back to the video before and opens one from the list', async () => {
    const list = {
      id: 'p1', title: 'Start here', previous: 'a', next: null,
      items: [{ id: 'a', title: 'Sign in', durationSec: 60, done: false, current: false }, { id: 'b', title: 'Tickets', durationSec: 60, done: false, current: true }],
    };
    mockApi({
      [LIST]: library(),
      [ONE('b')]: watch('b', { playlist: list, item: item('b', { title: 'Tickets' }) }),
      [ONE('a')]: watch('a', { playlist: { ...list, previous: null, next: 'b', items: list.items.map((i) => ({ ...i, current: i.id === 'a' })) }, item: item('a', { title: 'Sign in' }) }),
    });
    render('/o/acme?watch=b');
    const dialog = await screen.findByRole('dialog', { name: 'Tickets' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Previous video' }));
    expect(await screen.findByRole('dialog', { name: 'Sign in' })).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Sign in' })).getByRole('button', { name: /2\. Tickets/ }));
    expect(await screen.findByRole('dialog', { name: 'Tickets' })).toBeInTheDocument();
  });

  it('opens a video from a card, and says when it has no file or cannot be read', async () => {
    const api = mockApi({
      [LIST]: library({ items: [item('a'), item('x')], total: 2 }),
      [ONE('a')]: watch('a', { videoUrl: null }),
      [ONE('x')]: { status: 404, body: { error: 'This video is not here any more.' } },
    });
    render();
    await userEvent.click(await screen.findByRole('button', { name: /^Watch Video a/ }));
    expect(await screen.findByText('This video has no file to play.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /^Watch Video x/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Video' });
    expect(await within(dialog).findByText('This video is not here any more.')).toBeInTheDocument();
    api.set(ONE('x'), watch('x'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('dialog', { name: 'Video x' })).toBeInTheDocument();
  });

  it('waits for the video to load', async () => {
    mockApi({ [LIST]: library(), [ONE('a')]: () => new Promise(() => undefined) });
    render('/o/acme?watch=a');
    expect(await screen.findByRole('dialog', { name: 'Video' })).toBeInTheDocument();
    expect(within(screen.getByRole('dialog')).getByRole('progressbar')).toBeInTheDocument();
  });
});
