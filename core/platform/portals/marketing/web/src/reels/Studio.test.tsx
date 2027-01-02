import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import { choose, dismiss } from '../planner/fixtures.ts';
import type { Detail, Timeline } from './api.ts';
import { clip, detail, job, reel, source, timeline } from './fixtures.ts';
import { Studio } from './Studio.tsx';

vi.setConfig({ testTimeout: 40_000 });
const R = `${API}/reels`;
beforeAll(() => {
  Object.defineProperty(HTMLMediaElement.prototype, 'play', { configurable: true, value: () => Promise.resolve() });
  Object.defineProperty(HTMLMediaElement.prototype, 'pause', { configurable: true, value: () => undefined });
});
afterEach(() => vi.useRealTimers());

const shortWalk = clip('c1', 'video', { label: 'Walk', source: source('https://cdn.example/walk.mp4', 'video/mp4', 'walk.mp4', 9000), duration: 300 });
const brief = (): Timeline => timeline({ tracks: [{ id: 't1', kind: 'video', name: 'Video', clips: [shortWalk] }, { id: 't3', kind: 'text', name: 'Text', clips: [] }], subtitles: [] });
const library = { items: [{ id: 'f1', width: 0, height: 0, size: 1, source: source('https://files.example/shop.png', 'image/png', 'shop.png') }], total: 1, page: 1, pageSize: 48, told: true };

const open = (more: Partial<Detail> = {}, routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [`GET ${R}/r1`]: detail(more), [`GET ${R}/library`]: library, ...routes });
  const on = { onClose: vi.fn(), onOpen: vi.fn() };
  renderPage(<Studio id="r1" {...on} />, { definition, session: member });
  return { api, ...on };
};
const press = async (name: string | RegExp, scope?: HTMLElement) => userEvent.click(await (scope ? within(scope) : screen).findByRole('button', { name }));
const tab = async (name: string) => userEvent.click(await screen.findByRole('tab', { name }));
const block = (name: string) => screen.getByRole('button', { name: `Clip ${name}` });
const loaded = () => screen.findByRole('button', { name: 'Clip Walk' });
const editor = () => document.querySelector('[role="slider"][aria-label="Playhead"]') as HTMLElement;

describe('The studio', () => {
  it('shows the reel, and says when it cannot', async () => {
    mockApi({ [`GET ${R}/r1`]: { status: 500, body: { error: 'The reel is away' } } });
    renderPage(<Studio id="r1" onClose={vi.fn()} onOpen={vi.fn()} />, { definition, session: member });
    expect(await screen.findByText('The reel is away')).toBeInTheDocument();
  });

  it('opens with the timeline, and goes back to the reels', async () => {
    const { onClose } = open();
    await loaded();
    expect(screen.getByRole('heading', { name: 'Spring' })).toBeInTheDocument();
    expect(screen.getByText('Version 3')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Undo' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Redo' })).toBeDisabled();
    await press('All reels');
    expect(onClose).toHaveBeenCalled();
  });

  it('says a reel is a variant, and opens its parent', async () => {
    const { onOpen } = open({ parent: { id: 'r0', name: 'Original' } });
    await loaded();
    expect(screen.getByText('A variant of Original.')).toBeInTheDocument();
    await press('Open');
    expect(onOpen).toHaveBeenCalledWith('r0');
  });

  it('adds media, undoes it, does it again and saves a version', async () => {
    const saved = { reel: reel('r1', { revision: 4 }), timeline: timeline() };
    const { api } = open({}, { [`PUT ${R}/r1/timeline`]: saved });
    await loaded();
    await press('Add shop.png');
    expect(await screen.findByLabelText('Starts at (seconds)')).toBeInTheDocument();
    expect(screen.getByText(/^You have changes that are not saved/)).toBeInTheDocument();
    expect(block('shop.png')).toBeInTheDocument();
    await press('Undo');
    expect(screen.queryByRole('button', { name: 'Clip shop.png' })).toBeNull();
    await press('Redo');
    expect(block('shop.png')).toBeInTheDocument();
    await press('Save');
    await waitFor(() => expect(screen.getByText('Version 4')).toBeInTheDocument());
    const body = api.to(`PUT ${R}/r1/timeline`)[0]!.body as { rev: number; timeline: Timeline };
    expect(body.rev).toBe(3);
    expect(body.timeline.tracks[0]!.clips.map((c) => c.id)).toEqual(['c1', 'c4', 'c5']);
    expect(screen.queryByText(/^You have changes that are not saved/)).toBeNull();
  });

  it('changes a clip from the panel, cuts and deletes', async () => {
    open();
    await loaded();
    await userEvent.click(block('Walk'));
    expect(await screen.findByLabelText('Lasts (seconds)')).toHaveValue(4);
    const lasts = screen.getByLabelText('Lasts (seconds)');
    await userEvent.clear(lasts);
    await userEvent.type(lasts, '3');
    await press('Apply');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Undo' })).toBeEnabled());
    await press('Split at playhead');
    await dismiss('Select a clip and put the playhead inside it to cut it.');
    fireEvent.click(editor(), { clientX: 100 });
    await press('Split at playhead');
    await waitFor(() => expect(screen.getAllByRole('button', { name: 'Clip Walk' }).length).toBe(2));
    await press('Delete clip');
    expect(screen.getAllByRole('button', { name: 'Clip Walk' }).length).toBe(1);
    await press('Add text');
    expect(await screen.findByLabelText('Words on the screen')).toHaveValue('Your words');
    await userEvent.click(editor().parentElement!.querySelector('[class*="MuiBox"]') ? block('Hello there') : block('Hello there'));
    await press('Delete clip');
    expect(screen.queryByRole('button', { name: 'Clip Hello there' })).toBeNull();
    // Nothing selected: nothing to change.
    await tab('Clip');
    expect(screen.getByText('Pick a clip on the timeline to change it here.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Delete clip' })).toBeDisabled();
  });

  it('drags a clip, and a click that does not move it leaves no step to undo', async () => {
    open();
    await loaded();
    fireEvent.mouseDown(block('Hello there'), { clientX: 10 });
    fireEvent.mouseUp(window);
    expect(screen.getByRole('button', { name: 'Undo' })).toBeDisabled();
    fireEvent.mouseDown(block('Hello there'), { clientX: 10 });
    fireEvent.mouseMove(window, { clientX: 60 });
    fireEvent.mouseUp(window);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Undo' })).toBeEnabled());
    fireEvent.keyDown(block('Hello there'), { key: 'ArrowRight' });
    await press('Undo');
    await press('Undo');
    expect(screen.getByRole('button', { name: 'Undo' })).toBeDisabled();
    fireEvent.click(screen.getByText('Text'));
  });

  it('plays to the end, and starts again from the start', async () => {
    open({ timeline: brief() });
    await loaded();
    await press('Play');
    await waitFor(() => expect(screen.getByText('0:00.3 / 0:00.3')).toBeInTheDocument(), { timeout: 3000 });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument());
    await press('Play');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Pause' })).toBeInTheDocument());
    await press('Pause');
    expect(await screen.findByRole('button', { name: 'Play' })).toBeInTheDocument();
  });

  it('changes the status, renames and makes a variant', async () => {
    const { api, onOpen } = open({}, {
      [`PUT ${R}/r1`]: (call: { body: unknown }) => ({ reel: reel('r1', call.body as object), timeline: timeline() }),
      [`POST ${R}/r1/variants`]: { reel: reel('r9', { name: 'Spring Square' }), timeline: timeline() },
    });
    await loaded();
    await choose('Status', 'Ready');
    await waitFor(() => expect(api.to(`PUT ${R}/r1`)[0]?.body).toEqual({ status: 'ready' }));
    await press('Rename');
    const d = await screen.findByRole('dialog', { name: 'Rename the reel' });
    await userEvent.clear(within(d).getByLabelText('Name'));
    await userEvent.type(within(d).getByLabelText('Name'), 'Summer');
    await press('Save', d);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Make a variant');
    const v = await screen.findByRole('dialog', { name: 'Make a variant' });
    await userEvent.type(within(v).getByLabelText('What sets it apart'), 'Square');
    await press('Make variant', v);
    await waitFor(() => expect(onOpen).toHaveBeenCalledWith('r9'));
    await press('Rename');
    await press('Cancel', await screen.findByRole('dialog', { name: 'Rename the reel' }));
  });

  it('works through the panels', async () => {
    const posts = { items: [record({ title: 'Reel post' } as never, { id: 'p1' })], total: 1, page: 1, pageSize: 100 };
    open({ exports: [job('j1')] }, {
      [`GET ${R}/r1/checks`]: { ok: false, errors: 1, warnings: 0, duration_ms: 7000, platform: 'instagram', issues: [{ level: 'error', code: 'missing-media', message: 'Walk has no media yet.', clip: 'c3' }] },
      [`GET ${R}/r1/results`]: { linked: false, reel: 'r1' }, 'GET /api/o/acme/m/posts': posts, [`GET ${R}/r1/exports`]: { items: [job('j1')] },
    });
    await loaded();
    await tab('Voice');
    expect(await screen.findByLabelText('What the voice says')).toHaveValue('First line. Second line.');
    await tab('AI');
    expect(await screen.findByLabelText('What should change?')).toBeInTheDocument();
    await tab('Checks');
    await press('Show the clip');
    expect(await screen.findByLabelText('Volume (0 to 100)')).toBeInTheDocument();
    await tab('Results');
    expect(await screen.findByText('Link the post this reel went out as, to see how it did.')).toBeInTheDocument();
    await tab('Export');
    expect(await screen.findByRole('list', { name: 'Exports' })).toBeInTheDocument();
    await tab('History');
    expect(await screen.findByRole('list', { name: 'Versions' })).toBeInTheDocument();
    await tab('Sources');
    expect(await screen.findByRole('button', { name: 'Add shop.png' })).toBeInTheDocument();
  });

  it('links a post and takes it up in the reel', async () => {
    const posts = { items: [record({ title: 'Reel post' } as never, { id: 'p1' })], total: 1, page: 1, pageSize: 100 };
    const api = open({}, { [`GET ${R}/r1/results`]: { linked: false, reel: 'r1' }, 'GET /api/o/acme/m/posts': posts, [`PUT ${R}/r1`]: { reel: reel('r1', { post: 'p1' }), timeline: timeline() } });
    await loaded();
    await tab('Results');
    await choose('The post of this reel', 'Reel post');
    await press('Link the post');
    await waitFor(() => expect(api.api.to(`PUT ${R}/r1`)).toHaveLength(1));
  });

  it('goes back to a version, and reads the plan again after AI', async () => {
    const back = { reel: reel('r1', { revision: 4 }), timeline: timeline() };
    const { api } = open({}, { [`POST ${R}/r1/versions/v2/restore`]: back, [`POST ${R}/ai-create`]: back });
    await loaded();
    await tab('History');
    await press('Go back to version 2');
    await press('Go back', await screen.findByRole('dialog', { name: 'Go back to version 2?' }));
    expect(await screen.findByText('Version 4')).toBeInTheDocument();
    await tab('AI');
    await press('Plan the whole reel again');
    const d = await screen.findByRole('dialog', { name: 'Plan this reel again with AI' });
    await userEvent.type(within(d).getByLabelText('What is the reel about?'), 'Again');
    api.set(`GET ${R}/r1`, { ...detail(), reel: reel('r1', { revision: 5 }) });
    await press('Plan it', d);
    expect(await screen.findByText('Version 5')).toBeInTheDocument();
  });

  it('asks to save before it works on the saved version', async () => {
    open();
    await loaded();
    await press('Add text');
    await tab('Checks');
    expect(await screen.findByText(/^Save the timeline to check it/)).toBeInTheDocument();
    await tab('Export');
    expect(screen.getByText(/^Save the timeline first: the export/)).toBeInTheDocument();
  });
});

describe('The variant form', () => {
  it('can be closed', async () => {
    open();
    await loaded();
    await press('Make a variant');
    await press('Cancel', await screen.findByRole('dialog', { name: 'Make a variant' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

describe('Odd reels', () => {
  it('opens one without a version, and cuts nothing when nothing is picked', async () => {
    open({ reel: reel('r1', { revision: undefined }) });
    await loaded();
    expect(screen.getByText('Version 0')).toBeInTheDocument();
    await press('Split at playhead');
    await dismiss('Select a clip and put the playhead inside it to cut it.');
  });
});

describe("The studio's keys", () => {
  const key = (k: string, more: KeyboardEventInit = {}, at: Element = document.body) => fireEvent.keyDown(at, { key: k, ...more });

  it('plays, edits, saves and goes back and forth by key', async () => {
    const saved = detail({ timeline: brief() });
    const { api } = open({ timeline: brief() }, { [`PUT ${R}/r1/timeline`]: saved });
    await loaded();
    // Nothing to do yet: no clip picked, nothing changed.
    key('Delete');
    key('s', { ctrlKey: true });
    key('z', { ctrlKey: true });
    key('y', { ctrlKey: true });
    expect(api.to(`PUT ${R}/r1/timeline`)).toHaveLength(0);
    key(' ');
    expect(screen.getByRole('button', { name: 'Pause' })).toBeInTheDocument();
    key(' ');
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
    await userEvent.click(block('Walk'));
    (document.activeElement as HTMLElement).blur();
    key('Backspace');
    expect(screen.queryByRole('button', { name: 'Clip Walk' })).toBeNull();
    key('z', { metaKey: true });
    expect(await loaded()).toBeInTheDocument();
    key('z', { ctrlKey: true, shiftKey: true });
    expect(screen.queryByRole('button', { name: 'Clip Walk' })).toBeNull();
    key('z', { ctrlKey: true });
    key('y', { ctrlKey: true });
    expect(screen.queryByRole('button', { name: 'Clip Walk' })).toBeNull();
    // Saving works even from a field.
    key('s', { ctrlKey: true }, screen.getByRole('combobox', { name: 'Status' }));
    await waitFor(() => expect(api.to(`PUT ${R}/r1/timeline`)).toHaveLength(1));
  });

  it('splits at the playhead, and leaves keys to what they were pressed in', async () => {
    open({ timeline: brief() });
    await loaded();
    key('s');
    expect(await screen.findByText('Select a clip and put the playhead inside it to cut it.')).toBeInTheDocument();
    key(' ', {}, screen.getByRole('button', { name: 'Play' }));
    key(' ', { altKey: true });
    key('q');
    key('q', { ctrlKey: true });
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
  });
});
