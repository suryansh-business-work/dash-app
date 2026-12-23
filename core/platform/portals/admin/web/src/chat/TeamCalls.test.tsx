import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { definition, owner } from '../fixtures.ts';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { call, CHAT, FakePeer, overview, stubMedia, tell } from './fakes.ts';
import { length, TeamCalls } from './TeamCalls.tsx';

const LIST = `GET ${CHAT}/calls`;
const START = `POST ${CHAT}/calls`;
const SIGNAL = `POST ${CHAT}/calls/k1/signal`;
const base = (items = [call({ status: 'ended', durationMs: 65_000, by: 'owner@acme.com', video: false })]) => ({
  [`GET ${CHAT}`]: overview(), [LIST]: { items, ice: [{ urls: ['stun:x'] }] },
});
const show = () => renderPage(<TeamCalls title="Team calls" />, { definition, session: owner });
const toast = async (text: string) => {
  const said = (await screen.findByText(text)).closest<HTMLElement>('.MuiAlert-root')!;
  await userEvent.click(said.querySelector('button')!);
};

beforeEach(() => { stubEventSource(); });

describe('length', () => {
  it('says minutes and seconds', () => {
    expect([length(65_000), length(4_000)]).toEqual(['1:05', '0:04']);
  });
});

describe('TeamCalls', () => {
  it('lists calls, and says when there is none or the list fails', async () => {
    mockApi(base([call({ status: 'ended', durationMs: 65_000, by: 'owner@acme.com', video: false }), call({ id: 'k2', status: 'missed' })]));
    const { unmount } = show();
    const table = within(await screen.findByRole('table', { name: 'Your calls' }));
    expect(table.getByText('1:05')).toBeInTheDocument();
    expect(table.getByText('Audio, made by you')).toBeInTheDocument();
    expect(table.getByText('Missed')).toBeInTheDocument();
    expect(table.getAllByText('Asha')).toHaveLength(2);
    unmount();
    mockApi({ ...base([]) });
    const again = show();
    expect(await screen.findByText('No call yet.')).toBeInTheDocument();
    again.unmount();
    mockApi({ [`GET ${CHAT}`]: { status: 403, body: { error: 'Team chat is for the people of the organization.' } }, [LIST]: { status: 403, body: { error: 'Team chat is for the people of the organization.' } } });
    show();
    expect(await screen.findByText('Team chat is for the people of the organization.')).toBeInTheDocument();
  });

  it('calls again, connects to who joins, and hangs up', async () => {
    const media = stubMedia();
    const api = mockApi({ ...base(), [START]: call({ by: 'owner@acme.com', joined: ['owner@acme.com'], video: false }), [SIGNAL]: { sent: true }, [`POST ${CHAT}/calls/k1/leave`]: call({ status: 'ended' }) });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Call again' }));
    expect(await screen.findByRole('dialog', { name: 'Ringing…' })).toBeInTheDocument();
    expect(api.to(START)[0]?.body).toEqual({ thread: 'c-1', video: false });
    expect(screen.getByRole('button', { name: 'Call again', hidden: true })).toBeDisabled();

    tell('admin.call', { type: 'joined', call: call({ status: 'live', by: 'owner@acme.com', joined: ['owner@acme.com', 'asha@acme.com'], video: false }), email: 'asha@acme.com' });
    expect(await screen.findByRole('dialog', { name: 'In a call with Asha' })).toBeInTheDocument();
    await waitFor(() => expect(api.to(SIGNAL)[0]?.body).toEqual({ to: 'asha@acme.com', kind: 'offer', data: { type: 'offer', sdp: 'o' } }));
    const pc = FakePeer.all[0]!;
    expect(pc.config).toEqual({ iceServers: [{ urls: ['stun:x'] }] });
    expect(pc.added).toHaveLength(1);
    pc.onicecandidate!({ candidate: { toJSON: () => ({ candidate: 'c1' }) } });
    pc.onicecandidate!({ candidate: null });
    await waitFor(() => expect(api.to(SIGNAL)).toHaveLength(2));
    tell('admin.call', { type: 'signal', callId: 'k1', from: 'asha@acme.com', kind: 'answer', data: { type: 'answer', sdp: 'a' } });
    tell('admin.call', { type: 'signal', callId: 'k1', from: 'asha@acme.com', kind: 'candidate', data: { candidate: 'c2' } });
    tell('admin.call', { type: 'signal', callId: 'other', from: 'asha@acme.com', kind: 'candidate', data: {} });
    await waitFor(() => expect(pc.candidates).toEqual([{ candidate: 'c2' }]));
    expect(pc.remote).toEqual([{ type: 'answer', sdp: 'a' }]);
    pc.ontrack!({ streams: [{ id: 'remote' }] });
    expect(await screen.findByLabelText('Asha')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Mute' }));
    expect(media.streams[0]!.tracks[0]!.enabled).toBe(false);
    await userEvent.click(screen.getByRole('button', { name: 'Unmute' }));
    expect(screen.queryByRole('button', { name: 'Camera off' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Hang up' }));
    await waitFor(() => expect(api.to(`POST ${CHAT}/calls/k1/leave`)).toHaveLength(1));
    expect(media.streams[0]!.tracks[0]!.stopped).toBe(true);
    expect(pc.closed).toBe(true);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('answers a ring, answers an offer, and ends when the call does', async () => {
    const media = stubMedia();
    const api = mockApi({ ...base(), [`POST ${CHAT}/calls/k1/join`]: call({ status: 'live', joined: ['asha@acme.com', 'owner@acme.com'] }), [SIGNAL]: { sent: true } });
    show();
    await screen.findByRole('table', { name: 'Your calls' });
    tell('admin.call', { type: 'ring', call: call({ by: 'owner@acme.com' }) });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    tell('admin.call', { type: 'ring', call: call() });
    const ring = within(await screen.findByRole('dialog', { name: 'Asha is calling' }));
    expect(ring.getByText('A video call.')).toBeInTheDocument();
    await userEvent.click(ring.getByRole('button', { name: 'Answer' }));
    expect(await screen.findByRole('dialog', { name: 'In a call with Asha' })).toBeInTheDocument();
    expect(media.getUserMedia).toHaveBeenCalledWith({ audio: true, video: true });
    expect(screen.getByLabelText('You')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Camera off' }));
    expect(media.streams[0]!.tracks[1]!.enabled).toBe(false);
    await userEvent.click(screen.getByRole('button', { name: 'Camera on' }));

    tell('admin.call', { type: 'joined', call: call({ status: 'live', joined: ['asha@acme.com', 'owner@acme.com'] }), email: 'owner@acme.com' });
    tell('admin.call', { type: 'signal', callId: 'k1', from: 'asha@acme.com', kind: 'offer', data: { type: 'offer', sdp: 'o' } });
    await waitFor(() => expect(api.to(SIGNAL)[0]?.body).toEqual({ to: 'asha@acme.com', kind: 'answer', data: { type: 'answer', sdp: 'a' } }));
    expect(FakePeer.all).toHaveLength(1);
    tell('admin.call', { type: 'left', call: call({ status: 'live', joined: ['owner@acme.com', 'ravi@acme.com'] }), email: 'asha@acme.com' });
    await waitFor(() => expect(FakePeer.all[0]!.closed).toBe(true));
    tell('admin.call', { type: 'left', call: call({ status: 'ended' }), email: 'ravi@acme.com' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('declines a ring, and lets go of one taken elsewhere', async () => {
    const api = mockApi({ ...base(), [`POST ${CHAT}/calls/k1/decline`]: { status: 500, body: { error: 'Database down' } } });
    show();
    await screen.findByRole('table', { name: 'Your calls' });
    tell('admin.call', { type: 'ring', call: call({ video: false }) });
    const ring = within(await screen.findByRole('dialog', { name: 'Asha is calling' }));
    expect(ring.getByText('An audio call.')).toBeInTheDocument();
    await userEvent.click(ring.getByRole('button', { name: 'Decline' }));
    await toast('Database down');
    expect(api.to(`POST ${CHAT}/calls/k1/decline`)).toHaveLength(1);
    tell('admin.call', { type: 'ring', call: call() });
    await screen.findByRole('dialog', { name: 'Asha is calling' });
    tell('admin.call', { type: 'declined', call: call({ id: 'k9' }) });
    expect(screen.getByRole('dialog', { name: 'Asha is calling' })).toBeInTheDocument();
    tell('admin.call', { type: 'joined', call: call({ status: 'live' }), email: 'ravi@acme.com' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when a call is declined or missed, and when the microphone or a request fails', async () => {
    stubMedia();
    mockApi({ ...base(), [START]: call({ by: 'owner@acme.com', joined: ['owner@acme.com'], video: false }), [SIGNAL]: { status: 500, body: { error: 'No signal' } }, [`POST ${CHAT}/calls/k1/leave`]: { status: 500, body: { error: 'Gone' } } });
    show();
    const again = await screen.findByRole('button', { name: 'Call again' });
    await userEvent.click(again);
    await screen.findByRole('dialog', { name: 'Ringing…' });
    tell('admin.call', { type: 'declined', call: call({ status: 'declined', by: 'owner@acme.com' }), email: 'asha@acme.com' });
    await toast('The call was declined.');
    await userEvent.click(again);
    await screen.findByRole('dialog', { name: 'Ringing…' });
    tell('admin.call', { type: 'left', call: call({ status: 'missed', by: 'owner@acme.com' }), email: 'owner@acme.com' });
    await toast('Nobody answered.');
    await userEvent.click(again);
    await screen.findByRole('dialog', { name: 'Ringing…' });
    tell('admin.call', { type: 'joined', call: call({ status: 'live', by: 'owner@acme.com' }), email: 'asha@acme.com' });
    await toast('No signal');
    await userEvent.click(screen.getByRole('button', { name: 'Hang up' }));
    await toast('Gone');
    stubMedia(true);
    await userEvent.click(again);
    await toast('Permission denied');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('says when a signal cannot be used', async () => {
    stubMedia();
    mockApi({ ...base(), [START]: call({ by: 'owner@acme.com', joined: ['owner@acme.com'] }) });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Call again' }));
    await screen.findByRole('dialog', { name: 'Ringing…' });
    const kept = FakePeer.prototype.addIceCandidate;
    FakePeer.prototype.addIceCandidate = async () => { throw new Error('Bad candidate'); };
    try {
      tell('admin.call', { type: 'signal', callId: 'k1', from: 'asha@acme.com', kind: 'candidate', data: {} });
      await toast('Bad candidate');
    } finally {
      FakePeer.prototype.addIceCandidate = kept;
    }
  });
});
