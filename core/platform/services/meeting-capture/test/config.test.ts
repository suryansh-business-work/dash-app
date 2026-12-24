import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { readConfig } from '../src/config.js';

const SECRET = 'a-shared-secret-of-at-least-24-chars';
const env = (over: Record<string, string | undefined> = {}): Record<string, string | undefined> => ({ MEETING_WORKER_SECRET: SECRET, ...over });

describe('the settings of the worker', () => {
  it('has safe defaults: one session, a whisper sidecar on the private network, a disk floor', () => {
    const config = readConfig(env());
    expect(config).toMatchObject({
      port: 2070,
      secret: SECRET,
      workDir: path.resolve('/work'),
      maxSessions: 1,
      minFreeMb: 2048,
      hardFreeMb: 512,
      sessionTtlHours: 6,
      maxAudioRetentionHours: 720,
      admissionTimeoutSeconds: 600,
      chromium: undefined,
      chromiumSandbox: true,
      ffmpeg: 'ffmpeg',
      pactl: 'pactl',
      callbackHosts: [],
      callbackAttempts: 6,
      callbackGiveUpMinutes: 60,
      shutdownGraceSeconds: 45,
    });
    expect(config.speech).toEqual({ engine: 'whisper', url: 'http://whisper:8000/v1', apiKey: '', model: 'whisper', timeoutMs: 600_000, attempts: 3, maxUploadMb: 200, prompt: '' });
  });

  it('reads every setting, and treats a blank one as unset', () => {
    const config = readConfig(
      env({
        PORT: '8080',
        WORK_DIR: '/data/work',
        MAX_SESSIONS: '4',
        MIN_FREE_MB: '4000',
        HARD_FREE_MB: '100',
        SESSION_TTL_HOURS: '12',
        MAX_AUDIO_RETENTION_HOURS: '24',
        ADMISSION_TIMEOUT_SECONDS: '120',
        CHROMIUM_PATH: '/usr/bin/chromium',
        CHROMIUM_SANDBOX: 'false',
        FFMPEG_PATH: '/opt/ffmpeg',
        PACTL_PATH: '/opt/pactl',
        CALLBACK_ALLOWED_HOSTS: ' AI.example.com, ,portal.internal ',
        CALLBACK_ATTEMPTS: '3',
        CALLBACK_GIVE_UP_MINUTES: '10',
        SHUTDOWN_GRACE_SECONDS: '20',
        STT_ENGINE: 'openai',
        STT_URL: 'https://speech.example.com/v1///',
        STT_API_KEY: ' key-for-test ',
        STT_MODEL: 'whisper-large',
        STT_TIMEOUT_SECONDS: '60',
        STT_ATTEMPTS: '2',
        STT_MAX_UPLOAD_MB: '10',
        STT_PROMPT: 'Names: Asha',
      }),
    );
    expect(config).toMatchObject({
      port: 8080,
      workDir: path.resolve('/data/work'),
      maxSessions: 4,
      minFreeMb: 4000,
      hardFreeMb: 100,
      sessionTtlHours: 12,
      maxAudioRetentionHours: 24,
      admissionTimeoutSeconds: 120,
      chromium: '/usr/bin/chromium',
      chromiumSandbox: false,
      ffmpeg: '/opt/ffmpeg',
      pactl: '/opt/pactl',
      callbackHosts: ['ai.example.com', 'portal.internal'],
      callbackAttempts: 3,
      callbackGiveUpMinutes: 10,
      shutdownGraceSeconds: 20,
    });
    expect(config.speech).toEqual({ engine: 'openai', url: 'https://speech.example.com/v1', apiKey: 'key-for-test', model: 'whisper-large', timeoutMs: 60_000, attempts: 2, maxUploadMb: 10, prompt: 'Names: Asha' });
    expect(readConfig(env({ PORT: '  ', MAX_SESSIONS: '' })).port).toBe(2070);
    expect(readConfig(env({ CHROMIUM_SANDBOX: '1' })).chromiumSandbox).toBe(true);
    expect(readConfig(env({ CHROMIUM_SANDBOX: '0' })).chromiumSandbox).toBe(false);
  });

  it('uses the openai defaults for that engine', () => {
    const speech = readConfig(env({ STT_ENGINE: 'openai', STT_API_KEY: 'k' })).speech;
    expect(speech).toMatchObject({ url: 'https://api.openai.com/v1', model: 'whisper-1', maxUploadMb: 24 });
  });

  it('refuses to start without a real secret, and says which setting is wrong, never its value', () => {
    expect(() => readConfig({})).toThrow('MEETING_WORKER_SECRET: must be at least 24 characters');
    expect(() => readConfig(env({ MEETING_WORKER_SECRET: 'short-secret-value' }))).toThrow(/Invalid configuration: MEETING_WORKER_SECRET/);
    try {
      readConfig(env({ MEETING_WORKER_SECRET: 'short-secret-value' }));
    } catch (error) {
      expect(String(error)).not.toContain('short-secret-value');
    }
    expect(() => readConfig(env({ PORT: '0' }))).toThrow('PORT');
    expect(() => readConfig(env({ MAX_SESSIONS: '99' }))).toThrow('MAX_SESSIONS');
    expect(() => readConfig(env({ MIN_FREE_MB: 'lots' }))).toThrow('MIN_FREE_MB');
    expect(() => readConfig(env({ CHROMIUM_SANDBOX: 'maybe' }))).toThrow('CHROMIUM_SANDBOX: must be true or false');
    expect(() => readConfig(env({ STT_ENGINE: 'magic' }))).toThrow('STT_ENGINE: must be whisper or openai');
    expect(() => readConfig(env({ STT_URL: 'ftp://x' }))).toThrow('STT_URL');
    expect(() => readConfig(env({ STT_ENGINE: 'openai' }))).toThrow('STT_API_KEY: is needed for the openai engine');
    expect(() => readConfig(env({ PORT: '0', MAX_SESSIONS: '0' }))).toThrow(/PORT.*MAX_SESSIONS/);
  });
});
