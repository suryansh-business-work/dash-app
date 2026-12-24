import { spawn as nodeSpawn } from 'node:child_process';
import path from 'node:path';
import { errorName, log } from '../log.js';
import type { Spawn } from '../util/run.js';

/**
 * ffmpeg recording one PulseAudio source into 16 kHz mono WAV parts: the format speech to text wants, with nothing to
 * convert afterwards.
 */

export interface Capture {
  /** False once ffmpeg has exited, for any reason. */
  readonly running: boolean;
  /** Asks ffmpeg to finish the part it is writing, and waits until it has. */
  stop: () => Promise<void>;
}

export type StartCapture = (source: string, dir: string, segmentSeconds: number) => Capture;

/** How long ffmpeg gets to close its file after SIGINT before it is killed. */
const STOP_GRACE_MS = 10_000;

export function captureArgs(source: string, dir: string, segmentSeconds: number): string[] {
  return [
    '-hide_banner', '-loglevel', 'error', '-nostdin',
    '-f', 'pulse', '-i', source,
    '-ac', '1', '-ar', '16000', '-c:a', 'pcm_s16le',
    // No encoder tag in the header: every part's header is the plain 44 bytes.
    '-fflags', '+bitexact', '-flags:a', '+bitexact',
    '-f', 'segment', '-segment_time', String(segmentSeconds), '-reset_timestamps', '1',
    path.join(dir, 'seg%04d.wav'),
  ];
}

export function captureWith(ffmpeg: string, spawn: Spawn = nodeSpawn): StartCapture {
  return (source, dir, segmentSeconds) => {
    const child = spawn(ffmpeg, captureArgs(source, dir, segmentSeconds), { stdio: ['ignore', 'ignore', 'pipe'] });
    let running = true;
    let stopping = false;
    let err = '';
    child.stderr.on('data', (chunk: Buffer) => {
      err = (err + chunk.toString()).slice(-500);
    });
    const closed = new Promise<void>((resolve) => {
      child.once('error', (error) => {
        running = false;
        log.warn('capture.error', { name: errorName(error) });
        resolve();
      });
      child.once('close', (code) => {
        running = false;
        if (!stopping && code !== 0) log.warn('capture.exit', { code, detail: err.slice(0, 200) });
        resolve();
      });
    });
    return {
      get running() {
        return running;
      },
      async stop() {
        if (!running) return;
        stopping = true;
        child.kill('SIGINT');
        const timer = setTimeout(() => child.kill('SIGKILL'), STOP_GRACE_MS);
        await closed;
        clearTimeout(timer);
      },
    };
  };
}
