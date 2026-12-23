import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { captureArgs, captureWith } from '../src/audio/capture.js';
import { BYTES_PER_SECOND, WAV_HEADER_BYTES, isSilent, listSegments, secondsOf, segmentPath } from '../src/audio/files.js';
import { monitorOf, pulseSinks, sinkName } from '../src/audio/pulse.js';
import { runTool } from '../src/util/run.js';
import { pause, withTimeout, abortable } from '../src/util/time.js';
import { errorName, log, safeUrl } from '../src/log.js';
import { fakeSpawn } from './helpers/process.js';
import { entries, logged } from './helpers/quiet.js';
import { tempDir, wav } from './helpers/world.js';

describe('the files ffmpeg writes', () => {
  it('counts the seconds of a WAV from its size', () => {
    expect(secondsOf(WAV_HEADER_BYTES + 5 * BYTES_PER_SECOND)).toBe(5);
    expect(secondsOf(WAV_HEADER_BYTES + 16_000)).toBe(0.5);
    expect(secondsOf(10)).toBe(0);
    expect(segmentPath('/w/s1', 7)).toBe(path.join('/w/s1', 'seg0007.wav'));
  });

  it('lists the parts in order, and calls the newest complete only once the recording stopped', async () => {
    const dir = await tempDir();
    expect(await listSegments(path.join(dir, 'nothing'), false)).toEqual([]);
    await writeFile(segmentPath(dir, 1), wav(2));
    await writeFile(segmentPath(dir, 0), wav(3));
    await writeFile(path.join(dir, 'notes.txt'), 'x');
    await mkdir(path.join(dir, 'seg0009.wav.d'));
    const live = await listSegments(dir, false);
    expect(live.map((s) => [s.index, s.seconds, s.ready])).toEqual([[0, 3, true], [1, 2, false]]);
    expect((await listSegments(dir, true)).map((s) => s.ready)).toEqual([true, true]);
  });

  it('tells sound from silence', () => {
    expect(isSilent(wav(1, false))).toBe(true);
    expect(isSilent(wav(1, true))).toBe(false);
    expect(isSilent(Buffer.alloc(WAV_HEADER_BYTES))).toBe(true);
    const quiet = wav(1, false);
    quiet.writeInt16LE(39, 100);
    expect(isSilent(quiet)).toBe(true);
    quiet.writeInt16LE(-40, 100);
    expect(isSilent(quiet)).toBe(false);
    expect(isSilent(quiet, 100)).toBe(true);
  });
});

describe('PulseAudio sinks', () => {
  it('gives every session its own sink with a name PulseAudio accepts', () => {
    expect(sinkName('m1-1')).toMatch(/^note_[0-9a-f]{16}$/);
    expect(sinkName('m1-1')).not.toBe(sinkName('m1_1'));
    expect(monitorOf({ name: 'note_x', module: '7' })).toBe('note_x.monitor');
  });

  it('loads a null sink and unloads it, without a shell', async () => {
    const run = fakeSpawn();
    const sinks = pulseSinks('/usr/bin/pactl', run.spawn);
    const created = sinks.create('m1-1');
    await vi.waitFor(() => run.starts().length === 1);
    await run.latest().end(0, '42\n');
    const sink = await created;
    expect(sink).toEqual({ name: sinkName('m1-1'), module: '42' });
    expect(run.starts()[0]?.slice(0, 2)).toEqual(['/usr/bin/pactl', ['load-module', 'module-null-sink', `sink_name=${sink.name}`, `sink_properties=device.description=${sink.name}`]]);
    const removed = sinks.remove(sink);
    await vi.waitFor(() => run.starts().length === 2);
    await run.latest().end(0);
    await removed;
    expect(run.starts()[1]?.[1]).toEqual(['unload-module', '42']);
  });

  it('fails when pactl answers something that is not a module number', async () => {
    const run = fakeSpawn();
    const created = pulseSinks('pactl', run.spawn).create('m1-1');
    await vi.waitFor(() => run.starts().length === 1);
    await run.latest().end(0, 'Failure: Module initialization failed');
    await expect(created).rejects.toMatchObject({ code: 'AUDIO_FAILED', status: 500 });
  });
});

describe('running a tool', () => {
  it('answers what it printed', async () => {
    const run = fakeSpawn();
    const done = runTool('tool', ['a'], 1000, run.spawn);
    await run.latest().end(0, 'out');
    expect(await done).toBe('out');
  });

  it('fails with its exit code, and when it cannot start, without leaking the system message', async () => {
    const run = fakeSpawn();
    const failed = runTool('tool', [], 1000, run.spawn);
    await run.latest().end(3, '', 'bad thing');
    await expect(failed).rejects.toMatchObject({ code: 'TOOL_FAILED', message: 'tool exited with 3: bad thing' });
    const missing = runTool('tool', [], 1000, run.spawn);
    run.latest().emit('error', new Error('spawn /secret/path ENOENT'));
    await expect(missing).rejects.toMatchObject({ code: 'TOOL_MISSING', message: 'tool could not start' });
  });

  it('kills a tool that takes too long', async () => {
    const run = fakeSpawn();
    const slow = runTool('tool', [], 10, run.spawn);
    await vi.waitFor(() => expect(run.latest().kill).toHaveBeenCalledWith('SIGKILL'));
    await run.latest().end(null);
    await expect(slow).rejects.toMatchObject({ code: 'TOOL_FAILED' });
  });
});

describe('ffmpeg recording', () => {
  it('records the sink into 16 kHz mono WAV parts of the asked length, with a plain header', () => {
    const args = captureArgs('note_x.monitor', '/w/s1', 300);
    expect(args).toEqual(expect.arrayContaining(['-f', 'pulse', '-i', 'note_x.monitor', '-ac', '1', '-ar', '16000', '-c:a', 'pcm_s16le', '-segment_time', '300']));
    expect(args.at(-1)).toBe(path.join('/w/s1', 'seg%04d.wav'));
    expect(args).toContain('+bitexact');
  });

  it('runs until stopped, finishes the part it is writing, and kills ffmpeg that does not finish', async () => {
    const run = fakeSpawn();
    const capture = captureWith('/usr/bin/ffmpeg', run.spawn)('note_x.monitor', '/w/s1', 300);
    expect(capture.running).toBe(true);
    const stopping = capture.stop();
    expect(run.latest().kill).toHaveBeenCalledWith('SIGINT');
    await run.latest().end(0);
    await stopping;
    expect(capture.running).toBe(false);
    await capture.stop();
    expect(run.latest().kill).toHaveBeenCalledTimes(1);
  });

  it('says so when ffmpeg stops by itself, or cannot start', async () => {
    const run = fakeSpawn();
    const capture = captureWith('ffmpeg', run.spawn)('s', '/d', 60);
    run.latest().stderr.write('device lost');
    await run.latest().end(1);
    expect(capture.running).toBe(false);
    expect(entries().at(-1)).toMatchObject({ operation: 'capture.exit', code: 1, detail: 'device lost' });

    const other = fakeSpawn();
    const missing = captureWith('nope', other.spawn)('s', '/d', 60);
    other.latest().emit('error', new Error('ENOENT'));
    await Promise.resolve();
    expect(missing.running).toBe(false);
    expect(entries().at(-1)).toMatchObject({ operation: 'capture.error', name: 'Error' });
  });
});

describe('waiting', () => {
  it('pauses, and stops pausing when told', async () => {
    const began = Date.now();
    await pause(5);
    const stop = new AbortController();
    const waiting = pause(60_000, stop.signal);
    stop.abort();
    await waiting;
    expect(Date.now() - began).toBeLessThan(2_000);
  });

  it('gives the value, or the failure after the time, or when told to stop', async () => {
    expect(await withTimeout(Promise.resolve(5), 1_000, () => new Error('late'))).toBe(5);
    await expect(withTimeout(new Promise(() => undefined), 5, () => new Error('late'))).rejects.toThrow('late');
    const stop = new AbortController();
    const value = abortable(Promise.resolve('a'), stop.signal, () => new Error('stopped'));
    expect(await value).toBe('a');
    const never = abortable(new Promise(() => undefined), stop.signal, () => new Error('stopped'));
    stop.abort();
    await expect(never).rejects.toThrow('stopped');
    await expect(abortable(Promise.resolve(1), stop.signal, () => new Error('already'))).rejects.toThrow('already');
    const failing = new AbortController();
    await expect(abortable(Promise.reject(new Error('inner')), failing.signal, () => new Error('stopped'))).rejects.toThrow('inner');
  });
});

describe('the log', () => {
  it('writes one JSON line with the fields it is given, info to stdout and warnings to stderr', () => {
    log.info('thing.done', { session: 'm1-1', count: 2 });
    log.warn('thing.slow');
    expect(entries()).toMatchObject([
      { level: 'info', component: 'meeting-capture', operation: 'thing.done', session: 'm1-1', count: 2 },
      { level: 'warn', component: 'meeting-capture', operation: 'thing.slow' },
    ]);
    expect(logged.every((l) => l.endsWith('\n'))).toBe(true);
  });

  it('shows a link without its query or credentials, and an error by its kind only', () => {
    expect(safeUrl('https://meet.google.com/abc-defg-hij?authuser=1&token=s3cret')).toBe('https://meet.google.com/abc-defg-hij');
    expect(safeUrl('not a url')).toBe('invalid-url');
    expect(errorName(new TypeError('quotes a page'))).toBe('TypeError');
    expect(errorName('text')).toBe('string');
  });
});
