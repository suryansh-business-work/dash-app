import { describe, expect, it } from 'vitest';
import { MEETING_KINDS, MEETING_LANGUAGES, MEETING_STATUSES, meetingKindLabel } from './meetingKinds.ts';

describe('the words of a note taker', () => {
  it('names a kind, and keeps what it does not know', () => {
    expect(meetingKindLabel('standup')).toBe('Standup');
    expect(meetingKindLabel('retro')).toBe('retro');
    expect(MEETING_KINDS.map((k) => k.value)).toContain('interview');
  });
  it('offers languages and every status with a tone', () => {
    expect(MEETING_LANGUAGES.map((l) => l.value)).toEqual(['mixed', 'auto', 'hi', 'en']);
    for (const s of Object.values(MEETING_STATUSES)) expect(['neutral', 'good', 'warn', 'bad', 'info']).toContain(s.tone);
    expect(MEETING_STATUSES['waiting-admission']?.label).toBe('Waiting to be let in');
  });
});
