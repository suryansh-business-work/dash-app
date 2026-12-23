import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { options } from '../fixtures.ts';
import type { JobRow } from './api.ts';
import { LiveTranscription, MAX_MS, PIECE_MS } from './Live.tsx';

vi.setConfig({ testTimeout: 30_000 });

const JOBS = '/api/o/acme/speech/jobs';
const piece = (part: number, more: Partial<JobRow> = {}): JobRow => ({
  id: `p${part}`, name: `live-${part}.webm`, mime: 'audio/webm', size: 10, language: 'auto', heard: 'en', status: 'completed', error: '', durationMs: 10_000,
  provider: 'OpenAI', model: '', attempts: 1, edited: false, session: 's1', part, by: 'olga@acme.com', createdAt: 1, finishedAt: 1, lines: 1, text: `piece ${part}`, ...more,
});

/** A recorder that keeps what it was asked to do; `stop` gives one piece of sound. */
class Recorder {
  static made: Recorder[] = [];
  mimeType = '';
  ondataavailable: ((e: { data: Blob }) => void) | null = null;
  onstop: (() => void) | null = null;
  constructor() { Recorder.made.push(this); }
  start() { /* recording */ }
  stop() {
    this.ondataavailable?.({ data: new Blob(['sound'], { type: 'audio/webm' }) });
    this.onstop?.();
  }
}
const track = { stop: vi.fn() };

function microphone(answer: () => Promise<unknown>) {
  Recorder.made = [];
  vi.stubGlobal('MediaRecorder', Recorder);
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia: vi.fn(answer) }, configurable: true });
}
const page = () => renderPage(<LiveTranscription title="Live transcription" />, options());

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, 'mediaDevices');
});

describe('Live transcription', () => {
  it('records in pieces, sends each, and puts the text together', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    microphone(() => Promise.resolve({ getTracks: () => [track] }));
    const api = mockApi({ [`POST ${JOBS}`]: piece(1), [`GET ${JOBS}`]: { jobs: [], counts: {} } });
    page();
    await userEvent.click(screen.getByLabelText('Language spoken'));
    await userEvent.click(await screen.findByRole('option', { name: 'English' }));
    await userEvent.click(screen.getByRole('button', { name: 'Start recording' }));
    expect(await screen.findByText('Nothing yet. Speak, and the words show here.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Stop' })).toBeInTheDocument();

    // A piece ends by itself and the next one starts.
    act(() => { vi.advanceTimersByTime(PIECE_MS); });
    await waitFor(() => expect(api.to(`POST ${JOBS}`)).toHaveLength(1));
    const first = api.to(`POST ${JOBS}`)[0]!;
    expect(first.query.get('part')).toBe('1');
    expect(first.query.get('language')).toBe('en');
    const session = first.query.get('session')!;
    expect(Recorder.made).toHaveLength(2);
    api.set(`GET ${JOBS}`, { jobs: [piece(1), piece(2, { status: 'transcribing', text: '' }), piece(3, { status: 'failed', error: 'Too quiet.', text: '' })], counts: {} });
    expect(await screen.findByText('piece 1', undefined, { timeout: 8000 })).toBeInTheDocument();
    expect(screen.getByText('1 being written')).toBeInTheDocument();
    expect(screen.getByText('1 pieces could not be written down: Too quiet.')).toBeInTheDocument();
    expect(api.to(`GET ${JOBS}`).at(-1)!.query.get('session')).toBe(session);

    // Stopping sends the last piece and lets the microphone go; a piece that could not be sent is said.
    api.set(`POST ${JOBS}`, { status: 500, body: { error: 'Down.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Stop' }));
    expect(await screen.findByText('A piece could not be sent: Down.')).toBeInTheDocument();
    expect(track.stop).toHaveBeenCalled();
    expect(await screen.findByRole('button', { name: 'Start recording' })).toBeInTheDocument();
  });

  it('stops by itself after five minutes', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    microphone(() => Promise.resolve({ getTracks: () => [track] }));
    mockApi({ [`POST ${JOBS}`]: piece(1), [`GET ${JOBS}`]: { jobs: [], counts: {} } });
    page();
    await userEvent.click(screen.getByRole('button', { name: 'Start recording' }));
    await screen.findByRole('button', { name: 'Stop' });
    Recorder.made[0]!.mimeType = 'audio/ogg';
    act(() => { vi.setSystemTime(Date.now() + MAX_MS); vi.advanceTimersByTime(PIECE_MS); });
    expect(await screen.findByRole('button', { name: 'Start recording' })).toBeInTheDocument();
    expect(Recorder.made).toHaveLength(1);
  });

  it('says when the microphone may not be used, or the browser cannot record', async () => {
    microphone(() => Promise.reject(new Error('Permission denied')));
    mockApi({});
    const { unmount } = page();
    await userEvent.click(screen.getByRole('button', { name: 'Start recording' }));
    expect(await screen.findByText('The microphone could not be used: Permission denied')).toBeInTheDocument();
    unmount();
    vi.unstubAllGlobals();
    page();
    expect(screen.getByText(/This browser cannot record sound/)).toBeInTheDocument();
  });
});
