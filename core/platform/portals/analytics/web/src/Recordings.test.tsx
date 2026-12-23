import { mockApi } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { API, show, toast } from './fixtures.ts';
import { FramePlayer, Recordings } from './Recordings.tsx';

const frames = [
  { at: '2026-12-02T10:00:00.000Z', file: 'f1' },
  { at: '2026-12-02T10:00:00.010Z', file: 'f2' },
  { at: '2026-12-02T10:00:05.000Z', file: 'f3' },
];
const row = (over = {}) => ({
  id: 'r1', source: 'app', platform: 'android', screens: ['Checkout'], frames: 3, bytes: 2048, started: '2026-12-02T10:00:00Z', ended: '2026-12-02T10:00:05Z', durationMs: 5000, ...over,
});
const LIST = `GET ${API}/recordings`;
const SETTINGS = `PUT ${API}/recordings/settings`;
const WATCH = `POST ${API}/recordings/r1/watch`;
const DELETE = `DELETE ${API}/recordings/r1`;
const page = (items: unknown[], on = true) => ({ total: items.length, page: 1, pageSize: 50, items, settings: { on, days: 7 } });

afterEach(() => vi.useRealTimers());

describe('FramePlayer', () => {
  it('says when there is no frame', () => {
    show(<FramePlayer frames={[]} />);
    expect(screen.getByText('This recording has no frames.')).toBeInTheDocument();
  });

  it('plays frames at their own pace, and starts again from the end', () => {
    vi.useFakeTimers();
    show(<FramePlayer frames={frames} />);
    expect(screen.getByRole('img', { name: 'Frame 1 of 3' })).toHaveAttribute('src', `${API}/recordings/frames/f1`);
    fireEvent.click(screen.getByRole('button', { name: 'Play' }));
    act(() => { vi.advanceTimersByTime(50); });
    expect(screen.getByRole('img', { name: 'Frame 2 of 3' })).toBeInTheDocument();
    act(() => { vi.advanceTimersByTime(1999); });
    expect(screen.getByRole('img', { name: 'Frame 2 of 3' })).toBeInTheDocument();
    act(() => { vi.advanceTimersByTime(1); });
    expect(screen.getByRole('img', { name: 'Frame 3 of 3' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Play' }));
    expect(screen.getByRole('img', { name: 'Frame 1 of 3' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    fireEvent.change(screen.getByRole('slider', { name: 'Frame' }), { target: { value: 2 } });
    expect(screen.getByRole('img', { name: 'Frame 3 of 3' })).toBeInTheDocument();
  });

  it('keeps one frame on a slider', () => {
    show(<FramePlayer frames={frames.slice(0, 1)} />);
    expect(screen.getByRole('slider', { name: 'Frame' })).toHaveAttribute('aria-valuemax', '1');
  });
});

describe('Recordings', () => {
  it('says when recordings are off and none is kept', async () => {
    mockApi({ [LIST]: page([], false) });
    show(<Recordings title="Screen recordings" />);
    expect(await screen.findByText(/Recordings are off/)).toBeInTheDocument();
    expect(screen.getByText('No recording yet.')).toBeInTheDocument();
  });

  it('asks why, opens a recording, deletes it', async () => {
    const api = mockApi({ [LIST]: page([row(), row({ id: 'r2', screens: [] })]), [WATCH]: { recording: row(), frames }, [DELETE]: { deleted: true } });
    show(<Recordings title="Screen recordings" />);
    expect(await screen.findAllByText('2 KB')).toHaveLength(2);
    await userEvent.click(screen.getAllByRole('button', { name: /^Watch the recording of/ })[0]!);
    const dialog = within(await screen.findByRole('dialog', { name: 'Watch this recording' }));
    await userEvent.type(dialog.getByRole('textbox', { name: /Why do you watch it/ }), 'Checkout bug');
    await userEvent.click(dialog.getByRole('button', { name: 'Watch' }));
    expect(await screen.findByRole('img', { name: 'Frame 1 of 3' })).toBeInTheDocument();
    expect(screen.getByText(/^Checkout ·/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Delete this recording?' })).getByRole('button', { name: 'Delete' }));
    await toast('The recording is deleted.');
    expect(api.to(DELETE)).toHaveLength(1);
  });

  it('names a recording by its platform when it saw no screen', async () => {
    mockApi({ [LIST]: page([row({ screens: [] })]), [WATCH]: { recording: row({ screens: [] }), frames } });
    show(<Recordings title="Screen recordings" />);
    await userEvent.click(await screen.findByRole('button', { name: /^Watch the recording of/ }));
    await userEvent.type(await screen.findByRole('textbox', { name: /Why do you watch it/ }), 'Look');
    await userEvent.click(screen.getByRole('button', { name: 'Watch' }));
    expect(await screen.findByText(/^android ·/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText(/^android ·/)).not.toBeInTheDocument();
  });

  it('saves the settings, with errors under the field', async () => {
    const api = mockApi({ [LIST]: page([], false), [SETTINGS]: { on: true, days: 14 } });
    show(<Recordings title="Screen recordings" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Settings' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Screen recordings' }));
    await userEvent.click(dialog.getByRole('switch', { name: /^Take recordings/ }));
    const days = dialog.getByRole('spinbutton', { name: /Days a recording is kept/ });
    await userEvent.clear(days);
    await userEvent.type(days, '31');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText('Keep recordings 1 to 30 days')).toBeInTheDocument();
    await userEvent.clear(days);
    await userEvent.type(days, '14');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await toast('Recordings are on for apps whose users agreed.');
    expect(api.to(SETTINGS)[0]?.body).toEqual({ on: true, days: 14 });
    await userEvent.click(screen.getByRole('button', { name: 'Settings' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save' }));
    await toast('Recordings are off.');
    await userEvent.click(screen.getByRole('button', { name: 'Settings' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
