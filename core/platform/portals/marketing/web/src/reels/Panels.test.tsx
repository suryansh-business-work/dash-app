/** The panels beside the timeline: the clip, the voice, AI, checks, results, export and history. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactElement } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { definition, member } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import type { Proposal, Report, Results } from './api.ts';
import { Assistant } from './Assistant.tsx';
import { Exports } from './Exports.tsx';
import { clip, detail, job, reel, timeline, walk, words, door } from './fixtures.ts';
import { History } from './History.tsx';
import { Inspector } from './Inspector.tsx';
import { Checks, ResultsPanel } from './Review.tsx';
import { VariantDialog } from './ReelDialogs.tsx';
import { Voice } from './Voice.tsx';

vi.setConfig({ testTimeout: 40_000 });
const R = '/api/o/acme/reels';
const page = (ui: ReactElement) => renderPage(ui, { definition, session: member });
const press = async (name: string | RegExp, scope?: HTMLElement) => userEvent.click(await (scope ? within(scope) : screen).findByRole('button', { name }));
const put = async (label: string, text: string) => {
  const box = screen.getByLabelText(label);
  await userEvent.clear(box);
  if (text) await userEvent.type(box, text);
};

describe('The clip', () => {
  it('asks to pick one first', () => {
    page(<Inspector clip={null} onApply={vi.fn()} />);
    expect(screen.getByText('Pick a clip on the timeline to change it here.')).toBeInTheDocument();
  });

  it('changes a video in seconds and percent', async () => {
    const onApply = vi.fn();
    page(<Inspector clip={walk} onApply={onApply} />);
    expect(screen.queryByLabelText('Words on the screen')).toBeNull();
    await put('Lasts (seconds)', '0');
    await press('Apply');
    expect(await screen.findByText('A clip lasts at least 0.1 seconds')).toBeInTheDocument();
    await put('Lasts (seconds)', '3.5');
    await put('Volume (0 to 100)', '40');
    await put('Skip the first (seconds)', '1');
    await press('Apply');
    await waitFor(() => expect(onApply).toHaveBeenCalledWith({ label: 'Walk', text: '', start: 0, duration: 3500, trim: 1000, volume: 0.4, x: 50, y: 50, size: 48, color: '#ffffff' }));
  });

  it('changes the words of a text, and a picture has no volume', async () => {
    const onApply = vi.fn();
    const { unmount } = page(<Inspector clip={words} onApply={onApply} />);
    expect(screen.queryByLabelText('Volume (0 to 100)')).toBeNull();
    expect(screen.queryByLabelText('Skip the first (seconds)')).toBeNull();
    await put('Colour', 'red');
    await press('Apply');
    expect(await screen.findByText('Pick a colour, like #ffffff')).toBeInTheDocument();
    await put('Colour', '#00ff00');
    await put('Words on the screen', 'Bye');
    await put('Down (0 to 100)', '90');
    await press('Apply');
    await waitFor(() => expect(onApply).toHaveBeenCalledWith(expect.objectContaining({ text: 'Bye', y: 90, color: '#00ff00', start: 500, duration: 2000 })));
    unmount();
    page(<Inspector clip={door} onApply={onApply} />);
    expect(screen.queryByLabelText('Volume (0 to 100)')).toBeNull();
    expect(screen.getByLabelText('Skip the first (seconds)')).toBeInTheDocument();
  });
});

describe('The voice', () => {
  it('turns a script into subtitles', async () => {
    const saved = { reel: reel('r1', { revision: 4 }), timeline: timeline() };
    const api = mockApi({ [`POST ${R}/r1/voice`]: saved });
    const onSaved = vi.fn();
    page(<Voice reel={reel('r1')} timeline={timeline({ voice: { script: '', language: 'en', wpm: 0 }, subtitles: [] })} locked={false} onSaved={onSaved} />);
    expect(screen.getByText('No subtitles yet.')).toBeInTheDocument();
    expect(screen.getByLabelText('Words a minute')).toHaveValue(150);
    await press('Make subtitles');
    expect(await screen.findByText('Write what the voice says')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('What the voice says'), 'Hello and welcome.');
    await put('Words a minute', '120');
    await press('Make subtitles');
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(saved));
    expect(api.to(`POST ${R}/r1/voice`)[0]?.body).toEqual({ script: 'Hello and welcome.', wpm: 120 });
  });

  it('reads the saved script aloud with the voice and speed chosen', async () => {
    const spoken = { reel: reel('r1', { revision: 4 }), timeline: timeline({ voice: { script: 'Hi.', language: 'en', wpm: 150, voice: 'nova' } }), voice: { audio: true, ms: 900, voice: 'nova', provider: 'OpenAI' } };
    const api = mockApi({ [`POST ${R}/r1/voice/speak`]: spoken });
    const onSaved = vi.fn();
    page(<Voice reel={reel('r1')} timeline={timeline({ voice: { script: 'Hi.', language: 'en', wpm: 150, voice: 'echo' } })} locked={false} onSaved={onSaved} />);
    expect(screen.getByText('Last read aloud by Echo.')).toBeInTheDocument();
    const form = screen.getByRole('form', { name: 'Read aloud' });
    await choose('Voice', 'Nova', form);
    await put('Speed', '3');
    await press('Read the script aloud');
    expect(await screen.findByText('From 0.5 to 2')).toBeInTheDocument();
    await put('Speed', '1.5');
    await press('Read the script aloud');
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(spoken));
    expect(api.to(`POST ${R}/r1/voice/speak`)[0]?.body).toEqual({ voice: 'nova', speed: 1.5, rev: 3 });
  });

  it('reads nothing without a script, and counts a reel without a version as the first', async () => {
    const bare = reel('r1');
    delete (bare.values as Record<string, unknown>).revision;
    const { unmount } = page(<Voice reel={bare} timeline={timeline({ voice: { script: ' ', language: 'en', wpm: 150 } })} locked={false} onSaved={vi.fn()} />);
    expect(screen.getByRole('button', { name: 'Read the script aloud' })).toBeDisabled();
    expect(screen.queryByText(/^Last read aloud/)).toBeNull();
    unmount();
    const api = mockApi({ [`POST ${R}/r1/voice/speak`]: { reel: bare, timeline: timeline(), voice: { audio: true, ms: 1, voice: 'alloy', provider: null } } });
    const onSaved = vi.fn();
    page(<Voice reel={bare} timeline={timeline()} locked={false} onSaved={onSaved} />);
    await press('Read the script aloud');
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`POST ${R}/r1/voice/speak`)[0]?.body).toEqual({ voice: 'alloy', speed: 1, rev: 0 });
  });

  it('lists the subtitles it has, and waits for a save', () => {
    page(<Voice reel={reel('r1')} timeline={timeline()} locked onSaved={vi.fn()} />);
    expect(screen.getByRole('list', { name: 'Subtitles' })).toHaveTextContent('0:00.0 to 0:02.0: First line');
    expect(screen.getByText(/^Save the timeline first/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Make subtitles' })).toBeDisabled();
  });
});

describe('Asking AI', () => {
  const proposal = (more: Partial<Proposal> = {}): Proposal => ({
    summary: 'A shorter start', rev: 3, ops: [{ op: 'update_clip', id: 'c1', duration: 2000 }],
    changes: [{ kind: 'change', what: 'Walk now lasts 2.0 seconds' }, { kind: 'add', what: 'a title' }, { kind: 'remove', what: 'Song' }], ...more,
  });

  it('shows what it would change, and changes it on a yes', async () => {
    const saved = { reel: reel('r1', { revision: 4 }), timeline: timeline(), changes: [] };
    const api = mockApi({ [`POST ${R}/r1/chat`]: proposal(), [`POST ${R}/r1/chat/accept`]: saved });
    const onSaved = vi.fn();
    page(<Assistant reel={reel('r1')} locked={false} onSaved={onSaved} onPlanned={vi.fn()} />);
    await press('Ask AI');
    expect(await screen.findByText('Say what to change')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('What should change?'), 'Shorter start');
    await press('Ask AI');
    expect(await screen.findByText('A shorter start')).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Changes' })).toHaveTextContent('Change: Walk now lasts 2.0 secondsAdd: a titleRemove: Song');
    expect(api.to(`POST ${R}/r1/chat`)[0]?.body).toEqual({ message: 'Shorter start' });
    expect(onSaved).not.toHaveBeenCalled();
    await press('Accept the changes');
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(saved));
    expect(api.to(`POST ${R}/r1/chat/accept`)[0]?.body).toEqual({ ops: proposal().ops, rev: 3 });
    await waitFor(() => expect(screen.queryByText('A shorter start')).toBeNull());
  });

  it('can be sent away, and has nothing to accept when it has no change', async () => {
    const api = mockApi({ [`POST ${R}/r1/chat`]: proposal({ summary: '', changes: [] }) });
    page(<Assistant reel={reel('r1')} locked={false} onSaved={vi.fn()} onPlanned={vi.fn()} />);
    await userEvent.type(screen.getByLabelText('What should change?'), 'Nothing');
    await press('Ask AI');
    expect(await screen.findByText('The changes AI suggests')).toBeInTheDocument();
    expect(screen.getByText('AI suggests no change.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Accept the changes' })).toBeDisabled();
    await press('Discard');
    expect(screen.queryByText('AI suggests no change.')).toBeNull();
    expect(api.calls).toHaveLength(1);
  });

  it('asks for a save first, and plans the whole reel again', async () => {
    const api = mockApi({ [`POST ${R}/ai-create`]: { reel: reel('r1'), timeline: timeline() } });
    const onPlanned = vi.fn();
    const bare = reel('r1', { revision: undefined, aspect: undefined, platform: undefined });
    const { unmount } = page(<Assistant reel={bare} locked onSaved={vi.fn()} onPlanned={onPlanned} />);
    expect(screen.getByText(/AI works on the saved version of version 0\./)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask AI' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Plan the whole reel again' })).toBeDisabled();
    unmount();
    page(<Assistant reel={bare} locked={false} onSaved={vi.fn()} onPlanned={onPlanned} />);
    await press('Plan the whole reel again');
    const d = await screen.findByRole('dialog', { name: 'Plan this reel again with AI' });
    await userEvent.type(within(d).getByLabelText('What is the reel about?'), 'A calmer one');
    await press('Plan it', d);
    await waitFor(() => expect(onPlanned).toHaveBeenCalled());
    expect(api.to(`POST ${R}/ai-create`)[0]?.body).toMatchObject({ prompt: 'A calmer one', reel: 'r1', aspect: '9:16' });
  });
});

describe('Checks', () => {
  const report = (more: Partial<Report> = {}): Report => ({
    ok: false, errors: 1, warnings: 1, duration_ms: 7000, platform: 'instagram',
    issues: [{ level: 'error', code: 'missing-media', message: 'Walk has no media yet.', clip: 'c1' }, { level: 'warning', code: 'no-caption', message: 'The post has no caption yet.', clip: null }], ...more,
  });

  it('lists what is wrong and shows the clip', async () => {
    const api = mockApi({ [`GET ${R}/r1/checks`]: report() });
    const onSelect = vi.fn();
    page(<Checks reel={reel('r1')} locked={false} onSelect={onSelect} />);
    expect(await screen.findByText('1 to fix, 1 to look at.')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Show the clip' })).toHaveLength(1);
    await press('Show the clip');
    expect(onSelect).toHaveBeenCalledWith('c1');
    api.set(`GET ${R}/r1/checks`, report({ ok: true, errors: 0, warnings: 0, issues: [] }));
    await press('Check again');
    expect(await screen.findByText('Nothing to fix. The reel is ready to export.')).toBeInTheDocument();
    api.set(`GET ${R}/r1/checks`, report({ errors: 0, warnings: 2 }));
    await press('Check again');
    expect(await screen.findByText('0 to fix, 2 to look at.')).toBeInTheDocument();
  });

  it('waits for a save, and says when it cannot check', async () => {
    const api = mockApi({ [`GET ${R}/r1/checks`]: { status: 500, body: { error: 'The check is down' } } });
    const { unmount } = page(<Checks reel={reel('r1')} locked onSelect={vi.fn()} />);
    expect(screen.getByText(/^Save the timeline to check it/)).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
    unmount();
    page(<Checks reel={reel('r1')} locked={false} onSelect={vi.fn()} />);
    expect(await screen.findByText('The check is down')).toBeInTheDocument();
    api.set(`GET ${R}/r1/checks`, report());
    await press('Try again');
    expect(await screen.findByText('1 to fix, 1 to look at.')).toBeInTheDocument();
  });
});

describe('Results', () => {
  const metrics = (views: number, rate: number | null) => ({ views, likes: 10, comments: 4, shares: 1, rate });
  const linked = (more: Partial<Extract<Results, { linked: true }>> = {}): Results => ({
    linked: true, reel: 'r1', post: { id: 'p1', title: 'Reel post', network: 'instagram', status: 'published', url: null, publishedAt: null },
    metrics: metrics(100, 15), average: metrics(300, null), others: 2, ...more,
  });
  const posts = { items: [record({ title: 'Reel post' } as never, { id: 'p1' }), record({ title: 'Other post' } as never, { id: 'p2' })], total: 2, page: 1, pageSize: 100 };

  it('says to link a post, and links one', async () => {
    const api = mockApi({ [`GET ${R}/r1/results`]: { linked: false, reel: 'r1' }, 'GET /api/o/acme/m/posts': posts, [`PUT ${R}/r1`]: { reel: reel('r1', { post: 'p1' }), timeline: timeline() } });
    const onSaved = vi.fn();
    page(<ResultsPanel reel={reel('r1')} onSaved={onSaved} />);
    expect(await screen.findByText('Link the post this reel went out as, to see how it did.')).toBeInTheDocument();
    await choose('The post of this reel', 'Reel post');
    api.set(`GET ${R}/r1/results`, linked());
    await press('Link the post');
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    expect(api.to(`PUT ${R}/r1`)[0]?.body).toEqual({ post: 'p1' });
    expect(await screen.findByLabelText('This reel')).toHaveTextContent('100');
    expect(screen.getByLabelText('Average')).toHaveTextContent('300');
    expect(screen.getByText('Average of 2 other reels')).toBeInTheDocument();
    expect(screen.getByLabelText('This reel')).toHaveTextContent('15%');
    expect(screen.getByLabelText('Average')).toHaveTextContent('—');
  });

  it('shows how a posted reel did next to the others', async () => {
    mockApi({ [`GET ${R}/r1/results`]: linked({ average: null, post: { id: 'p1', title: null, network: null, status: 'published', url: null, publishedAt: null } }), 'GET /api/o/acme/m/posts': posts });
    const { unmount } = page(<ResultsPanel reel={reel('r1', { post: 'p1' })} onSaved={vi.fn()} />);
    expect(await screen.findByText('The post')).toBeInTheDocument();
    expect(screen.getByText('No other reel has results yet to compare with.')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${R}/r1/results`]: linked({ others: 1 }), 'GET /api/o/acme/m/posts': posts });
    page(<ResultsPanel reel={reel('r1', { post: 'p1' })} onSaved={vi.fn()} />);
    expect(await screen.findByText('Average of 1 other reel')).toBeInTheDocument();
  });

  it('says when the results are away', async () => {
    mockApi({ [`GET ${R}/r1/results`]: { status: 500, body: { error: 'Results are away' } }, 'GET /api/o/acme/m/posts': posts });
    page(<ResultsPanel reel={reel('r1')} onSaved={vi.fn()} />);
    expect(await screen.findByText('Results are away')).toBeInTheDocument();
  });
});

describe('Export', () => {
  it('queues a file, and shows how the jobs are', async () => {
    const jobs = [
      job('j1', { status: 'rendering', progress: 40 }), job('j2', { status: 'done', fileUrl: 'https://out.example/a.mp4' }),
      job('j3', { status: 'failed', error: 'No encoder', format: 'webm', resolution: '720p', subtitles: false }),
    ];
    const api = mockApi({ [`GET ${R}/r1/exports`]: { items: [] }, [`POST ${R}/r1/exports`]: job('j4') });
    const reload = vi.fn();
    page(<Exports reel={reel('r1')} locked={false} reload={reload} />);
    expect(await screen.findByText('No exports yet.')).toBeInTheDocument();
    api.set(`GET ${R}/r1/exports`, { items: jobs });
    await press('Export');
    await waitFor(() => expect(reload).toHaveBeenCalled());
    expect(api.to(`POST ${R}/r1/exports`)[0]?.body).toEqual({ format: 'mp4', resolution: '1080p', subtitles: true });
    const list = await screen.findByRole('list', { name: 'Exports' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(3);
    expect(list).toHaveTextContent('40%');
    expect(within(list).getByRole('link', { name: 'Download' })).toHaveAttribute('href', 'https://out.example/a.mp4');
    expect(list).toHaveTextContent('No encoder');
    expect(list).toHaveTextContent('WEBM 720p without subtitles');
    expect(list).toHaveTextContent('MP4 1080p, version');
    await userEvent.click(screen.getByRole('switch', { name: 'Burn the subtitles into the picture' }));
    await press('Export');
    await waitFor(() => expect(api.to(`POST ${R}/r1/exports`)[1]?.body).toEqual({ format: 'mp4', resolution: '1080p', subtitles: false }));
  });

  it('waits for a save', () => {
    mockApi({ [`GET ${R}/r1/exports`]: { items: [] } });
    page(<Exports reel={reel('r1')} locked reload={vi.fn()} />);
    expect(screen.getByRole('button', { name: 'Export' })).toBeDisabled();
  });
});

describe('History', () => {
  it('goes back to a version after asking, and opens a variant', async () => {
    const api = mockApi({ [`POST ${R}/r1/versions/v2/restore`]: { reel: reel('r1', { revision: 4 }), timeline: timeline() } });
    const onSaved = vi.fn();
    const onOpen = vi.fn();
    page(<History detail={detail()} locked={false} onSaved={onSaved} onOpen={onOpen} />);
    const list = screen.getByRole('list', { name: 'Versions' });
    expect(list).toHaveTextContent('Version 3: AI edit, Changed by chat with AI, 0:07.0 long');
    expect(list).toHaveTextContent('Version 2: strange');
    await press('Go back to version 2');
    await press('Cancel', await screen.findByRole('dialog', { name: 'Go back to version 2?' }));
    expect(api.calls).toHaveLength(0);
    await press('Go back to version 2');
    await press('Go back', await screen.findByRole('dialog', { name: 'Go back to version 2?' }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    await press('Open');
    expect(onOpen).toHaveBeenCalledWith('r2');
    expect(screen.getByRole('list', { name: 'Variants' })).toHaveTextContent('Spring Square, 1:1, Threads');
  });

  it('waits for a save, and says when there is nothing yet', () => {
    page(<History detail={detail({ versions: [], variants: [] })} locked onSaved={vi.fn()} onOpen={vi.fn()} />);
    expect(screen.getByText('No versions yet.')).toBeInTheDocument();
    expect(screen.getByText(/^This reel has no variants/)).toBeInTheDocument();
    expect(screen.getByText(/^Save or undo your changes/)).toBeInTheDocument();
    expect(clip('c1', 'video').id).toBe('c1');
  });
});

describe('Closing forms', () => {
  it('lets the dialogs of a reel without a shape or network close', async () => {
    mockApi({});
    const onClose = vi.fn();
    const bare = reel('r1', { aspect: undefined, platform: undefined });
    const { unmount } = page(<VariantDialog reel={bare} onClose={onClose} onDone={vi.fn()} />);
    await press('Cancel');
    expect(onClose).toHaveBeenCalled();
    unmount();
    page(<Assistant reel={bare} locked={false} onSaved={vi.fn()} onPlanned={vi.fn()} />);
    await press('Plan the whole reel again');
    await press('Cancel', await screen.findByRole('dialog', { name: 'Plan this reel again with AI' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
