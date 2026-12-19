import { describe, expect, it } from 'vitest';
import { formatBytes, inMegabytes } from './bytes.ts';

describe('bytes', () => {
  it('writes sizes as people read them', () => {
    expect([0, 900, 1536, 5 * 1024 ** 2, 1024 ** 5 * 3].map(formatBytes)).toEqual(['0 bytes', '900 bytes', '1.5 KB', '5 MB', '3,072 TB']);
    expect(inMegabytes(1.5 * 1024 ** 2)).toBe(1.5);
  });
});
