import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { options } from '../fixtures.ts';
import { clockText, sendRecording, type Job, type JobList, type JobRow } from './api.ts';
import { linesSchema } from './schemas.ts';
import { POLL_MS, Transcription } from './Transcription.tsx';

vi.setConfig({ testTimeout: 30_000 });

const JOBS = '/api/o/acme/speech/jobs';
const ONE = `${JOBS}/j1`;
const row = (more: Partial<JobRow> = {}): JobRow => ({
  id: 'j1', name: 'call.mp3', mime: 'audio/mpeg', size: 2048, language: 'auto', heard: 'en', status: 'completed', error: '', durationMs: 75_500,
  provider: 'OpenAI', model: 'whisper-1', attempts: 1, edited: false, session: '', part: 0, by: 'olga@acme.com', createdAt: 1_766_000_000_000, finishedAt: 1, lines: 2, ...more,
});
const job = (more: Partial<Job> = {}): Job => ({
  ...row(), lines: [{ start: 0, end: 1500, text: 'Hello', speaker: 'Ann' }, { start: 1500, end: 3000, text: 'Hi there' }], text: 'Hello Hi there', ...more,
});
const list = (jobs: JobRow[], counts: JobList['counts'] = { completed: 1 }): JobList => ({ jobs, counts });
const page = (path = '/o/acme') => renderPage(<Transcription title="Transcription" />, { ...options(), path });

describe('Transcription', () => {
  it('sends a recording, refusing what is not one, and opens it', async () => {
    const api = mockApi({ [`GET ${JOBS}`]: list([]), [`POST ${JOBS}`]: job({ status: 'queued' }), [`GET ${ONE}`]: job({ status: 'queued', lines: [], text: '', durationMs: 0, heard: '' }) });
    page();
    expect(await screen.findByText('No recordings yet. Send one above.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Write it down' }));
    expect((await screen.findAllByText('Choose a recording')).length).toBeGreaterThan(0);
    const input = screen.getByLabelText('Recording');
    await userEvent.upload(input, new File(['x'], 'notes.txt', { type: 'text/plain' }), { applyAccept: false });
    expect(await screen.findByText('Choose a sound or video file')).toBeInTheDocument();
    const big = new File(['x'], 'big.mp3', { type: 'audio/mpeg' });
    Object.defineProperty(big, 'size', { value: 26 * 1024 * 1024 });
    await userEvent.upload(input, big);
    expect(await screen.findByText('A recording can be at most 25 MB')).toBeInTheDocument();
    await userEvent.upload(input, new File(['sound'], 'call.mp3', { type: 'audio/mpeg' }));
    expect(await screen.findByText('call.mp3 (5 B)')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Language spoken'));
    await userEvent.click(await screen.findByRole('option', { name: 'Hindi' }));
    await userEvent.click(screen.getByRole('button', { name: 'Write it down' }));
    await waitFor(() => expect(api.to(`POST ${JOBS}`)).toHaveLength(1));
    const sent = api.to(`POST ${JOBS}`)[0]!;
    expect(sent.query.get('name')).toBe('call.mp3');
    expect(sent.query.get('language')).toBe('hi');
    expect(await screen.findByText(/The speech service is writing this down/)).toBeInTheDocument();
    expect(screen.getByText('Waiting')).toBeInTheDocument();
    // It looks again until the lines are there.
    api.set(`GET ${ONE}`, job());
    expect(await screen.findByText('Hello Hi there', undefined, { timeout: POLL_MS * 2 })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All recordings' }));
    expect(await screen.findByText('No recordings yet. Send one above.')).toBeInTheDocument();
  });

  it('says why a recording was refused', async () => {
    const api = mockApi({ [`GET ${JOBS}`]: list([]), [`POST ${JOBS}`]: { status: 422, body: { error: 'Not kept.', fields: { language: 'Choose a language' } } } });
    page();
    await userEvent.upload(await screen.findByLabelText('Recording'), new File(['sound'], 'call.webm', { type: '' }), { applyAccept: false });
    expect(await screen.findByText('Choose a sound or video file')).toBeInTheDocument();
    await userEvent.upload(screen.getByLabelText('Recording'), new File(['sound'], 'call.webm', { type: 'video/webm' }));
    await userEvent.click(screen.getByRole('button', { name: 'Write it down' }));
    expect(await screen.findByText('Choose a language')).toBeInTheDocument();
    api.set(`POST ${JOBS}`, new Response('down', { status: 502 }));
    await userEvent.click(screen.getByRole('button', { name: 'Write it down' }));
    expect(await screen.findByText('The recording could not be sent.')).toBeInTheDocument();
  });

  it('lists recordings by status and looks again while some are being written', async () => {
    const api = mockApi({
      [`GET ${JOBS}`]: list([row({ status: 'transcribing', durationMs: 0, lines: 0 }), row({ id: 'j2', name: 'talk.wav' })], { completed: 1, transcribing: 1 }),
      [`GET ${JOBS}/j2`]: job({ id: 'j2', name: 'talk.wav' }),
    });
    page();
    const table = await screen.findByRole('table', { name: 'Transcriptions' });
    expect(within(table).getByText('Being written')).toBeInTheDocument();
    expect(within(table).getByText('1:15.5')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`GET ${JOBS}`).length).toBeGreaterThan(1), { timeout: POLL_MS * 2 });
    await userEvent.click(screen.getByLabelText('Show'));
    await userEvent.click(await screen.findByRole('option', { name: 'Failed' }));
    await waitFor(() => expect(api.to(`GET ${JOBS}`).at(-1)!.query.get('status')).toBe('failed'));
    api.set(`GET ${JOBS}`, { status: 500, body: { error: 'Down.' } });
    await userEvent.click(screen.getByLabelText('Show'));
    await userEvent.click(await screen.findByRole('option', { name: 'All' }));
    expect(await screen.findByText('Down.')).toBeInTheDocument();
    api.set(`GET ${JOBS}`, list([row({ id: 'j2', name: 'talk.wav' })], {}));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Open talk.wav' }));
    expect(await screen.findByRole('heading', { name: 'talk.wav' })).toBeInTheDocument();
  });

  it('corrects the lines, exports and deletes a finished one', async () => {
    const api = mockApi({ [`GET ${ONE}`]: job({ edited: true }), [`PUT ${ONE}/lines`]: job(), [`DELETE ${ONE}`]: { ok: true }, [`GET ${JOBS}`]: list([]) });
    page('/o/acme?job=j1');
    expect(await screen.findByText('Changed by a person')).toBeInTheDocument();
    expect(screen.getByText('2 KB · Language: en · Length 1:15.5 · OpenAI · Tries: 1')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'SubRip (.srt)' })).toHaveAttribute('href', `${ONE}/export/srt`);
    expect(screen.getByLabelText('Recording')).toHaveAttribute('src', `${ONE}/media`);
    expect(screen.getAllByLabelText('Speaker')[0]).toHaveValue('Ann');
    const words = screen.getAllByLabelText('Words');
    await userEvent.clear(words[1]!);
    await userEvent.click(screen.getByRole('button', { name: 'Save lines' }));
    expect(await screen.findByText('Write what is said')).toBeInTheDocument();
    await userEvent.type(words[1]!, 'Hi');
    await userEvent.click(screen.getByRole('button', { name: 'Add a line' }));
    expect(screen.getAllByLabelText('From (seconds)')[2]).toHaveValue(3);
    await userEvent.type(screen.getAllByLabelText('Words')[2]!, 'Bye');
    await userEvent.click(screen.getByRole('button', { name: 'Save lines' }));
    await waitFor(() => expect(api.to(`PUT ${ONE}/lines`)[0]?.body).toEqual({ lines: [
      { start: 0, end: 1500, speaker: 'Ann', text: 'Hello' }, { start: 1500, end: 3000, speaker: '', text: 'Hi' }, { start: 3000, end: 5000, speaker: '', text: 'Bye' },
    ] }));
    expect(await screen.findByText('Lines saved.')).toBeInTheDocument();

    // Deleting asks first, and says when it did not work.
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${ONE}`)).toHaveLength(0);
    api.set(`DELETE ${ONE}`, { status: 409, body: { error: 'Busy.' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Busy.')).toBeInTheDocument();
    api.set(`DELETE ${ONE}`, { ok: true });
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('Transcription deleted.')).toBeInTheDocument();
    expect(await screen.findByText('No recordings yet. Send one above.')).toBeInTheDocument();
  });

  it('stops one being written, tries a failed one again, and shows an empty one', async () => {
    const api = mockApi({
      [`GET ${ONE}`]: job({ status: 'transcribing' }), [`POST ${ONE}/cancel`]: job({ status: 'cancelled' }), [`POST ${ONE}/retry`]: { status: 409, body: { error: 'Not now.' } },
    });
    page('/o/acme?job=j1');
    await userEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    await waitFor(() => expect(api.to(`POST ${ONE}/cancel`)).toHaveLength(1));
    expect(await screen.findByText('Stopped.')).toBeInTheDocument();
    api.set(`GET ${ONE}`, job({ status: 'failed', error: 'No connection writes speech down.' }));
    expect(await screen.findByText('No connection writes speech down.', undefined, { timeout: POLL_MS * 2 })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(`POST ${ONE}/retry`, job({ status: 'queued' }));
    api.set(`GET ${ONE}`, job({ text: '', lines: [] }));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Writing it down again.')).toBeInTheDocument();
    expect(await screen.findByText('Nothing was heard in this recording.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Add a line' }));
    expect(screen.getAllByLabelText('From (seconds)')[0]).toHaveValue(0);
  });

  it('says when a recording cannot be loaded', async () => {
    mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'This transcription is gone.' } } });
    page('/o/acme?job=j1');
    expect(await screen.findByText('This transcription is gone.')).toBeInTheDocument();
  });

  it('checks that lines follow each other', async () => {
    await expect(linesSchema.validate({ lines: [{ start: 2, end: 3, text: 'a' }, { start: 1, end: 3, text: 'b' }] })).rejects.toThrow('Start after the line before starts');
    await expect(linesSchema.validate({ lines: [{ start: 2, end: 1, text: 'a' }] })).rejects.toThrow('End after the start');
    expect(clockText(3_723_000)).toBe('1:02:03.0');
  });

  it('sends a recording without a type as plain bytes', async () => {
    mockApi({ [`POST ${JOBS}`]: job() });
    const spy = vi.spyOn(globalThis, 'fetch');
    await sendRecording('acme', new Blob(['x']), { name: 'a' });
    expect((spy.mock.calls[0]![1]!.headers as Record<string, string>)['content-type']).toBe('application/octet-stream');
  });
});
