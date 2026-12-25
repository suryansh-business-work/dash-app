import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import { DeviceDialog } from './DeviceDialog.tsx';
import { keepChoice, playThrough, qualityOf, readChoice } from './devices.ts';
import { call, CHAT, FakePeer, FakeSound, overview, stubMedia, stubRecorder, tell } from './fakes.ts';
import { TeamCalls } from './TeamCalls.tsx';

const NAME = 'Microphone, camera and speaker';
const show = () => {
  const onClose = vi.fn();
  return { onClose, ...renderPage(<DeviceDialog onClose={onClose} />, { definition, session: owner }) };
};
const pick = async (label: string, option: string) => {
  await userEvent.click(await screen.findByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
/** jsdom has no way to choose a speaker; most browsers do. */
const withSpeakers = () => {
  const setSinkId = vi.fn(async () => undefined);
  Object.defineProperty(HTMLMediaElement.prototype, 'setSinkId', { value: setSinkId, configurable: true });
  return setSinkId;
};

beforeEach(() => { stubEventSource(); stubRecorder(); localStorage.clear(); });
afterEach(() => { delete (HTMLMediaElement.prototype as unknown as Record<string, unknown>).setSinkId; vi.restoreAllMocks(); });

describe('the choice of devices', () => {
  it('is kept in the browser, and is the default when what is kept cannot be read', async () => {
    expect(readChoice()).toEqual({ microphone: '', camera: '', speaker: '' });
    localStorage.setItem('dashapp.call-devices', 'no json');
    expect(readChoice().camera).toBe('');
    stubMedia();
    mockApi({});
    const { onClose } = show();
    await pick('Microphone', 'Desk microphone');
    await pick('Camera', 'Front camera');
    await pick('Speaker', 'Headset');
    expect(readChoice()).toEqual({ microphone: 'mic-1', camera: 'cam-1', speaker: 'out-1' });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('keeps a device that is unplugged, names one without a name, and says when they cannot be listed', async () => {
    keepChoice({ microphone: 'gone', camera: '', speaker: '' });
    const media = stubMedia();
    mockApi({});
    const { unmount } = show();
    await userEvent.click(await screen.findByRole('combobox', { name: 'Microphone' }));
    expect(await screen.findByRole('option', { name: 'Chosen before, not plugged in' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Device 2' })).toBeInTheDocument();
    unmount();
    media.enumerateDevices.mockRejectedValue(new Error('Not allowed here'));
    show();
    expect(await screen.findByText('Not allowed here')).toBeInTheDocument();
  });

  it('tests the microphone with its loudness, then the camera, and lets go of each', async () => {
    keepChoice({ microphone: 'mic-1', camera: '', speaker: '' });
    const media = stubMedia();
    mockApi({});
    const { unmount } = show();
    await userEvent.click(await screen.findByRole('button', { name: 'Test the microphone' }));
    expect(media.getUserMedia).toHaveBeenCalledWith({ audio: { deviceId: { ideal: 'mic-1' } }, video: false });
    await waitFor(() => expect(screen.getByRole('progressbar', { name: 'How loud you are' })).toHaveAttribute('aria-valuenow', '50'));
    await userEvent.click(screen.getByRole('button', { name: 'Test the camera' }));
    expect(await screen.findByLabelText('What your camera sees')).toBeInTheDocument();
    expect(media.streams[0]!.tracks[0]!.stopped).toBe(true);
    expect(FakeSound.all[0]!.closed).toBe(true);
    await userEvent.click(screen.getByRole('button', { name: 'Stop the test' }));
    expect(media.streams[1]!.tracks[0]!.stopped).toBe(true);
    media.getUserMedia.mockRejectedValueOnce(new Error('Permission denied'));
    await userEvent.click(screen.getByRole('button', { name: 'Test the camera' }));
    expect(await screen.findByText('Permission denied')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Test the camera' }));
    await screen.findByLabelText('What your camera sees');
    unmount();
    expect(media.streams[2]!.tracks[0]!.stopped).toBe(true);
  });

  it.each([['Test the microphone'], ['Test the camera']])('turns off what is allowed only after the window closed: %s', async (name) => {
    const media = stubMedia();
    const ask = media.getUserMedia.getMockImplementation()!;
    let allow = () => {};
    media.getUserMedia.mockImplementation(async (what) => { await new Promise<void>((done) => { allow = done; }); return ask(what); });
    mockApi({});
    const { unmount } = show();
    await userEvent.click(await screen.findByRole('button', { name }));
    unmount();
    await act(async () => allow());
    await waitFor(() => expect(media.streams[0]!.tracks[0]!.stopped).toBe(true));
  });

  it('plays a sound through the chosen speaker, and stops by itself', async () => {
    keepChoice({ microphone: '', camera: '', speaker: 'out-1' });
    const setSinkId = withSpeakers();
    stubMedia();
    mockApi({});
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
    vi.spyOn(HTMLMediaElement.prototype, 'pause').mockReturnValue();
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Play a sound' }));
    await waitFor(() => expect(play).toHaveBeenCalledOnce());
    expect(setSinkId).toHaveBeenCalledWith('out-1');
    expect(FakeSound.all[0]!.tones[0]!.started).toBe(1);
    expect(await screen.findByRole('button', { name: 'Play a sound' }, { timeout: 2000 })).toBeInTheDocument();
    expect(FakeSound.all[0]!.closed).toBe(true);
  });

  it('plays anyway where a speaker cannot be chosen', async () => {
    await expect(playThrough(document.createElement('audio'), 'out-1')).resolves.toBeUndefined();
  });
});

describe('devices in a call', () => {
  const live = call({ status: 'live', by: 'owner@acme.com', joined: ['owner@acme.com', 'asha@acme.com'] });
  const talk = async (video: boolean) => {
    mockApi({
      [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [call({ status: 'ended', video })], ice: [] }, [`POST ${CHAT}/calls`]: { ...live, video },
      [`POST ${CHAT}/calls/k1/signal`]: { sent: true },
    });
    renderPage(<TeamCalls title="Team calls" />, { definition, session: owner });
    await userEvent.click(await screen.findByRole('button', { name: 'Call again' }));
    await screen.findByRole('dialog', { name: /In a call/ });
    tell('admin.call', { type: 'joined', call: { ...live, video }, email: 'asha@acme.com' });
    await waitFor(() => expect(FakePeer.all[0]?.local).toBeTruthy());
    act(() => FakePeer.all[0]!.ontrack!({ streams: [{ id: 'remote' }] }));
    return FakePeer.all[0]!;
  };

  it('change without a break: the others get the new microphone and camera, still muted when it was', async () => {
    const media = stubMedia();
    const setSinkId = withSpeakers();
    const pc = await talk(true);
    await userEvent.click(screen.getByRole('button', { name: 'Mute' }));
    await userEvent.click(screen.getByRole('button', { name: 'Devices' }));
    await screen.findByRole('dialog', { name: NAME });
    await pick('Microphone', 'Desk microphone');
    await waitFor(() => expect(pc.lines[0]!.sender.track).toBe(media.streams[1]!.tracks[0]));
    expect(media.streams[1]!.tracks[0]!.enabled).toBe(false);
    await pick('Camera', 'Front camera');
    await waitFor(() => expect(pc.lines[1]!.sender.track).toBe(media.streams[2]!.tracks[0]));
    setSinkId.mockRejectedValueOnce(new Error('No such speaker'));
    await pick('Speaker', 'Headset');
    expect(await screen.findByText('No such speaker')).toBeInTheDocument();
    media.getUserMedia.mockRejectedValue(new Error('In use'));
    await pick('Microphone', 'Device 2');
    expect(await screen.findByText('In use')).toBeInTheDocument();
    expect(pc.lines[0]!.sender.track).toBe(media.streams[1]!.tracks[0]);
  });

  it('change before a call too, and a camera chosen in an audio call waits for the next video call', async () => {
    const media = stubMedia();
    await talk(false);
    await userEvent.click(screen.getByRole('button', { name: 'Devices' }));
    await pick('Camera', 'Front camera');
    expect(media.getUserMedia).toHaveBeenCalledOnce();
    await userEvent.click(within(screen.getByRole('dialog', { name: NAME })).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: NAME })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: NAME, hidden: true }));
    await pick('Microphone', 'Desk microphone');
    expect(readChoice()).toMatchObject({ camera: 'cam-1', microphone: 'mic-1' });
  });

  it('shows how good the connection to each person is', async () => {
    stubMedia();
    const pc = await talk(false);
    pc.stats = [{ type: 'candidate-pair', state: 'succeeded', currentRoundTripTime: 0.05 }];
    expect(await screen.findByText('Good connection', {}, { timeout: 5000 })).toBeInTheDocument();
    pc.stats = [{ type: 'candidate-pair', state: 'succeeded', currentRoundTripTime: 0.9 }];
    expect(await screen.findByText('Poor connection', {}, { timeout: 5000 })).toBeInTheDocument();
  }, 15_000);
});

describe('qualityOf', () => {
  const pair = (seconds: number) => ({ type: 'candidate-pair', state: 'succeeded', currentRoundTripTime: seconds });
  const zero = { lost: 0, got: 0 };
  it('looks at the time an answer takes and at what was lost since the last look', () => {
    expect(qualityOf([{ type: 'candidate-pair', state: 'waiting' }], zero).quality).toBeNull();
    expect(qualityOf([pair(0.1), { type: 'inbound-rtp' }], zero).quality).toBe('good');
    expect(qualityOf([pair(0.3)], zero).quality).toBe('fair');
    const lossy = [pair(0.1), { type: 'inbound-rtp', packetsLost: 20, packetsReceived: 80 }];
    expect(qualityOf(lossy, zero)).toEqual({ quality: 'poor', counts: { lost: 20, got: 80 } });
    expect(qualityOf(lossy, { lost: 20, got: 0 }).quality).toBe('good');
  });
});
