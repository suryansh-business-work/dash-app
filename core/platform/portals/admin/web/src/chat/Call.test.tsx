import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import type { Call } from './api.ts';
import { definition, owner } from '../fixtures.ts';
import { call, CHAT, FakePeer, overview, stubMedia, tell } from './fakes.ts';
import { TeamCalls } from './TeamCalls.tsx';

const SCREEN = `POST ${CHAT}/calls/k1/screen`;
const live = (over: Partial<Call> = {}) => call({ status: 'live', by: 'owner@acme.com', joined: ['owner@acme.com', 'asha@acme.com'], video: false, ...over });
const base = (video = false, over = {}) => ({
  [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [call({ status: 'ended', video })], ice: [] },
  [`POST ${CHAT}/calls`]: live({ video, joined: ['owner@acme.com'], status: 'ringing' }), [`POST ${CHAT}/calls/k1/signal`]: { sent: true },
  [`POST ${CHAT}/calls/k1/leave`]: live({ status: 'ended' }), [SCREEN]: live({ video, sharing: 'owner@acme.com' }), ...over,
});
/** In a call with Asha. */
const talking = async (video = false) => {
  renderPage(<TeamCalls title="Team calls" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: 'Call again' }));
  await screen.findByRole('dialog', { name: 'Ringing…' });
  tell('admin.call', { type: 'joined', call: live({ video }), email: 'asha@acme.com' });
  await waitFor(() => expect(FakePeer.all[0]?.local).toBeTruthy());
  return FakePeer.all[0]!;
};

beforeEach(() => { stubEventSource(); });

describe('sharing the screen', () => {
  it('shows it to everyone in an audio call, also to who joins later, until the browser stops it', async () => {
    const media = stubMedia();
    const api = mockApi(base());
    const pc = await talking();
    expect(pc.picture.sender.track).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Share screen' }));
    expect(await screen.findByLabelText('Your screen')).toBeInTheDocument();
    const shown = media.streams[1]!.tracks[0]!;
    await waitFor(() => expect(pc.picture.sender.track).toBe(shown));
    expect(api.to(SCREEN)[0]?.body).toEqual({ on: true });
    tell('admin.call', { type: 'screen', call: live({ sharing: 'owner@acme.com' }), email: 'owner@acme.com' });
    expect(await screen.findByText('You show your screen.')).toBeInTheDocument();
    tell('admin.call', { type: 'joined', call: live({ sharing: 'owner@acme.com' }), email: 'ravi@acme.com' });
    await waitFor(() => expect(FakePeer.all[1]?.picture.sender.track).toBe(shown));

    act(() => shown.onended!());
    await waitFor(() => expect(api.to(SCREEN)[1]?.body).toEqual({ on: false }));
    expect(pc.picture.sender.track).toBeNull();
    expect(shown.stopped).toBe(true);
    expect(screen.queryByLabelText('Your screen')).not.toBeInTheDocument();
  });

  it('gives the camera back in a video call, and lets go when hanging up', async () => {
    const media = stubMedia();
    const api = mockApi(base(true));
    const pc = await talking(true);
    const camera = media.streams[0]!.tracks[1]!;
    expect(pc.picture.sender.track).toBe(camera);
    await userEvent.click(screen.getByRole('button', { name: 'Share screen' }));
    await waitFor(() => expect(pc.picture.sender.track).toBe(media.streams[1]!.tracks[0]));
    api.set(SCREEN, { status: 500, body: { error: 'Database down' } });
    await userEvent.click(screen.getByRole('button', { name: 'Stop sharing' }));
    expect(await screen.findByText('Database down')).toBeInTheDocument();
    expect(pc.picture.sender.track).toBe(camera);
    api.set(SCREEN, live({ video: true, sharing: 'owner@acme.com' }));
    await userEvent.click(screen.getByRole('button', { name: 'Share screen' }));
    await screen.findByLabelText('Your screen');
    await userEvent.click(screen.getByRole('button', { name: 'Hang up' }));
    await waitFor(() => expect(media.streams[2]!.tracks[0]!.stopped).toBe(true));
  });

  it('waits while someone else shows theirs, and says why it cannot start', async () => {
    const media = stubMedia();
    mockApi(base(false, { [SCREEN]: { status: 409, body: { error: 'Someone else shows their screen. Ask them to stop first.' } } }));
    await talking();
    await userEvent.click(screen.getByRole('button', { name: 'Share screen' }));
    expect(await screen.findByText(/Ask them to stop first/)).toBeInTheDocument();
    expect(media.streams[1]!.tracks[0]!.stopped).toBe(true);
    media.getDisplayMedia.mockRejectedValue(new DOMException('no', 'NotAllowedError'));
    await userEvent.click(screen.getByRole('button', { name: 'Share screen' }));
    expect(screen.queryByText('no')).not.toBeInTheDocument();
    FakePeer.all[0]!.ontrack!({ streams: [{ id: 'remote' }] });
    tell('admin.call', { type: 'screen', call: live({ sharing: 'asha@acme.com' }), email: 'asha@acme.com' });
    expect(await screen.findByText('Asha shows their screen.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Share screen' })).toBeDisabled();
  });

  it('can be shown by whoever answered an audio call', async () => {
    const media = stubMedia();
    mockApi(base(false, { [`POST ${CHAT}/calls/k1/join`]: live({ by: 'asha@acme.com' }) }));
    renderPage(<TeamCalls title="Team calls" />, { definition, session: owner });
    await screen.findByRole('table', { name: 'Your calls' });
    tell('admin.call', { type: 'ring', call: call({ video: false }) });
    await userEvent.click(await screen.findByRole('button', { name: 'Answer' }));
    await screen.findByRole('dialog', { name: 'In a call with Asha' });
    tell('admin.call', { type: 'signal', callId: 'k1', from: 'asha@acme.com', kind: 'offer', data: { type: 'offer', sdp: 'o' } });
    await waitFor(() => expect(FakePeer.all[0]?.picture?.direction).toBe('sendrecv'));
    await userEvent.click(screen.getByRole('button', { name: 'Share screen' }));
    await waitFor(() => expect(FakePeer.all[0]!.picture.sender.track).toBe(media.streams[1]!.tracks[0]));
  });

  it('is not offered where the browser cannot', async () => {
    const media = stubMedia();
    Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia: media.getUserMedia }, configurable: true });
    mockApi(base());
    await talking();
    expect(screen.queryByRole('button', { name: 'Share screen' })).not.toBeInTheDocument();
  });
});
