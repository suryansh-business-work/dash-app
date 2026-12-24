import path from 'node:path';
import { MIN_SECRET } from './signing.js';

export type SpeechEngineName = 'whisper' | 'openai';

export interface WorkerConfig {
  port: number;
  /** Shared with the portal and nothing else. */
  secret: string;
  workDir: string;
  maxSessions: number;
  /** A new session is refused below this much free disk. */
  minFreeMb: number;
  /** A session in a call stops (and keeps what it has) below this much free disk. */
  hardFreeMb: number;
  sessionTtlHours: number;
  /** The longest the portal may ask audio to be kept. */
  maxAudioRetentionHours: number;
  admissionTimeoutSeconds: number;
  chromium: string | undefined;
  chromiumSandbox: boolean;
  ffmpeg: string;
  pactl: string;
  /** Hosts a callback may point at; empty: any. */
  callbackHosts: string[];
  callbackAttempts: number;
  callbackGiveUpMinutes: number;
  shutdownGraceSeconds: number;
  speech: SpeechConfig;
}

export interface SpeechConfig {
  engine: SpeechEngineName;
  /** The base of an OpenAI-compatible API: `<url>/audio/transcriptions` is called. */
  url: string;
  apiKey: string;
  model: string;
  timeoutMs: number;
  attempts: number;
  /** A part larger than this is not sent. */
  maxUploadMb: number;
  /** Words that help with names and terms (optional). */
  prompt: string;
}

type Env = Readonly<Record<string, string | undefined>>;

/** Blank values count as unset, so `PORT=` in an env file means the default. */
const pick = (env: Env, key: string): string | undefined => {
  const value = env[key]?.trim();
  return value ? value : undefined;
};

function whole(env: Env, key: string, fallback: number, min: number, max: number, problems: string[]): number {
  const raw = pick(env, key);
  if (raw === undefined) return fallback;
  const value = Number(raw);
  if (!Number.isInteger(value) || value < min || value > max) {
    problems.push(`${key}: must be a whole number from ${min} to ${max}`);
    return fallback;
  }
  return value;
}

function flag(env: Env, key: string, fallback: boolean, problems: string[]): boolean {
  const raw = pick(env, key)?.toLowerCase();
  if (raw === undefined) return fallback;
  if (raw === 'true' || raw === '1') return true;
  if (raw === 'false' || raw === '0') return false;
  problems.push(`${key}: must be true or false`);
  return fallback;
}

function speechOf(env: Env, problems: string[]): SpeechConfig {
  const named = pick(env, 'STT_ENGINE') ?? 'whisper';
  if (named !== 'whisper' && named !== 'openai') problems.push('STT_ENGINE: must be whisper or openai');
  const engine: SpeechEngineName = named === 'openai' ? 'openai' : 'whisper';
  const fallbackUrl = engine === 'openai' ? 'https://api.openai.com/v1' : 'http://whisper:8000/v1';
  const url = (pick(env, 'STT_URL') ?? fallbackUrl).replace(/\/+$/, '');
  if (!/^https?:\/\/[^\s/]/.test(url)) problems.push('STT_URL: must be an http or https address');
  const apiKey = pick(env, 'STT_API_KEY') ?? '';
  if (engine === 'openai' && !apiKey) problems.push('STT_API_KEY: is needed for the openai engine');
  return {
    engine,
    url,
    apiKey,
    model: pick(env, 'STT_MODEL') ?? (engine === 'openai' ? 'whisper-1' : 'whisper'),
    timeoutMs: whole(env, 'STT_TIMEOUT_SECONDS', 600, 10, 3600, problems) * 1000,
    attempts: whole(env, 'STT_ATTEMPTS', 3, 1, 10, problems),
    maxUploadMb: whole(env, 'STT_MAX_UPLOAD_MB', engine === 'openai' ? 24 : 200, 1, 1024, problems),
    prompt: pick(env, 'STT_PROMPT') ?? '',
  };
}

/** Reads the environment once, and refuses to start without a real shared secret. */
export function readConfig(env: Env): WorkerConfig {
  const problems: string[] = [];
  const secret = pick(env, 'MEETING_WORKER_SECRET') ?? '';
  if (Buffer.byteLength(secret) < MIN_SECRET) problems.push(`MEETING_WORKER_SECRET: must be at least ${MIN_SECRET} characters`);
  const minFreeMb = whole(env, 'MIN_FREE_MB', 2048, 0, 10_000_000, problems);
  const config: WorkerConfig = {
    port: whole(env, 'PORT', 2070, 1, 65_535, problems),
    secret,
    workDir: path.resolve(pick(env, 'WORK_DIR') ?? '/work'),
    maxSessions: whole(env, 'MAX_SESSIONS', 1, 1, 16, problems),
    minFreeMb,
    hardFreeMb: whole(env, 'HARD_FREE_MB', Math.floor(minFreeMb / 4), 0, 10_000_000, problems),
    sessionTtlHours: whole(env, 'SESSION_TTL_HOURS', 6, 1, 168, problems),
    maxAudioRetentionHours: whole(env, 'MAX_AUDIO_RETENTION_HOURS', 720, 0, 720, problems),
    admissionTimeoutSeconds: whole(env, 'ADMISSION_TIMEOUT_SECONDS', 600, 60, 1800, problems),
    chromium: pick(env, 'CHROMIUM_PATH'),
    chromiumSandbox: flag(env, 'CHROMIUM_SANDBOX', true, problems),
    ffmpeg: pick(env, 'FFMPEG_PATH') ?? 'ffmpeg',
    pactl: pick(env, 'PACTL_PATH') ?? 'pactl',
    callbackHosts: (pick(env, 'CALLBACK_ALLOWED_HOSTS') ?? '')
      .split(',')
      .map((host) => host.trim().toLowerCase())
      .filter(Boolean),
    callbackAttempts: whole(env, 'CALLBACK_ATTEMPTS', 6, 1, 20, problems),
    callbackGiveUpMinutes: whole(env, 'CALLBACK_GIVE_UP_MINUTES', 60, 1, 1440, problems),
    shutdownGraceSeconds: whole(env, 'SHUTDOWN_GRACE_SECONDS', 45, 1, 600, problems),
    speech: speechOf(env, problems),
  };
  if (problems.length > 0) {
    // Which setting and why, never its value: one of them is the secret.
    throw new Error(`Invalid configuration: ${problems.join('; ')}`);
  }
  return config;
}
