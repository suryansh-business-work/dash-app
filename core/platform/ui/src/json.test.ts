import { describe, expect, it } from 'vitest';
import { jsonList } from './json.ts';

describe('a JSON text field read as a list', () => {
  it('parses a list', () => {
    expect(jsonList<number>('[1,2]')).toEqual([1, 2]);
  });

  it('is empty when it is absent, blank, broken or not a list', () => {
    expect(jsonList(undefined)).toEqual([]);
    expect(jsonList('  ')).toEqual([]);
    expect(jsonList('[1,')).toEqual([]);
    expect(jsonList('{"a":1}')).toEqual([]);
  });
});
