import { describe, expect, it } from 'vitest';
import { WorkerError } from '../src/errors.js';
import { parseSpec } from '../src/sessions/spec.js';
import { SPEC } from './helpers/world.js';

const RULES = { callbackHosts: [] as string[], maxAudioRetentionHours: 720 };
const parse = (over: Record<string, unknown> = {}, rules = RULES): ReturnType<typeof parseSpec> => parseSpec({ ...SPEC, ...over }, rules);
const problems = (over: unknown, rules = RULES): string[] => {
  try {
    parseSpec(over, rules);
  } catch (error) {
    expect(error).toBeInstanceOf(WorkerError);
    expect((error as WorkerError).code).toBe('INVALID_REQUEST');
    expect((error as WorkerError).status).toBe(400);
    return (error as WorkerError).fields.map((f) => f.path);
  }
  return [];
};

describe('the request that starts a session', () => {
  it('takes what the portal sends', () => {
    expect(parse()).toEqual(SPEC);
  });

  it('trims the name and the consent message, and fills in what may be left out', () => {
    const { language, consentMessage, audioRetentionHours, ...rest } = SPEC;
    void language;
    void consentMessage;
    void audioRetentionHours;
    expect(parseSpec({ ...rest, displayName: '  Note Taker  ' }, RULES)).toEqual({ ...SPEC, displayName: 'Note Taker', language: 'auto', consentMessage: '', audioRetentionHours: 0 });
    expect(parse({ consentMessage: '  Hello  ' }).consentMessage).toBe('Hello');
  });

  it('keeps audio no longer than this worker allows', () => {
    expect(parse({ audioRetentionHours: 100 }, { ...RULES, maxAudioRetentionHours: 24 }).audioRetentionHours).toBe(24);
    expect(parse({ audioRetentionHours: 5 }, { ...RULES, maxAudioRetentionHours: 24 }).audioRetentionHours).toBe(5);
  });

  it('accepts the languages the portal offers and any language code', () => {
    for (const language of ['auto', 'mixed', 'hi', 'en', 'pt-BR', 'yue']) expect(parse({ language }).language).toBe(language);
    expect(problems({ ...SPEC, language: 'English' })).toEqual(['language']);
    expect(problems({ ...SPEC, language: 'en; rm' })).toEqual(['language']);
  });

  it('only opens Google Meet code links', () => {
    expect(parse({ meetingUrl: 'https://meet.google.com/abc-defg-hij?authuser=1' }).meetingUrl).toContain('authuser');
    for (const meetingUrl of ['http://meet.google.com/abc-defg-hij', 'https://meet.google.com/abc-defg-hij/evil', 'https://evil.example.com/abc-defg-hij', 'https://meet.google.com.evil.com/abc-defg-hij', 'https://meet.google.com/lookup/xyz', 'javascript:alert(1)', 'abc-defg-hij', '', 7]) {
      expect(problems({ ...SPEC, meetingUrl })).toEqual(['meetingUrl']);
    }
  });

  it('keeps ids safe for file names and sink names', () => {
    for (const id of ['m1-1', '65f0c0ffee-12', 'a_b-9']) expect(parse({ id }).id).toBe(id);
    for (const id of ['', 'ab', '../x', 'a/b', 'a b', 'x'.repeat(101), 5]) expect(problems({ ...SPEC, id })).toEqual(['id']);
    expect(problems({ ...SPEC, org: 'a/b' })).toEqual(['org']);
    expect(problems({ ...SPEC, org: '' })).toEqual(['org']);
  });

  it('checks the name, the limits and the consent message', () => {
    expect(problems({ ...SPEC, displayName: '   ' })).toEqual(['displayName']);
    expect(problems({ ...SPEC, displayName: 'x'.repeat(61) })).toEqual(['displayName']);
    expect(problems({ ...SPEC, displayName: 'Bad\u0007name' })).toEqual(['displayName']);
    expect(problems({ ...SPEC, consentMessage: 'x'.repeat(501) })).toEqual(['consentMessage']);
    expect(problems({ ...SPEC, consentMessage: 5 })).toEqual(['consentMessage']);
    const limits: [string, number, number][] = [['maxMinutes', 5, 240], ['segmentSeconds', 60, 900], ['aloneMinutes', 1, 60], ['audioRetentionHours', 0, 720]];
    for (const [key, low, high] of limits) {
      expect(parse({ [key]: low })[key as 'maxMinutes']).toBe(low);
      expect(parse({ [key]: high })[key as 'maxMinutes']).toBe(high);
      for (const bad of [low - 1, high + 1, 1.5, '5', null]) expect(problems({ ...SPEC, [key]: bad })).toEqual([key]);
    }
  });

  it('checks where events are posted', () => {
    expect(parse({ callback: 'http://portal-ai:9105/api/notetaker/worker/acme/events' }).callback).toContain('portal-ai');
    for (const callback of ['', 'nope', 'ftp://x/y', 'file:///etc/passwd', 'https://user:pw@ai.example.com/x', 7]) expect(problems({ ...SPEC, callback })).toEqual(['callback']);
    const only = { ...RULES, callbackHosts: ['ai.example.com'] };
    expect(parse({}, only).callback).toBe(SPEC.callback);
    expect(problems({ ...SPEC, callback: 'https://evil.example.com/x' }, only)).toEqual(['callback']);
    expect(problems({ ...SPEC, callback: 'https://ai.example.com.evil.com/x' }, only)).toEqual(['callback']);
  });

  it('says every wrong field at once (at most ten), and never what was given', () => {
    try {
      parseSpec({ id: '!', org: '!', meetingUrl: 'secret-value', displayName: '', language: '!', maxMinutes: 0, segmentSeconds: 0, aloneMinutes: 0, audioRetentionHours: -1, consentMessage: 3, callback: '!' }, RULES);
      expect.unreachable();
    } catch (error) {
      const failure = error as WorkerError;
      expect(failure.fields).toHaveLength(10);
      expect(failure.message).not.toContain('secret-value');
    }
    expect(problems('nothing')).toEqual(['id', 'org', 'meetingUrl', 'displayName', 'maxMinutes', 'segmentSeconds', 'aloneMinutes', 'callback']);
    expect(problems(null)).toContain('id');
    expect(problems([])).toContain('id');
  });
});
