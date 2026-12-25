import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import type { Call, LiveRecording } from './api.ts';
import { call, CHAT, FakePeer, FakeRecorder, FakeSound, FakeStream, FakeTrack, overview, recording, stubMedia, stubRecorder, stubUploads, tell } from './fakes.ts';
import { TeamCalls } from './TeamCalls.tsx';

const ACT = `POST ${CHAT}/calls/k1/recording`;
const [ME, ASHA] = ['owner@acme.com', 'asha@acme.com'];
const rec = (over: Partial<LiveRecording> = {}): LiveRecording => ({ id: 'r1', by: ME, status: 'asking', agreed: [ME], refusedBy: null, ...over });
const live = (over: Partial<Call> = {}) => call({ status: 'live', by: ME, joined: [ME, ASHA], video: false, ...over });
const base = (over = {}) => ({
  [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [call({ status: 'ended', video: false })], ice: [] }, [`POST ${CHAT}/calls`]: live(),
  [`POST ${CHAT}/calls/k1/signal`]: { sent: true }, [`POST ${CHAT}/calls/k1/leave`]: live({ status: 'ended' }), [ACT]: live(), ...over,
});
const now = (r: LiveRecording, over: Partial<Call> = {}) => tell('admin.call', { type: 'recording', call: live({ recording: r, ...over }), email: ME });
const talk = async () => {
  const view = renderPage(<TeamCalls title="Team calls" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: 'Call again' }));
  await screen.findByRole('dialog', { name: 'In a call with Asha' });
  return view;
};

beforeEach(() => { stubEventSource(); stubRecorder(); localStorage.clear(); });
afterEach(() => { vi.unstubAllGlobals(); });

describe('recording a call', () => {
  it('starts when everyone agreed, waits for who joins, and sends the sound of all when it is stopped', async () => {
    const media = stubMedia();
    const sent = stubUploads({ body: recording() });
    const api = mockApi(base());
    await talk();
    tell('admin.call', { type: 'joined', call: live(), email: ASHA });
    await waitFor(() => expect(FakePeer.all[0]?.local).toBeTruthy());
    await userEvent.click(screen.getByRole('button', { name: 'Ask to record the sound' }));
    expect(api.to(ACT)[0]?.body).toEqual({ action: 'ask' });
    now(rec());
    expect(await screen.findByText('Nothing is recorded until everyone agrees. Waiting for Asha.')).toBeInTheDocument();
    expect(FakeRecorder.all).toHaveLength(0);

    now(rec({ status: 'on', agreed: [ME, ASHA] }));
    expect(await screen.findByText('The sound of this call is being recorded.')).toBeInTheDocument();
    const recorder = FakeRecorder.all[0]!;
    expect(recorder.options).toEqual({ audioBitsPerSecond: 32_000 });
    const mixed = () => FakeSound.all[0]!.heard.map((s) => (s as FakeStream).tracks[0]!);
    expect(mixed()).toEqual([media.streams[0]!.tracks[0]]);
    const theirs = new FakeStream([new FakeTrack('audio'), new FakeTrack('video')]);
    act(() => FakePeer.all[0]!.ontrack!({ streams: [theirs] }));
    await waitFor(() => expect(mixed()).toEqual([media.streams[0]!.tracks[0], theirs.tracks[0]]));
    // Another microphone is heard too.
    await userEvent.click(screen.getByRole('button', { name: 'Devices' }));
    await userEvent.click(await screen.findByRole('combobox', { name: 'Microphone' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Desk microphone' }));
    await waitFor(() => expect(mixed()).toHaveLength(3));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Microphone, camera and speaker' })).getByRole('button', { name: 'Close' }));

    now(rec({ status: 'asking', agreed: [ME, ASHA] }), { joined: [ME, ASHA, 'ravi@acme.com'] });
    await waitFor(() => expect(recorder.state).toBe('paused'));
    now(rec({ status: 'on', agreed: [ME, ASHA, 'ravi@acme.com'] }));
    await waitFor(() => expect(recorder.state).toBe('recording'));
    await userEvent.click(await screen.findByRole('button', { name: 'Stop recording' }));
    expect(api.to(ACT)[1]?.body).toEqual({ action: 'stop' });
    now(rec({ status: 'done', agreed: [ME, ASHA] }));
    expect(await screen.findByText('The recording is kept. Find it in Team calls.')).toBeInTheDocument();
    expect(sent).toHaveLength(1);
    expect(sent[0]!.name).toBe('call.webm');
    expect(sent[0]!.url).toMatch(/\/recordings\/r1\/file\?seconds=[\d.]+&peaks=/);
    expect(FakeSound.all[0]!.closed).toBe(true);
    expect(screen.getByRole('button', { name: 'Ask to record the sound' })).toBeInTheDocument();
  }, 15_000);

  it('asks for the own consent, and says who does not want it', async () => {
    stubMedia();
    const api = mockApi(base());
    await talk();
    const asked = rec({ by: ASHA, agreed: [ASHA] });
    now(asked);
    expect(await screen.findByText(/Asha wants to record the sound of this call/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Do not record after all|Stop recording/ })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'I agree' }));
    api.set(ACT, { status: 409, body: { error: 'Nobody records this call now.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Do not record me' }));
    expect(api.to(ACT).map((c) => c.body)).toEqual([{ action: 'agree' }, { action: 'refuse' }]);
    expect(await screen.findByText('Nobody records this call now.')).toBeInTheDocument();
    now({ ...asked, status: 'on', agreed: [ASHA, ME] });
    expect(await screen.findByRole('button', { name: 'Stop recording' })).toBeInTheDocument();
    expect(FakeRecorder.all).toHaveLength(0);
    now(rec({ status: 'refused', refusedBy: ASHA }));
    expect(await screen.findByText('Asha does not want to be recorded. Nothing is recorded now.')).toBeInTheDocument();
  });

  it('ends with the call, also with the page, and says when the sound could not be kept', async () => {
    stubMedia();
    const sent = stubUploads({ status: 500, body: { error: 'Disk full' } });
    mockApi(base());
    const view = await talk();
    now(rec({ status: 'on', agreed: [ME, ASHA] }));
    await waitFor(() => expect(FakeRecorder.all).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Hang up' }));
    expect(await screen.findByText('The recording could not be kept: Disk full')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Call again' }));
    await screen.findByRole('dialog', { name: 'In a call with Asha' });
    now(rec({ id: 'r2', status: 'on', agreed: [ME, ASHA] }));
    await waitFor(() => expect(FakeRecorder.all).toHaveLength(2));
    view.unmount();
    await waitFor(() => expect(sent).toHaveLength(2));
  });

  it('tells the others when it ends by itself', async () => {
    stubMedia();
    stubUploads({ body: recording() });
    const api = mockApi(base({ [ACT]: { status: 409, body: { error: 'Over' } } }));
    await talk();
    now(rec({ status: 'on', agreed: [ME, ASHA] }));
    await waitFor(() => expect(FakeRecorder.all).toHaveLength(1));
    act(() => FakeRecorder.all[0]!.stop());
    await waitFor(() => expect(api.to(ACT)[0]?.body).toEqual({ action: 'stop' }));
    expect(await screen.findByText('The recording is kept. Find it in Team calls.')).toBeInTheDocument();
  });

  it('is not offered where the browser cannot record', async () => {
    stubMedia();
    vi.stubGlobal('MediaRecorder', undefined);
    mockApi(base());
    await talk();
    expect(screen.queryByRole('button', { name: 'Ask to record the sound' })).not.toBeInTheDocument();
  });
});

describe('recordings of a call', () => {
  const ONE = `GET ${CHAT}/recordings/r1`;
  const show = async (over: Parameters<typeof recording>[0], routes = {}, manages = false) => {
    const kept = recording(over);
    const items = [call({ status: 'ended', recordings: [kept] })];
    const api = mockApi({ ...base(), [`GET ${CHAT}`]: overview({ manages }), [`GET ${CHAT}/calls`]: { items, ice: [] }, ...routes });
    renderPage(<TeamCalls title="Team calls" />, { definition, session: owner });
    await screen.findByRole('table', { name: 'Your calls' });
    return api;
  };

  it('are heard and read, and the words copied', async () => {
    const lines = [{ at: 1000, text: 'Hello', speaker: '1' }, { at: 62_000, text: 'Bye', speaker: '' }];
    const api = await show({}, { [ONE]: { ...recording(), lines } });
    expect(await screen.findByRole('group', { name: 'Recording' })).toBeInTheDocument();
    expect(document.querySelector('audio')).toHaveAttribute('src', `${CHAT}/recordings/r1/sound`);
    await userEvent.click(screen.getByRole('button', { name: 'What was said' }));
    expect(await screen.findByText('[0:01] Speaker 1: Hello')).toBeInTheDocument();
    const write = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: write }, configurable: true });
    await userEvent.click(screen.getByRole('button', { name: 'Copy the words' }));
    expect(write).toHaveBeenCalledWith('[0:01] Speaker 1: Hello\n[1:02] Bye');
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(ONE, { ...recording(), lines: [] });
    await userEvent.click(screen.getByRole('button', { name: 'What was said' }));
    expect(await screen.findByText('Nobody said anything that could be written down.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(ONE, { status: 404, body: { error: 'This recording is gone.' } });
    await userEvent.click(screen.getByRole('button', { name: 'What was said' }));
    expect(await screen.findByText('This recording is gone.')).toBeInTheDocument();
  });

  it('are written down again when that failed, and the page hears when it is done', async () => {
    const AGAIN = `POST ${CHAT}/recordings/r1/words`;
    const api = await show({ by: ASHA, words: 'failed', why: 'No speech service is connected.' }, { [AGAIN]: { status: 500, body: { error: 'Busy' } } });
    expect(await screen.findByText('Not written down: No speech service is connected.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Busy')).toBeInTheDocument();
    api.set(`GET ${CHAT}/calls`, { items: [call({ status: 'ended', recordings: [recording({ words: 'writing' })] })], ice: [] });
    tell('admin.call', { type: 'recorded', callId: 'k1' });
    expect(await screen.findByText('What was said is being written down…')).toBeInTheDocument();
  });

  it('are deleted after a question, and say by whom', async () => {
    const DELETE = `DELETE ${CHAT}/recordings/r1`;
    const api = await show({ by: ASHA }, { [DELETE]: { deleted: 'r1' } }, true);
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(DELETE)).toHaveLength(0);
    api.set(`GET ${CHAT}/calls`, { items: [call({ status: 'ended', recordings: [recording({ deletedBy: ME })] })], ice: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Recording deleted by Olga')).toBeInTheDocument();
    expect(await screen.findByText('Recording deleted.')).toBeInTheDocument();
  });
});
