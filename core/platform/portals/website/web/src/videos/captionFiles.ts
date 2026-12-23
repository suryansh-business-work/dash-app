/** Captions as files: WebVTT written from the lines, and WebVTT or SubRip read back into lines. */
import type { Cue } from '../api.ts';

const pad = (n: number, size = 2) => String(n).padStart(size, '0');

/** 3723004 ms → "01:02:03.004". */
export function stamp(ms: number): string {
  const t = Math.max(0, Math.round(ms));
  return `${pad(Math.floor(t / 3_600_000))}:${pad(Math.floor(t / 60_000) % 60)}:${pad(Math.floor(t / 1000) % 60)}.${pad(t % 1000, 3)}`;
}

/** The lines as WebVTT, the way the server writes them. */
export function toVtt(cues: readonly Cue[]): string {
  const blocks = cues.map((c, i) => {
    const text = c.text.replace(/-->/g, '->').split('\n').filter((l) => l.trim()).join('\n');
    return `\n${i + 1}\n${stamp(c.start)} --> ${stamp(c.end)}\n${text}\n`;
  });
  return `WEBVTT\n${blocks.join('')}`;
}

/** "01:02:03.004", "02:03,004" or "3.5" → milliseconds; NaN for anything else. */
export function toMs(time: string): number {
  const m = /^(?:(\d+):)?(\d{1,2}):(\d{2})[.,](\d{1,3})$/.exec(time.trim());
  if (!m) return Number.NaN;
  const [, h = '0', min, s, frac] = m;
  return ((Number(h) * 60 + Number(min)) * 60 + Number(s)) * 1000 + Number(frac!.padEnd(3, '0'));
}

/**
 * The lines of a WebVTT or SubRip file. Blocks without a time line (the header, notes, styles) are left out, and so
 * are lines without words; markup like `<v Speaker>` or `<i>` is taken off.
 */
export function readCaptions(file: string): Cue[] {
  const out: Cue[] = [];
  for (const block of file.replace(/\r\n?/g, '\n').split(/\n\s*\n/)) {
    const lines = block.split('\n');
    const at = lines.findIndex((l) => l.includes('-->'));
    if (at < 0) continue;
    const [from = '', to = ''] = lines[at]!.split('-->');
    const start = toMs(from);
    const end = toMs(to.trim().split(/\s+/)[0]!);
    const text = lines.slice(at + 1).map((l) => l.replace(/<[^>]*>/g, '').trim()).filter(Boolean).join('\n');
    if (Number.isFinite(start) && Number.isFinite(end) && text) out.push({ start, end, text });
  }
  return out;
}

/** Milliseconds as the seconds a person edits ("12.5"), and back. */
export const asSeconds = (ms: number) => String(ms / 1000);
export const asMs = (seconds: number | string) => Math.round(Number(seconds) * 1000);
