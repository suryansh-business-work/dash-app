import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeRecorder, FakeSound, FakeStream, FakeTrack, stubRecorder } from './fakes.ts';
import { canRecord, clockOf, record, soundName, STEP_MS, waveform } from './recorder.ts';

const stream = () => new FakeStream([new FakeTrack('audio')]) as unknown as MediaStream;

beforeEach(() => { vi.useFakeTimers(); stubRecorder(); });
afterEach(() => { vi.useRealTimers(); });

describe('recorder', () => {
  it('gives the sound with its length and waveform, without the time it was paused', async () => {
    const heard: Array<[number, number]> = [];
    const r = record(stream(), { mostMs: 60_000, onLevel: (level, ms) => heard.push([level, ms]), bitsPerSecond: 32_000 });
    vi.advanceTimersByTime(STEP_MS * 3);
    r.pause();
    r.pause();
    vi.advanceTimersByTime(STEP_MS * 10);
    r.resume();
    r.resume();
    vi.advanceTimersByTime(STEP_MS);
    r.stop();
    r.stop();
    const note = (await r.done)!;
    expect([note.seconds, note.peaks, note.blob.type]).toEqual([0.4, [50, 50, 50, 50], 'audio/webm']);
    expect(heard.at(-1)).toEqual([50, 400]);
    expect(FakeRecorder.all[0]!.options).toEqual({ audioBitsPerSecond: 32_000 });
    expect(FakeSound.all[0]!.closed).toBe(true);
  });

  it('ends by itself, and gives nothing when it is thrown away', async () => {
    const long = record(stream(), { mostMs: STEP_MS * 2 });
    vi.advanceTimersByTime(STEP_MS * 5);
    expect((await long.done)!.seconds).toBe(0.2);
    const r = record(stream(), { mostMs: 1000 });
    r.discard();
    expect(await r.done).toBeNull();
    stubRecorder('');
    const bare = record(stream(), { mostMs: 1000 });
    bare.stop();
    expect((await bare.done)!.blob.type).toBe('audio/webm');
  });

  it('names sounds, shortens waveforms and says times', () => {
    expect([soundName('a', 'audio/ogg'), soundName('a', 'audio/mp4'), soundName('a', '')]).toEqual(['a.ogg', 'a.m4a', 'a.webm']);
    expect(waveform([1, 9, 3, 4], 2)).toEqual([9, 4]);
    expect([clockOf(5.4), clockOf(65)]).toEqual(['0:05', '1:05']);
    vi.stubGlobal('MediaRecorder', undefined);
    expect(canRecord()).toBe(false);
  });
});
