import { readdir } from 'node:fs/promises';
import { describe, expect, it } from 'vitest';
import { SegmentPipeline, type PipelineOptions } from '../src/sessions/pipeline.js';
import { SpeechError, type SpeechEngine, type SpokenLine } from '../src/stt/engine.js';
import { FakeChannel, FakeEngine, part, tempDir } from './helpers/world.js';
import { entries } from './helpers/quiet.js';

interface Rig {
  dir: string;
  engine: FakeEngine;
  channel: FakeChannel;
  pipeline: SegmentPipeline;
  clock: { t: number };
}

async function rig(over: Partial<PipelineOptions> = {}): Promise<Rig> {
  const dir = await tempDir();
  const engine = new FakeEngine();
  const channel = new FakeChannel();
  const clock = { t: 1_000_000 };
  const pipeline = new SegmentPipeline({ session: 'm1-1', dir, language: 'en', retentionHours: 0, engine, channel, now: () => clock.t, ...over });
  return { dir, engine, channel, pipeline, clock };
}

const told = (r: Rig): Record<string, unknown>[] => r.channel.sent;

describe('turning recorded parts into events', () => {
  it('waits for a part to be complete, and tells the portal each one in order with times from the start of the recording', async () => {
    const r = await rig();
    await part(r.dir, 0, 2);
    await r.pipeline.scan(false);
    await r.pipeline.drain();
    expect(told(r)).toEqual([]); // the only part is still being written
    expect(r.pipeline.total).toBe(0);

    await part(r.dir, 1, 3);
    await r.pipeline.scan(false);
    await r.pipeline.drain();
    expect(told(r)).toHaveLength(1);
    expect(told(r)[0]).toEqual({
      event: 'segment',
      session: 'm1-1',
      index: 0,
      startMs: 0,
      seconds: 2,
      audioKept: false,
      lines: [{ startMs: 500, endMs: 1500, speaker: '', text: 'Hello everyone' }],
    });

    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(told(r).map((e) => [e.index, e.startMs])).toEqual([[0, 0], [1, 2000]]);
    expect((told(r)[1]?.lines as SpokenLine[])[0]).toMatchObject({ startMs: 2500, endMs: 3500 });
    expect(r.pipeline.total).toBe(2);
    // Scanning again does not tell a part twice.
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(told(r)).toHaveLength(2);
    expect(r.engine.calls.map((c) => c.language)).toEqual(['en', 'en']);
  });

  it('sends no sound that is only silence to the speech engine', async () => {
    const r = await rig();
    await part(r.dir, 0, 2, false);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(r.engine.calls).toHaveLength(0);
    expect(told(r)[0]).toMatchObject({ index: 0, lines: [], audioKept: false });
    expect(told(r)[0]).not.toHaveProperty('status');
  });

  it('drops the tail of a stopped recording that is shorter than a second, without telling the portal', async () => {
    const r = await rig();
    await part(r.dir, 0, 2);
    await part(r.dir, 1, 0.4);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(told(r).map((e) => e.index)).toEqual([0]);
    expect(r.pipeline.total).toBe(1);
    expect(await readdir(r.dir)).toEqual([]);
    expect(await r.pipeline.recordedSeconds(true)).toBe(2.4);
    await r.pipeline.deleteAudio(1); // nothing to delete, nothing to complain about
  });

  it('tells a part that could not be turned into text as failed, with a sentence that quotes nothing', async () => {
    const r = await rig();
    r.engine.fail = new SpeechError('The speech service answered 401', false);
    await part(r.dir, 0, 2);
    await part(r.dir, 1, 2);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(told(r)[0]).toMatchObject({ status: 'failed', error: 'The speech service answered 401', lines: [], audioKept: false });
    r.engine.fail = new Error('connect ECONNREFUSED 10.0.0.5:8000 key=abc');
    await part(r.dir, 2, 2);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(told(r)[2]).toMatchObject({ status: 'failed', error: 'The part could not be turned into text' });
    expect(JSON.stringify(entries())).not.toContain('ECONNREFUSED');
  });

  it('cuts what the portal would refuse: too many lines, a line that is too long', async () => {
    const r = await rig();
    r.engine.lines = Array.from({ length: 5_200 }, (_, n) => ({ startMs: n, endMs: n + 1, speaker: '', text: n === 0 ? 'x'.repeat(2_500) : 'word' }));
    await part(r.dir, 0, 2);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    const lines = told(r)[0]?.lines as SpokenLine[];
    expect(lines).toHaveLength(5_000);
    expect(lines[0]?.text).toHaveLength(2_000);
  });
});

describe('what happens to the audio', () => {
  it('is deleted as soon as the part is done when the portal asked for no retention', async () => {
    const r = await rig({ retentionHours: 0 });
    await part(r.dir, 0, 2);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(await readdir(r.dir)).toEqual([]);
    expect(await r.pipeline.recordedSeconds(true)).toBe(2);
  });

  it('is kept for the hours the portal asked, then deleted by the purge', async () => {
    const r = await rig({ retentionHours: 2 });
    await part(r.dir, 0, 2);
    await part(r.dir, 1, 2);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(told(r).map((e) => e.audioKept)).toEqual([true, true]);
    expect(await readdir(r.dir)).toEqual(['seg0000.wav', 'seg0001.wav']);

    expect(await r.pipeline.purge()).toBe(0);
    r.clock.t += 2 * 3_600_000 - 1;
    expect(await r.pipeline.purge()).toBe(0);
    r.clock.t += 1;
    expect(await r.pipeline.purge()).toBe(2);
    expect(await readdir(r.dir)).toEqual([]);
    expect(await r.pipeline.purge()).toBe(0);
    expect(await r.pipeline.recordedSeconds(true)).toBe(4);
  });

  it('is deleted when the portal says so, whenever it says so, and its length still counts once', async () => {
    const r = await rig({ retentionHours: 5 });
    await part(r.dir, 0, 2);
    await part(r.dir, 1, 2);
    await r.pipeline.scan(false);
    await r.pipeline.drain();
    await r.pipeline.deleteAudio(0);
    await r.pipeline.deleteAudio(0);
    expect(await readdir(r.dir)).toEqual(['seg0001.wav']);
    expect(await r.pipeline.recordedSeconds(false)).toBe(4);
    await expect(r.pipeline.deleteAudio(1)).rejects.toMatchObject({ code: 'NOT_READY', status: 409 });
    await expect(r.pipeline.deleteAudio(7)).rejects.toMatchObject({ code: 'NOT_FOUND', status: 404 });
  });

  it('is kept, not lost, when the part failed and retention is on', async () => {
    const r = await rig({ retentionHours: 1 });
    r.engine.fail = new SpeechError('The speech service did not answer', true);
    await part(r.dir, 0, 2);
    await r.pipeline.scan(true);
    await r.pipeline.drain();
    expect(told(r)[0]).toMatchObject({ status: 'failed', audioKept: true });
  });
});

describe('stopping', () => {
  it('cancels the part being worked on and tells nothing more', async () => {
    let started!: () => void;
    const begun = new Promise<void>((resolve) => (started = resolve));
    const engine: SpeechEngine = {
      name: 'slow',
      transcribe: (request) =>
        new Promise((_resolve, reject) => {
          started();
          request.signal.addEventListener('abort', () => reject(new SpeechError('The work was cancelled', false)));
        }),
    };
    const r = await rig({ engine });
    await part(r.dir, 0, 2);
    await part(r.dir, 1, 2);
    await r.pipeline.scan(true);
    await begun;
    await r.pipeline.stop();
    expect(told(r)).toEqual([]);
    await part(r.dir, 2, 2);
    await r.pipeline.scan(true);
    expect(r.pipeline.total).toBe(2);
  });
});
