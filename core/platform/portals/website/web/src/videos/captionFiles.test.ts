import { describe, expect, it } from 'vitest';
import { asMs, asSeconds, readCaptions, stamp, toMs, toVtt } from './captionFiles.ts';
import { captionsSchema } from '../schemas.ts';

describe('caption files', () => {
  it('writes WebVTT the way the server does', () => {
    expect(stamp(3_723_004)).toBe('01:02:03.004');
    expect(stamp(-5)).toBe('00:00:00.000');
    expect(toVtt([{ start: 0, end: 1500, text: 'Hi --> there\n\nfriend' }])).toBe('WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.500\nHi -> there\nfriend\n');
    expect(toVtt([])).toBe('WEBVTT\n');
  });

  it('reads WebVTT and SubRip', () => {
    expect(toMs('01:02:03.004')).toBe(3_723_004);
    expect(toMs('02:03,5')).toBe(123_500);
    expect(toMs('soon')).toBeNaN();
    const vtt = 'WEBVTT\n\nNOTE made here\n\n1\n00:00:00.000 --> 00:00:01.500 align:start\n<v Asha>Hello</v>\n\n00:00:02.000 --> 00:00:03.000\n<i></i>\n\nbad --> 00:00:04.000\nNo time';
    expect(readCaptions(vtt)).toEqual([{ start: 0, end: 1500, text: 'Hello' }]);
    const srt = '1\r\n00:00:01,000 --> 00:00:02,500\r\nOne\r\nline two\r\n';
    expect(readCaptions(srt)).toEqual([{ start: 1000, end: 2500, text: 'One\nline two' }]);
    expect(asSeconds(1500)).toBe('1.5');
    expect(asMs('2.25')).toBe(2250);
  });

  it('checks the lines as the server does', async () => {
    const ok = { cues: [{ start: 0, end: 1, text: 'Hi' }, { start: 1, end: 2, text: 'there' }] };
    await expect(captionsSchema.validate(ok)).resolves.toBeTruthy();
    const wrong = { cues: [{ start: 0, end: 3, text: 'Hi' }, { start: 2, end: 1, text: 'x' }] };
    const errors = await captionsSchema.validate(wrong, { abortEarly: false }).catch((e: { inner: Array<{ path: string; message: string }> }) => e.inner);
    expect(errors).toEqual(expect.arrayContaining([
      expect.objectContaining({ path: 'cues[1].end', message: 'End after the start' }),
      expect.objectContaining({ path: 'cues[1].start', message: 'Start after the line before ends' }),
    ]));
    await expect(captionsSchema.validate({})).rejects.toThrow();
  });
});
