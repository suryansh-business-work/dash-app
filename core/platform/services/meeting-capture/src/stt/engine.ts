import type { SpeechConfig } from '../config.js';
import { log } from '../log.js';
import { pause } from '../util/time.js';

/**
 * Speech to text, one recorded part at a time. An engine takes the WAV of a part and answers the lines it heard, with
 * their times counted from the start of that part. Two engines ship, both over the OpenAI-compatible
 * `POST <url>/audio/transcriptions`: `whisper` (the sidecar in `whisper-sidecar/`, or any server that speaks the same
 * way) and `openai` (any hosted endpoint, with a key). Tests use a fake behind the same interface.
 */

export interface SpokenLine {
  startMs: number;
  endMs: number;
  /** Who said it, when the engine knows; the engines here do not tell speakers apart. */
  speaker: string;
  text: string;
}

export interface TranscribeRequest {
  wav: Uint8Array;
  /** `auto`, `mixed` or a language code. The first two let the engine detect it. */
  language: string;
  /** How long the part is. */
  seconds: number;
  signal: AbortSignal;
}

export interface SpeechEngine {
  readonly name: string;
  transcribe: (request: TranscribeRequest) => Promise<SpokenLine[]>;
}

/** The engine could not do it; `retryable` says whether asking again may help. The message is safe to show. */
export class SpeechError extends Error {
  readonly retryable: boolean;

  constructor(message: string, retryable: boolean) {
    super(message);
    this.name = 'SpeechError';
    this.retryable = retryable;
  }
}

type Fetch = typeof fetch;

const MB = 1024 * 1024;
/** Whisper marks a part it thinks holds no speech with this probability; such parts are dropped. */
const NO_SPEECH = 0.9;
/** Statuses that may pass; the rest (a wrong key, a wrong address, a bad file) will not. */
const PASSING = new Set([408, 425, 429]);

interface WireSegment {
  start?: unknown;
  end?: unknown;
  text?: unknown;
  no_speech_prob?: unknown;
}

const seconds = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null);

/** The lines of an answer: its `segments`, else its whole `text` as one line. */
export function linesOf(answer: unknown, length: number): SpokenLine[] {
  const body = (typeof answer === 'object' && answer !== null ? answer : {}) as { segments?: unknown; text?: unknown };
  if (Array.isArray(body.segments)) {
    return (body.segments as WireSegment[]).flatMap((segment) => {
      const text = typeof segment.text === 'string' ? segment.text.trim() : '';
      const quiet = typeof segment.no_speech_prob === 'number' && segment.no_speech_prob >= NO_SPEECH;
      if (!text || quiet) return [];
      const start = seconds(segment.start) ?? 0;
      const end = seconds(segment.end) ?? start;
      return [{ startMs: Math.round(start * 1000), endMs: Math.round(end * 1000), speaker: '', text }];
    });
  }
  const text = typeof body.text === 'string' ? body.text.trim() : '';
  return text ? [{ startMs: 0, endMs: Math.round(length * 1000), speaker: '', text }] : [];
}

export class OpenAiCompatibleEngine implements SpeechEngine {
  readonly name: string;
  private readonly config: SpeechConfig;
  private readonly send: Fetch;

  constructor(config: SpeechConfig, send: Fetch = fetch) {
    this.name = config.engine;
    this.config = config;
    this.send = send;
  }

  async transcribe(request: TranscribeRequest): Promise<SpokenLine[]> {
    const { config } = this;
    if (request.wav.byteLength > config.maxUploadMb * MB) throw new SpeechError('The part is too large for the speech service', false);
    const form = new FormData();
    form.set('file', new Blob([request.wav], { type: 'audio/wav' }), 'part.wav');
    form.set('model', config.model);
    form.set('response_format', 'verbose_json');
    form.set('temperature', '0');
    if (request.language !== 'auto' && request.language !== 'mixed') form.set('language', request.language);
    if (config.prompt) form.set('prompt', config.prompt);
    const headers: Record<string, string> = config.apiKey ? { authorization: `Bearer ${config.apiKey}` } : {};
    let answer: Response;
    try {
      answer = await this.send(`${config.url}/audio/transcriptions`, {
        method: 'POST',
        headers,
        body: form,
        redirect: 'manual',
        signal: AbortSignal.any([request.signal, AbortSignal.timeout(config.timeoutMs)]),
      });
    } catch {
      if (request.signal.aborted) throw new SpeechError('The work was cancelled', false);
      throw new SpeechError('The speech service did not answer', true);
    }
    if (!answer.ok) {
      throw new SpeechError(`The speech service answered ${answer.status}`, answer.status >= 500 || PASSING.has(answer.status));
    }
    const body: unknown = await answer.json().catch(() => null);
    if (body === null) throw new SpeechError('The speech service answered something unreadable', true);
    return linesOf(body, request.seconds);
  }
}

/** The engine the settings name. */
export function createEngine(config: SpeechConfig, send: Fetch = fetch): SpeechEngine {
  return new OpenAiCompatibleEngine(config, send);
}

const DELAYS_MS = [2_000, 8_000, 20_000, 45_000];

/** An engine that tries again after a pause when the failure may pass; a cancelled or refused part is not retried. */
export function withRetries(engine: SpeechEngine, attempts: number, sleep: (ms: number) => Promise<void> = pause): SpeechEngine {
  return {
    name: engine.name,
    async transcribe(request) {
      for (let attempt = 1; ; attempt += 1) {
        try {
          return await engine.transcribe(request);
        } catch (error) {
          const again = error instanceof SpeechError ? error.retryable : true;
          if (!again || attempt >= attempts || request.signal.aborted) throw error;
          log.warn('speech.retry', { engine: engine.name, attempt });
          await sleep(DELAYS_MS[Math.min(attempt - 1, DELAYS_MS.length - 1)] ?? 2_000);
        }
      }
    },
  };
}
