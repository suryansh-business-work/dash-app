import { WorkerError, type FieldError } from '../errors.js';

/** What the portal asks for when it starts a session (`POST /sessions`). */
export interface SessionSpec {
  /** `<meeting id>-<attempt>`. */
  id: string;
  org: string;
  meetingUrl: string;
  displayName: string;
  /** `auto`, `mixed` or a language code like `en`. */
  language: string;
  maxMinutes: number;
  segmentSeconds: number;
  aloneMinutes: number;
  consentMessage: string;
  /** How long a transcribed part's audio may stay. 0: it is deleted at once. */
  audioRetentionHours: number;
  /** Where the status and transcript events are posted. */
  callback: string;
}

/** A Google Meet code link, optionally with its query (an invite may carry one). Nothing else is opened. */
export const MEET_URL = /^https:\/\/meet\.google\.com\/[a-z]{3}-[a-z]{4}-[a-z]{3}(\?.*)?$/;
export const SESSION_ID = /^[A-Za-z0-9_-]{3,100}$/;
const ORG = /^[\w.-]{1,100}$/;
const LANGUAGE = /^(auto|mixed|[a-z]{2,3}(-[A-Za-z]{2,4})?)$/;
// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;

export interface SpecRules {
  /** Hosts a callback may point at; empty: any. */
  callbackHosts: readonly string[];
  maxAudioRetentionHours: number;
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** The callback address if it is a plain http(s) address the worker may post to. */
function callbackProblem(value: string, hosts: readonly string[]): string | null {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return 'must be an http or https address';
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return 'must be an http or https address';
  if (url.username || url.password) return 'must not carry a user name or password';
  if (hosts.length > 0 && !hosts.includes(url.hostname.toLowerCase())) return 'is not a host this worker may post to';
  return null;
}

/** Checks the body of `POST /sessions`. Says where it is wrong, never what it was. */
export function parseSpec(body: unknown, rules: SpecRules): SessionSpec {
  const fields: FieldError[] = [];
  const input = isObject(body) ? body : {};
  const bad = (path: string, message: string): void => {
    fields.push({ path, message });
  };
  const text = (key: string, test: (value: string) => string | null, fallback?: string): string => {
    const value = input[key];
    if (value === undefined && fallback !== undefined) return fallback;
    if (typeof value !== 'string') {
      bad(key, 'is needed and must be text');
      return '';
    }
    const problem = test(value);
    if (problem) bad(key, problem);
    return value;
  };
  const number = (key: string, min: number, max: number, fallback?: number): number => {
    const value = input[key];
    if (value === undefined && fallback !== undefined) return fallback;
    if (typeof value !== 'number' || !Number.isInteger(value) || value < min || value > max) {
      bad(key, `must be a whole number from ${min} to ${max}`);
      return min;
    }
    return value;
  };

  const spec: SessionSpec = {
    id: text('id', (v) => (SESSION_ID.test(v) ? null : 'must be 3 to 100 letters, digits, _ or -')),
    org: text('org', (v) => (ORG.test(v) ? null : 'must be 1 to 100 letters, digits, _, . or -')),
    meetingUrl: text('meetingUrl', (v) => (MEET_URL.test(v) ? null : 'must be a Google Meet link like https://meet.google.com/abc-defg-hij')),
    displayName: text('displayName', (v) => (v.trim().length >= 1 && v.trim().length <= 60 && !CONTROL.test(v) ? null : 'must be 1 to 60 characters without control characters')).trim(),
    language: text('language', (v) => (LANGUAGE.test(v) ? null : 'must be auto, mixed or a language code'), 'auto'),
    maxMinutes: number('maxMinutes', 5, 240),
    segmentSeconds: number('segmentSeconds', 60, 900),
    aloneMinutes: number('aloneMinutes', 1, 60),
    consentMessage: text('consentMessage', (v) => (v.length <= 500 ? null : 'must be at most 500 characters'), '').trim(),
    audioRetentionHours: number('audioRetentionHours', 0, 720, 0),
    callback: text('callback', (v) => callbackProblem(v, rules.callbackHosts)),
  };
  if (fields.length > 0) {
    const shown = fields.slice(0, 10);
    throw new WorkerError('INVALID_REQUEST', shown.map((f) => `${f.path}: ${f.message}`).join('; '), 400, shown);
  }
  return { ...spec, audioRetentionHours: Math.min(spec.audioRetentionHours, rules.maxAudioRetentionHours) };
}
