import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LearningFeed, minutes, visitorKey, type Item } from './LearningFeed.tsx';

const BASE = '/api/public/o/acme/support';
const LIST = `GET ${BASE}/learnings`;
const AT = `${BASE}/learnings/v1`;
const rules = { comments: true, share: true, save: true, rating: true };
const item = (over: Partial<Item> = {}): Item => ({
  id: 'v1', title: 'Getting started', description: 'A short tour.', topic: 't1', topicLabel: 'Basics', language: 'en', durationSec: 95,
  videoUrl: `${AT}/video`, thumbnail: `${AT}/thumbnail`, vertical: false, subtitles: ['en'], languageLabel: 'English', audioVersions: [], chapters: [], progress: null,
  views: 3, likes: 2, comments: 1, helpful: 1, notHelpful: 0, liked: false, saved: false, rating: null, ...over,
});
const feed = (items: Item[], over: object = {}) => ({ items, total: items.length, hasMore: false, topics: [{ value: 't1', label: 'Basics' }], rules, ...over });

beforeEach(() => {
  localStorage.clear();
  Object.defineProperty(navigator, 'clipboard', { value: { writeText: vi.fn(async () => undefined) }, configurable: true });
});
afterEach(() => window.history.replaceState(null, '', '/'));

describe('The learning videos', () => {
  it('keeps one random key for this browser and tells lengths in words', () => {
    const key = visitorKey();
    expect(key).toMatch(/^[0-9a-f]{32}$/);
    expect(visitorKey()).toBe(key);
    expect(minutes(40)).toBe('40 s');
    expect(minutes(120)).toBe('2 min');
    expect(minutes(95)).toBe('1 min 35 s');
  });

  it('lists the videos and narrows them by words, topic and saved', async () => {
    const api = mockApi({ [LIST]: feed([item()]) });
    render(<LearningFeed base={BASE} />);
    expect(await screen.findByRole('article', { name: 'Getting started' })).toBeInTheDocument();
    expect(screen.getByText('Basics · 1 min 35 s')).toBeInTheDocument();
    expect(screen.getByText('A short tour.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search the videos'), 'tour');
    await waitFor(() => expect(api.calls.at(-1)?.query.get('q')).toBe('tour'));
    await userEvent.click(screen.getByRole('button', { name: 'Basics' }));
    await waitFor(() => expect(api.calls.at(-1)?.query.get('topic')).toBe('t1'));
    await userEvent.click(screen.getByRole('button', { name: 'Saved' }));
    await waitFor(() => expect(api.calls.at(-1)?.query.get('saved')).toBe('1'));
    expect(api.calls.at(-1)?.query.get('visitor')).toBe(visitorKey());
    await userEvent.click(screen.getByRole('button', { name: 'All' }));
  });

  it('says when nothing matches or nothing is saved', async () => {
    const api = mockApi({ [LIST]: feed([]) });
    render(<LearningFeed base={BASE} />);
    expect(await screen.findByText('No videos match.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Saved' }));
    expect(await screen.findByText('You have not saved any video yet.')).toBeInTheDocument();
    expect(api.calls.length).toBeGreaterThan(1);
  });

  it('shows a problem and offers to try again', async () => {
    const api = mockApi({ [LIST]: { status: 500, body: { error: 'The videos are down' } } });
    render(<LearningFeed base={BASE} />);
    expect(await screen.findByText('The videos are down')).toBeInTheDocument();
    api.set(LIST, feed([item()]));
    await userEvent.click(screen.getByRole('button', { name: /try again|retry/i }));
    expect(await screen.findByRole('article', { name: 'Getting started' })).toBeInTheDocument();
  });

  it('hides what the settings turn off', async () => {
    mockApi({ [LIST]: feed([item({ videoUrl: null, description: null, subtitles: [] })], { rules: { comments: false, share: false, save: false, rating: false } }) });
    render(<LearningFeed base={BASE} />);
    await screen.findByRole('article', { name: 'Getting started' });
    for (const name of ['Save', 'Share', /Comments/, /Helpful/]) expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Saved' })).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Video: Getting started')).not.toBeInTheDocument();
  });

  it('loads more videos a page at a time and shows when that fails', async () => {
    const api = mockApi({ [LIST]: (call: { query: URLSearchParams }) => (call.query.get('page') === '2' ? feed([item({ id: 'v2', title: 'Second' })]) : feed([item()], { hasMore: true })) });
    render(<LearningFeed base={BASE} />);
    await screen.findByRole('article', { name: 'Getting started' });
    api.set(LIST, { status: 500, body: { error: 'Not now' } });
    await userEvent.click(screen.getByRole('button', { name: 'Show more videos' }));
    expect(await screen.findByText('Not now')).toBeInTheDocument();
    api.set(LIST, (call: { query: URLSearchParams }) => feed([item({ id: 'v2', title: call.query.get('page') === '2' ? 'Second' : 'Getting started' })], { hasMore: false }));
    await userEvent.click(screen.getByRole('button', { name: 'Show more videos' }));
    expect(await screen.findByRole('article', { name: 'Second' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Show more videos' })).not.toBeInTheDocument();
  });

  it('shows a problem of the list itself, a video without a picture and a tall one', async () => {
    window.history.replaceState(null, '', '/help/acme?tab=learnings&learning=v1');
    const api = mockApi({ [LIST]: (call: { query: URLSearchParams }) => (call.query.get('pageSize') === '1' ? feed([]) : { status: 500, body: { error: 'The list is down' } }) });
    render(<LearningFeed base={BASE} />);
    expect(await screen.findByText('The list is down')).toBeInTheDocument();
    expect(api.calls.find((c) => c.query.get('focus'))?.query.get('ref')).toBe('');
  });

  it('plays a tall video without a picture', async () => {
    mockApi({ [LIST]: feed([item({ thumbnail: null, vertical: true })]) });
    render(<LearningFeed base={BASE} />);
    expect(await screen.findByLabelText('Video: Getting started')).not.toHaveAttribute('poster');
  });

  it('puts a shared video first by asking for it', async () => {
    window.history.replaceState(null, '', '/help/acme?tab=learnings&learning=v1&ref=share');
    const api = mockApi({ [LIST]: feed([item()]) });
    render(<LearningFeed base={BASE} />);
    await screen.findByRole('article', { name: 'Getting started' });
    const first = api.calls.find((c) => c.query.get('focus'));
    expect(first?.query.get('focus')).toBe('v1');
    expect(first?.query.get('ref')).toBe('share');
  });

  it('likes, saves, rates and shares', async () => {
    const api = mockApi({
      [LIST]: feed([item()]),
      [`POST ${AT}/like`]: { on: true, count: 3 }, [`POST ${AT}/save`]: { on: true, count: 1 },
      [`POST ${AT}/rate`]: { rating: true, helpful: 2, notHelpful: 0 },
      [`POST ${AT}/share`]: { path: '/help/acme?tab=learnings&learning=v1&ref=share' },
      [`POST ${AT}/play`]: null,
    });
    render(<LearningFeed base={BASE} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Like · 2' }));
    expect(await screen.findByRole('button', { name: 'Like · 3' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await within(screen.getByRole('article')).findByRole('button', { name: 'Saved' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'Helpful · 1' }));
    expect(await screen.findByRole('button', { name: 'Helpful · 2' })).toHaveAttribute('aria-pressed', 'true');
    api.set(`POST ${AT}/rate`, { rating: null, helpful: 1, notHelpful: 0 });
    await userEvent.click(screen.getByRole('button', { name: 'Helpful · 2' }));
    expect(await screen.findByRole('button', { name: 'Helpful · 1' })).toHaveAttribute('aria-pressed', 'false');
    await userEvent.click(screen.getByRole('button', { name: 'Share' }));
    expect(await screen.findByText('The link is copied.')).toBeInTheDocument();
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(`${window.location.origin}/help/acme?tab=learnings&learning=v1&ref=share`);
    expect(api.to(`POST ${AT}/like`)[0]?.body).toEqual({ visitor: visitorKey() });
    expect(api.to(`POST ${AT}/rate`)[0]?.body).toEqual({ visitor: visitorKey(), helpful: true });
    expect(api.to(`POST ${AT}/rate`)[1]?.body).toEqual({ visitor: visitorKey(), helpful: null });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('The link is copied.')).not.toBeInTheDocument();
    api.set(`POST ${AT}/rate`, { rating: false, helpful: 1, notHelpful: 1 });
    await userEvent.click(screen.getByRole('button', { name: 'Not helpful · 0' }));
    expect(await screen.findByRole('button', { name: 'Not helpful · 1' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('shows what the server refuses and a share that fails', async () => {
    mockApi({
      [LIST]: feed([item({ liked: true })]),
      [`POST ${AT}/like`]: { status: 429, body: { error: 'Too many tries' } },
      [`POST ${AT}/share`]: { status: 422, body: { error: 'Shares are off' } },
      [`POST ${AT}/rate`]: { status: 422, body: { error: 'Ratings are off' } },
    });
    render(<LearningFeed base={BASE} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Like · 2' }));
    expect(await screen.findByText('Too many tries')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Share' }));
    expect(await screen.findByText('Shares are off')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Helpful · 1' }));
    expect(await screen.findByText('Ratings are off')).toBeInTheDocument();
  });

  it('counts a play once, and the end of the video again', async () => {
    const api = mockApi({ [LIST]: feed([item()]), [`POST ${AT}/play`]: { status: 204, body: null } });
    render(<LearningFeed base={BASE} />);
    const video = await screen.findByLabelText('Video: Getting started');
    expect(video.querySelector('track')).toHaveAttribute('src', `${AT}/subtitles/en`);
    fireEvent.play(video);
    fireEvent.play(video);
    fireEvent.ended(video);
    await waitFor(() => expect(api.to(`POST ${AT}/play`)).toHaveLength(2));
    expect(api.to(`POST ${AT}/play`)[1]?.body).toEqual({ visitor: visitorKey(), completed: true });
  });

  it('lists the chapters, starts where the visitor stopped and keeps their place', async () => {
    Object.defineProperties(HTMLMediaElement.prototype, {
      currentTime: { configurable: true, get(this: HTMLMediaElement & { now?: number }) { return this.now ?? 0; }, set(this: HTMLMediaElement & { now?: number }, at: number) { this.now = at; } },
      play: { configurable: true, value: vi.fn(async () => undefined) },
    });
    const progress = { positionSec: 30, resumeSec: 30, percent: 31, done: false, updatedAt: '2026-12-01T10:00:00Z' };
    const api = mockApi({
      [LIST]: feed([item({ vertical: true, progress, chapters: [{ startSec: 0, title: 'Welcome' }, { startSec: 60, title: 'Pay' }] })]),
      [`POST ${AT}/progress`]: { progress }, [`POST ${AT}/play`]: { status: 204, body: null },
    });
    render(<LearningFeed base={BASE} />);
    const video = await screen.findByLabelText<HTMLVideoElement>('Video: Getting started');
    fireEvent.loadedMetadata(video);
    expect(video.currentTime).toBe(30);
    await userEvent.click(screen.getByRole('button', { name: /Pay/ }));
    expect(video.currentTime).toBe(60);
    fireEvent.pause(video);
    await waitFor(() => expect(api.to(`POST ${AT}/progress`)[0]?.body).toEqual({ visitor: visitorKey(), positionSec: 60 }));
    fireEvent.ended(video);
    await waitFor(() => expect(api.to(`POST ${AT}/progress`)[1]?.body).toEqual({ visitor: visitorKey(), positionSec: 60, done: true }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('does not complain when its place cannot be kept', async () => {
    mockApi({ [LIST]: feed([item()]), [`POST ${AT}/progress`]: { status: 500, body: { error: 'Down' } } });
    render(<LearningFeed base={BASE} />);
    fireEvent.pause(await screen.findByLabelText('Video: Getting started'));
    await new Promise((r) => { setTimeout(r, 30); });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('plays the video in another language, with a sound track in step', async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    const api = mockApi({ [LIST]: feed([item({ audioVersions: [{ language: 'hi', label: 'Hindi', url: `${AT}/video/hi`, kind: 'audio' }] })]), [`POST ${AT}/play`]: { status: 204, body: null } });
    render(<LearningFeed base={BASE} />);
    const video = await screen.findByLabelText('Video: Getting started');
    await userEvent.click(screen.getByRole('button', { name: 'Hindi' }));
    expect(screen.getByLabelText('Sound: Hindi')).toHaveAttribute('src', `${AT}/video/hi`);
    fireEvent.play(video);
    await waitFor(() => expect(api.to(`POST ${AT}/play`)).toHaveLength(1));
    expect(play).toHaveBeenCalled();
    play.mockRestore();
  });

  it('reads, writes and takes back comments', async () => {
    const lines = [{ id: 'c1', author: 'Sam', text: 'Nice', at: '2026-12-01T10:00:00Z', mine: true }, { id: 'c2', author: 'Visitor', text: 'Thanks', at: '2026-12-01T11:00:00Z', mine: false }];
    const api = mockApi({
      [LIST]: feed([item()]),
      [`GET ${AT}/comments`]: { items: lines },
      [`POST ${AT}/comments`]: { status: 201, body: { comment: lines[0] } },
      [`DELETE ${AT}/comments/c1`]: { status: 204, body: null },
    });
    render(<LearningFeed base={BASE} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Comments · 1' }));
    const box = within(await screen.findByRole('region', { name: 'Comments' }));
    expect(await box.findByText(/Nice/)).toBeInTheDocument();
    await userEvent.click(box.getByRole('button', { name: 'Send comment' }));
    expect(await box.findByText('Write a comment')).toBeInTheDocument();
    await userEvent.type(box.getByLabelText('Your name (optional)'), 'Sam');
    await userEvent.type(box.getByLabelText('Your comment'), 'Great');
    await userEvent.click(box.getByRole('button', { name: 'Send comment' }));
    await waitFor(() => expect(api.to(`POST ${AT}/comments`)).toHaveLength(1));
    expect(api.to(`POST ${AT}/comments`)[0]?.body).toEqual({ visitor: visitorKey(), name: 'Sam', text: 'Great' });
    expect(await screen.findByRole('button', { name: 'Comments · 2' })).toBeInTheDocument();
    await userEvent.click(box.getByRole('button', { name: 'Delete my comment' }));
    await waitFor(() => expect(api.to(`DELETE ${AT}/comments/c1`)).toHaveLength(1));
    api.set(`DELETE ${AT}/comments/c1`, { status: 403, body: { error: 'Not yours' } });
    await userEvent.click(box.getByRole('button', { name: 'Delete my comment' }));
    expect(await box.findByText('Not yours')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /Comments/ }));
    expect(screen.queryByRole('region', { name: 'Comments' })).not.toBeInTheDocument();
  });

  it('shows no comments yet and a comment list that fails', async () => {
    const api = mockApi({ [LIST]: feed([item({ comments: 0 })]), [`GET ${AT}/comments`]: { items: [] } });
    render(<LearningFeed base={BASE} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Comments · 0' }));
    expect(await screen.findByText('No comments yet.')).toBeInTheDocument();
    api.set(`GET ${AT}/comments`, { status: 500, body: { error: 'No comments for now' } });
    await userEvent.click(screen.getByRole('button', { name: 'Comments · 0' }));
    await userEvent.click(screen.getByRole('button', { name: 'Comments · 0' }));
    expect(await screen.findByText('No comments for now')).toBeInTheDocument();
  });
});
