import { describe, expect, it, vi } from 'vitest';
import type { SpeechConfig } from '../src/config.js';
import { OpenAiCompatibleEngine, SpeechError, createEngine, linesOf, withRetries, type SpeechEngine, type TranscribeRequest } from '../src/stt/engine.js';
import { wav } from './helpers/world.js';
import { operations } from './helpers/quiet.js';

const CONFIG: SpeechConfig = {
  engine: 'whisper',
  url: 'http://whisper:8000/v1',
  apiKey: '',
  model: 'whisper',
  timeoutMs: 5_000,
  attempts: 3,
  maxUploadMb: 1,
  prompt: '',
};

const request = (over: Partial<TranscribeRequest> = {}): TranscribeRequest => ({ wav: wav(2), language: 'mixed', seconds: 2, signal: new AbortController().signal, ...over });
const json = (body: unknown, status = 200): Response => new Response(JSON.stringify(body), { status });

function engineWith(config: Partial<SpeechConfig>, reply: () => Response | Promise<Response>): { engine: OpenAiCompatibleEngine; send: ReturnType<typeof vi.fn> } {
  const send = vi.fn(async (..._args: unknown[]) => reply());
  return { engine: new OpenAiCompatibleEngine({ ...CONFIG, ...config }, send as unknown as typeof fetch), send };
}

const formOf = (send: ReturnType<typeof vi.fn>): FormData => (send.mock.calls[0]?.[1] as { body: FormData }).body;

describe('the OpenAI-compatible engine (whisper sidecar and openai)', () => {
  it('posts the part as a file to <url>/audio/transcriptions and reads the segments', async () => {
    const { engine, send } = engineWith({}, () =>
      json({
        text: 'Hello there. Goodbye.',
        segments: [
          { start: 0.5, end: 1.25, text: ' Hello there. ' },
          { start: 1.25, end: 2, text: 'Goodbye.' },
          { start: 2, end: 3, text: '   ' },
          { start: 3, end: 4, text: 'Thank you.', no_speech_prob: 0.95 },
          { start: 4, end: 5, text: 'Kept.', no_speech_prob: 0.2 },
          { text: 'No times' },
        ],
      }),
    );
    const lines = await engine.transcribe(request());
    expect(lines).toEqual([
      { startMs: 500, endMs: 1250, speaker: '', text: 'Hello there.' },
      { startMs: 1250, endMs: 2000, speaker: '', text: 'Goodbye.' },
      { startMs: 4000, endMs: 5000, speaker: '', text: 'Kept.' },
      { startMs: 0, endMs: 0, speaker: '', text: 'No times' },
    ]);
    expect(send.mock.calls[0]?.[0]).toBe('http://whisper:8000/v1/audio/transcriptions');
    const init = send.mock.calls[0]?.[1] as RequestInit;
    expect(init.method).toBe('POST');
    expect(init.redirect).toBe('manual');
    expect(init.headers).toEqual({});
    const form = formOf(send);
    expect(form.get('model')).toBe('whisper');
    expect(form.get('response_format')).toBe('verbose_json');
    expect(form.get('temperature')).toBe('0');
    expect(form.get('language')).toBeNull();
    expect(form.get('prompt')).toBeNull();
    const file = form.get('file') as File;
    expect(file.name).toBe('part.wav');
    expect(file.type).toBe('audio/wav');
    expect(file.size).toBe(wav(2).length);
  });

  it('names the language unless it is auto or mixed, sends the key and the prompt when set', async () => {
    const { engine, send } = engineWith({ apiKey: 'k-for-test', prompt: 'Names: Asha, Ravi', model: 'whisper-1', engine: 'openai' }, () => json({ text: 'Hi' }));
    expect(engine.name).toBe('openai');
    const lines = await engine.transcribe(request({ language: 'hi', seconds: 12.5 }));
    expect(lines).toEqual([{ startMs: 0, endMs: 12_500, speaker: '', text: 'Hi' }]);
    expect((send.mock.calls[0]?.[1] as RequestInit).headers).toEqual({ authorization: 'Bearer k-for-test' });
    const form = formOf(send);
    expect([form.get('language'), form.get('prompt'), form.get('model')]).toEqual(['hi', 'Names: Asha, Ravi', 'whisper-1']);
    await engine.transcribe(request({ language: 'auto' }));
    expect((send.mock.calls[1]?.[1] as { body: FormData }).body.get('language')).toBeNull();
  });

  it('answers no lines for a part with no words, however the engine says it', async () => {
    expect(linesOf({ text: '  ' }, 3)).toEqual([]);
    expect(linesOf({ segments: [] }, 3)).toEqual([]);
    expect(linesOf({}, 3)).toEqual([]);
    expect(linesOf(null, 3)).toEqual([]);
    expect(linesOf('words', 3)).toEqual([]);
    expect(linesOf({ segments: [{ text: 'x', start: -1, end: 'a' }] }, 3)).toEqual([{ startMs: 0, endMs: 0, speaker: '', text: 'x' }]);
  });

  it('says why it could not, and whether trying again may help', async () => {
    const statuses: [number, boolean][] = [[400, false], [401, false], [404, false], [413, false], [422, false], [408, true], [429, true], [500, true], [503, true]];
    for (const [status, retryable] of statuses) {
      const { engine } = engineWith({}, () => json({ error: { message: 'secret detail' } }, status));
      const error = await engine.transcribe(request()).catch((e: unknown) => e);
      expect(error).toBeInstanceOf(SpeechError);
      expect(error).toMatchObject({ message: `The speech service answered ${status}`, retryable });
    }
    const garbled = engineWith({}, () => new Response('<html>', { status: 200 }));
    await expect(garbled.engine.transcribe(request())).rejects.toMatchObject({ retryable: true, message: 'The speech service answered something unreadable' });
    const down = engineWith({}, () => Promise.reject(new Error('connect ECONNREFUSED 10.0.0.9')));
    await expect(down.engine.transcribe(request())).rejects.toMatchObject({ retryable: true, message: 'The speech service did not answer' });
  });

  it('does not send a part that is larger than the service takes, and stops when cancelled', async () => {
    const { engine, send } = engineWith({ maxUploadMb: 1 }, () => json({ text: 'x' }));
    await expect(engine.transcribe(request({ wav: wav(40) }))).rejects.toMatchObject({ retryable: false, message: 'The part is too large for the speech service' });
    expect(send).not.toHaveBeenCalled();
    const cancelled = new AbortController();
    cancelled.abort();
    const refusing = engineWith({}, () => Promise.reject(new Error('aborted')));
    await expect(refusing.engine.transcribe(request({ signal: cancelled.signal }))).rejects.toMatchObject({ retryable: false, message: 'The work was cancelled' });
  });

  it('is made from the settings, and talks over the network by default', () => {
    expect(createEngine(CONFIG).name).toBe('whisper');
    expect(createEngine({ ...CONFIG, engine: 'openai' }).name).toBe('openai');
  });
});

describe('trying again', () => {
  const flaky = (fail: Error[], answer: string): SpeechEngine & { calls: number } => {
    const engine = {
      name: 'flaky',
      calls: 0,
      async transcribe() {
        const error = fail[engine.calls];
        engine.calls += 1;
        if (error) throw error;
        return [{ startMs: 0, endMs: 1, speaker: '', text: answer }];
      },
    };
    return engine;
  };

  it('asks again after a pause when the failure may pass', async () => {
    const pauses: number[] = [];
    const engine = flaky([new SpeechError('x', true), new Error('socket hang up')], 'done');
    const lines = await withRetries(engine, 3, async (ms) => void pauses.push(ms)).transcribe(request());
    expect(lines[0]?.text).toBe('done');
    expect(pauses).toEqual([2_000, 8_000]);
    expect(engine.calls).toBe(3);
    expect(operations()).toEqual(['speech.retry', 'speech.retry']);
  });

  it('gives up after the last try, on a failure that will not pass, and when cancelled', async () => {
    const all = flaky([new SpeechError('a', true), new SpeechError('b', true), new SpeechError('c', true)], 'never');
    await expect(withRetries(all, 3, async () => undefined).transcribe(request())).rejects.toMatchObject({ message: 'c' });
    expect(all.calls).toBe(3);

    const refused = flaky([new SpeechError('no', false)], 'never');
    await expect(withRetries(refused, 5, async () => undefined).transcribe(request())).rejects.toMatchObject({ message: 'no' });
    expect(refused.calls).toBe(1);

    const stopped = new AbortController();
    stopped.abort();
    const cancelled = flaky([new SpeechError('x', true)], 'never');
    await expect(withRetries(cancelled, 5, async () => undefined).transcribe(request({ signal: stopped.signal }))).rejects.toThrow();
    expect(cancelled.calls).toBe(1);
  });

  it('keeps the longest pause for every later try', async () => {
    const pauses: number[] = [];
    const engine = flaky(Array.from({ length: 6 }, () => new SpeechError('x', true)), 'ok');
    await withRetries(engine, 8, async (ms) => void pauses.push(ms)).transcribe(request());
    expect(pauses).toEqual([2_000, 8_000, 20_000, 45_000, 45_000, 45_000]);
    expect(withRetries(engine, 1).name).toBe('flaky');
  });
});
