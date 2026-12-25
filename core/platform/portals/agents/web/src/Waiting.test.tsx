import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { API, FakeStream, renderAt, waiting, waits } from './fixtures.tsx';
import { AlertSwitches, readAlerts, WaitingBell } from './Waiting.tsx';

const WAITING = `GET ${API}/waiting-chats`;
const KEY = 'dashapp.agents.alerts';

/** Stand-ins for the browser's sound and notices (jsdom has neither). */
const played: number[] = [];
const closed = vi.fn();
class FakeAudio {
  currentTime = 0;
  destination = {};
  close = closed;
  createGain = () => ({ gain: { value: 0 }, connect: () => {} });
  createOscillator = () => {
    const note = { frequency: { value: 0 }, connect: () => {}, start: () => { played.push(note.frequency.value); }, stop: () => { queueMicrotask(() => note.onended?.()); }, onended: undefined as (() => void) | undefined };
    return note;
  };
}
class FakeNotice {
  static all: FakeNotice[] = [];
  static permission = 'granted';
  static requestPermission = vi.fn(async () => FakeNotice.permission);
  onclick: (() => void) | null = null;
  constructor(readonly title: string, readonly options: NotificationOptions) { FakeNotice.all.push(this); }
}

beforeEach(() => {
  FakeStream.all = [];
  FakeNotice.all = [];
  FakeNotice.permission = 'granted';
  played.length = 0;
  closed.mockClear();
  localStorage.clear();
  vi.stubGlobal('EventSource', FakeStream);
});
afterEach(() => vi.unstubAllGlobals());

const tell = (data: unknown) => FakeStream.all[0]!.tell('agents.chat', data);

describe('the bell of who waits', () => {
  it('lists them with why, and remembers what was seen', async () => {
    const api = mockApi({ [WAITING]: waiting([waits(), waits({ id: 'c2', name: '', why: 'message', note: '', new: false }), waits({ id: 'c3', name: 'Mira', why: '' })]) });
    renderAt(<WaitingBell />);
    await userEvent.click(await screen.findByRole('button', { name: 'Notifications, 2 new' }));
    const panel = within(await screen.findByRole('dialog', { name: 'Notifications' }));
    expect(panel.getByText('Ravi waits for a person (new)')).toBeInTheDocument();
    expect(panel.getByText(/A bot gave this chat to a person: Wants a refund/)).toBeInTheDocument();
    expect(panel.getByText('+919876543210 waits for a person').closest('a')).toHaveAttribute('href', '/o/acme/chats?chat=c2');
    expect(panel.getByText(/^Waits for a person: Wants a refund/)).toBeInTheDocument();
    api.set(`PUT ${API}/waiting-chats`, waiting([]));
    await userEvent.click(panel.getByRole('button', { name: 'Mark all as seen' }));
    await waitFor(() => expect(api.to(`PUT ${API}/waiting-chats`)[0]!.body).toEqual({ seenAt: waits().since }));
    await userEvent.click(panel.getByRole('link', { name: 'See all notifications' }));
    expect(screen.getByLabelText('address')).toHaveTextContent('/o/acme/chats?view=waiting');
  });

  it('reads them again and plays a sound when one comes', async () => {
    vi.stubGlobal('AudioContext', FakeAudio);
    vi.stubGlobal('Notification', FakeNotice);
    const api = mockApi({ [WAITING]: waiting([]) });
    renderAt(<WaitingBell />);
    expect(await screen.findByRole('button', { name: 'Notifications' })).toBeInTheDocument();
    api.set(WAITING, waiting());
    tell({ chat: 'c1', waiting: true, rings: true });
    expect(await screen.findByRole('button', { name: 'Notifications, 1 new' })).toBeInTheDocument();
    expect(played).toEqual([660, 880]);
    await waitFor(() => expect(closed).toHaveBeenCalledTimes(1));
    expect(FakeNotice.all).toHaveLength(0);
    tell({ chat: 'c1', waiting: true, rings: false });
    expect(played).toHaveLength(2);
  });

  it('shows a notice of the computer that opens the chat', async () => {
    localStorage.setItem(KEY, '{"sound":false,"desktop":true}');
    vi.stubGlobal('Notification', FakeNotice);
    const assign = vi.fn();
    vi.stubGlobal('location', { ...window.location, assign });
    vi.spyOn(window, 'focus').mockImplementation(() => {});
    const api = mockApi({ [WAITING]: waiting() });
    renderAt(<WaitingBell />);
    await screen.findByRole('button', { name: 'Notifications, 1 new' });
    tell({ chat: 'c1', waiting: true, rings: true });
    await waitFor(() => expect(FakeNotice.all).toHaveLength(1));
    expect([FakeNotice.all[0]!.title, FakeNotice.all[0]!.options]).toEqual(['Ravi waits for a person', { body: 'A bot gave this chat to a person: Wants a refund', tag: 'c1' }]);
    FakeNotice.all[0]!.onclick!();
    expect(assign).toHaveBeenCalledWith('/o/acme/chats?chat=c1');
    // Somebody answered before the list was read, or it cannot be read.
    const before = api.to(WAITING).length;
    tell({ chat: 'gone', waiting: true, rings: true });
    await waitFor(() => expect(api.to(WAITING).length).toBeGreaterThan(before + 1));
    api.set(WAITING, { status: 500, body: { error: 'Try later' } });
    tell({ chat: 'c1', waiting: true, rings: true });
    await screen.findByRole('button', { name: /Notifications/ });
    expect(FakeNotice.all).toHaveLength(1);
  });

  it('stays silent in a browser without sound', async () => {
    mockApi({ [WAITING]: waiting([]) });
    renderAt(<WaitingBell />);
    await screen.findByRole('button', { name: 'Notifications' });
    tell({ chat: 'c1', waiting: true, rings: true });
    expect(played).toHaveLength(0);
  });
});

describe('the switches', () => {
  it('keep the choice in this browser', async () => {
    vi.stubGlobal('Notification', FakeNotice);
    renderAt(<AlertSwitches />);
    await userEvent.click(screen.getByRole('switch', { name: 'Sound when a chat waits' }));
    await userEvent.click(screen.getByRole('switch', { name: 'Desktop notice' }));
    await waitFor(() => expect(readAlerts()).toEqual({ sound: false, desktop: true }));
    await userEvent.click(screen.getByRole('switch', { name: 'Desktop notice' }));
    await waitFor(() => expect(readAlerts()).toEqual({ sound: false, desktop: false }));
  });

  it('say when the browser refuses', async () => {
    vi.stubGlobal('Notification', FakeNotice);
    FakeNotice.permission = 'denied';
    renderAt(<AlertSwitches />);
    await userEvent.click(screen.getByRole('switch', { name: 'Desktop notice' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('This browser does not allow notices');
    expect(screen.getByRole('switch', { name: 'Desktop notice' })).not.toBeChecked();
  });

  it('leave out what the browser cannot do, and a broken choice counts as none', () => {
    localStorage.setItem(KEY, 'no');
    renderAt(<AlertSwitches />);
    expect(screen.getByRole('switch', { name: 'Sound when a chat waits' })).toBeChecked();
    expect(screen.queryByRole('switch', { name: 'Desktop notice' })).not.toBeInTheDocument();
  });
});
