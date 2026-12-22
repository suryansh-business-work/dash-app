import { describe, expect, it } from 'vitest';
import { stressStartSchema, suiteList } from './schemas.ts';

const test = { scenario: 'load', users: 10, durationSeconds: 60, rampSeconds: 10, target: 'https://api.staging.example.com/health' };
const valid = (target: string) => stressStartSchema(50, 120, 'staging.example.com').isValidSync({ ...test, target });

describe('stress test targets', () => {
  it('lets https addresses on the staging host through, and nothing else', () => {
    expect([
      'https://staging.example.com', 'https://api.staging.example.com/a?b=1', 'https://staging.example.com:443/',
    ].map(valid)).toEqual([true, true, true]);
    expect([
      'http://staging.example.com', 'https://example.com', 'https://staging.example.com.evil.net', 'https://user@staging.example.com', 'https://staging.example.com:8443', 'not an address', '',
    ].map(valid)).toEqual([false, false, false, false, false, false, false]);
  });
});

describe('suites', () => {
  it('are told apart by commas and trimmed', () => {
    expect(suiteList(' login, cart ,, ')).toEqual(['login', 'cart']);
    expect(suiteList('')).toEqual([]);
  });
});
