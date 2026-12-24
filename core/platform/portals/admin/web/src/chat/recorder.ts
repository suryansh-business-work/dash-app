/** Records sound in the browser: one file, how long it is, and how loud it was along the way. */

export type Recorded = { blob: Blob; seconds: number; peaks: number[] };
export type Recording = {
  /** Ends it and gives the sound; `null` when it was thrown away. */
  done: Promise<Recorded | null>;
  stop: () => void;
  discard: () => void;
  pause: () => void;
  resume: () => void;
};

/** How often the loudness is looked at. */
export const STEP_MS = 100;
/** The steps of a waveform. */
const BARS = 48;

export const canRecord = (): boolean => typeof MediaRecorder !== 'undefined' && Boolean(navigator.mediaDevices?.getUserMedia);

/** The loudest of each part, so a long recording has as many bars as a short one. */
export function waveform(levels: number[], bars = BARS): number[] {
  if (levels.length <= bars) return levels;
  return Array.from({ length: bars }, (_, i) => Math.max(...levels.slice(Math.floor((i * levels.length) / bars), Math.floor(((i + 1) * levels.length) / bars))));
}

/** How loud a stream is now, from 0 to 100. `close` lets go of it. */
export function meter(stream: MediaStream): { level: () => number; close: () => void } {
  const context = new AudioContext();
  const analyser = context.createAnalyser();
  analyser.fftSize = 512;
  context.createMediaStreamSource(stream).connect(analyser);
  const samples = new Uint8Array(analyser.fftSize);
  return {
    level: () => {
      analyser.getByteTimeDomainData(samples);
      const loudest = samples.reduce((most, s) => Math.max(most, Math.abs(s - 128)), 0);
      return Math.min(100, Math.round((loudest / 128) * 100));
    },
    close: () => void context.close(),
  };
}

/** Records `stream` until it is stopped or `mostMs` has passed; `onLevel` hears the loudness of every step. */
export function record(stream: MediaStream, { mostMs, onLevel, bitsPerSecond }: { mostMs: number; onLevel?: (level: number, ms: number) => void; bitsPerSecond?: number }): Recording {
  const recorder = new MediaRecorder(stream, bitsPerSecond ? { audioBitsPerSecond: bitsPerSecond } : undefined);
  const chunks: Blob[] = [];
  const levels: number[] = [];
  const loud = meter(stream);
  let kept = true;
  let ms = 0;
  const timer = setInterval(() => {
    if (recorder.state === 'paused') return;
    ms += STEP_MS;
    levels.push(loud.level());
    onLevel?.(levels.at(-1)!, ms);
    if (ms >= mostMs) stop();
  }, STEP_MS);
  const stop = () => { if (recorder.state !== 'inactive') recorder.stop(); };
  const done = new Promise<Recorded | null>((ready) => {
    recorder.ondataavailable = (e) => chunks.push(e.data);
    recorder.onstop = () => {
      clearInterval(timer);
      loud.close();
      ready(kept ? { blob: new Blob(chunks, { type: recorder.mimeType || 'audio/webm' }), seconds: Math.max(ms, STEP_MS) / 1000, peaks: waveform(levels) } : null);
    };
  });
  recorder.start();
  return {
    done,
    stop,
    discard: () => { kept = false; stop(); },
    pause: () => { if (recorder.state === 'recording') recorder.pause(); },
    resume: () => { if (recorder.state === 'paused') recorder.resume(); },
  };
}

/** The file name a recording gets: `voice-note.ogg`. */
export function soundName(stem: string, mime: string): string {
  const kind = mime.includes('ogg') ? 'ogg' : mime.includes('mp4') ? 'm4a' : 'webm';
  return `${stem}.${kind}`;
}

/** Minutes and seconds. */
export const clockOf = (seconds: number): string => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;
