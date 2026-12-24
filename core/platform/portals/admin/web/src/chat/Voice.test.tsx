import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import { CHAT, FakeRecorder, message, overview, stubMedia, stubRecorder, stubUploads, thread } from './fakes.ts';
import { TeamChat } from './TeamChat.tsx';

const SEND = `POST ${CHAT}/threads/c-1/messages`;
const note = { id: 'v1', name: 'voice-note.webm', mime: 'audio/webm', size: 900, voice: { seconds: 12, peaks: [5, 60, 100, 20] } };
const page = (messages = [message()]) => ({ thread: thread(), messages, pinned: [], more: false, marks: [] });
const base = (over = {}) => ({
  [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [`POST ${CHAT}/threads/c-1/read`]: { read: true },
  [`GET ${CHAT}/threads/c-1/messages`]: page(), ...over,
});
const open = async () => {
  const view = renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: /# sales/ }));
  await screen.findByRole('list', { name: 'Messages' });
  return view;
};

beforeEach(() => { stubEventSource(); });

describe('voice notes', () => {
  it('records one, sends it with its waveform, and lets go of the microphone', async () => {
    const media = stubMedia();
    stubRecorder();
    const api = mockApi(base({ [SEND]: message({ id: 'm9' }) }));
    const sent = stubUploads({ body: note });
    await open();
    await userEvent.click(screen.getByRole('button', { name: 'Voice note' }));
    const going = within(await screen.findByRole('group', { name: 'Recording a voice note' }));
    await waitFor(() => expect(going.getByText('0:00')).toBeInTheDocument());
    await new Promise((done) => { setTimeout(done, 250); });
    await userEvent.click(going.getByRole('button', { name: 'Stop' }));
    expect(await screen.findByRole('group', { name: 'Voice note' })).toBeInTheDocument();
    expect(sent[0]!.name).toBe('voice-note.webm');
    const asked = new URL(sent[0]!.url, 'http://x').searchParams;
    expect(Number(asked.get('seconds'))).toBeGreaterThan(0);
    expect(asked.get('peaks')).toMatch(/^50(,50)*$/);
    expect(media.streams[0]!.tracks[0]!.stopped).toBe(true);
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(SEND)[0]?.body).toEqual({ text: '', replyTo: null, files: ['v1'] }));
  });

  it('throws one away, says when the microphone is refused, and stops when the page closes', async () => {
    stubMedia();
    stubRecorder();
    mockApi(base());
    const sent = stubUploads({ body: note });
    const view = await open();
    await userEvent.click(screen.getByRole('button', { name: 'Voice note' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Discard' }));
    expect(await screen.findByRole('button', { name: 'Voice note' })).toBeInTheDocument();
    expect(sent).toHaveLength(0);
    stubMedia(true);
    await userEvent.click(screen.getByRole('button', { name: 'Voice note' }));
    expect(await screen.findByText('The microphone could not be used: Permission denied')).toBeInTheDocument();
    stubMedia();
    await userEvent.click(screen.getByRole('button', { name: 'Voice note' }));
    await screen.findByRole('button', { name: 'Stop' });
    view.unmount();
    await act(async () => {});
    expect(FakeRecorder.all.at(-1)!.state).toBe('inactive');
  });

  it('plays, jumps and changes speed', async () => {
    mockApi(base({ [`GET ${CHAT}/threads/c-1/messages`]: { ...page([message({ text: '', files: [note] })]), pinned: [message({ text: '', files: [note] })] } }));
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
    const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockReturnValue();
    await open();
    const player = within(await screen.findByRole('group', { name: 'Voice note' }));
    expect(screen.getByText('Asha: Voice note')).toBeInTheDocument();
    const sound = document.querySelector('audio')!;
    expect(sound).toHaveAttribute('src', `${CHAT}/files/v1`);
    expect(player.getByText('0:12')).toBeInTheDocument();
    await userEvent.click(player.getByRole('button', { name: 'Play' }));
    expect(play).toHaveBeenCalledOnce();
    fireEvent.play(sound);
    await userEvent.click(player.getByRole('button', { name: 'Pause' }));
    expect(pause).toHaveBeenCalledOnce();
    fireEvent.pause(sound);
    fireEvent.change(player.getByRole('slider', { name: 'Position' }), { target: { value: '6' } });
    expect(sound.currentTime).toBe(6);
    expect(player.getByText('0:06')).toBeInTheDocument();
    fireEvent.timeUpdate(sound);
    fireEvent.ended(sound);
    expect(player.getByText('0:12')).toBeInTheDocument();
    await userEvent.click(player.getByRole('button', { name: 'Speed 1' }));
    expect(sound.playbackRate).toBe(1.5);
    await userEvent.click(player.getByRole('button', { name: 'Speed 1.5' }));
    await userEvent.click(player.getByRole('button', { name: 'Speed 2' }));
    expect(sound.playbackRate).toBe(1);
    play.mockRejectedValue(new Error('No sound'));
    await userEvent.click(player.getByRole('button', { name: 'Play' }));
    expect(await screen.findByText('No sound')).toBeInTheDocument();
  });
});
