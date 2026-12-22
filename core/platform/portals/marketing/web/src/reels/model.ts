/** The timeline of a reel as the editor changes it: pure functions, every change makes a new timeline. */
import type { Clip, Cue, Source, Timeline, Track } from './api.ts';

export const SHAPES: Array<{ value: string; label: string; ratio: number }> = [
  { value: '9:16', label: 'Vertical 9:16', ratio: 9 / 16 },
  { value: '1:1', label: 'Square 1:1', ratio: 1 },
  { value: '4:5', label: 'Portrait 4:5', ratio: 4 / 5 },
  { value: '16:9', label: 'Wide 16:9', ratio: 16 / 9 },
];
export const ratioOf = (aspect: string): number => SHAPES.find((s) => s.value === aspect)?.ratio ?? 9 / 16;
/** The shortest a clip can be, and how finely a clip sits on the timeline. */
export const SHORTEST = 100;
export const STEP = 100;

export const blank = (aspect = '9:16'): Timeline => ({
  version: 1, aspect, subtitles: [], voice: { script: '', language: 'en', wpm: 150 },
  tracks: [{ id: 't1', kind: 'video', name: 'Video', clips: [] }, { id: 't2', kind: 'audio', name: 'Audio', clips: [] }, { id: 't3', kind: 'text', name: 'Text', clips: [] }],
});

/** `0:03.2` for 3200 ms. */
export const clock = (ms: number): string => {
  const total = Math.max(0, Math.round(ms / 100));
  const minutes = Math.floor(total / 600);
  const seconds = (total % 600) / 10;
  return `${minutes}:${seconds < 10 ? '0' : ''}${seconds.toFixed(1)}`;
};

const step = (ms: number): number => Math.round(ms / STEP) * STEP;
export const snap = (ms: number): number => Math.max(0, step(ms));

export const clipsOf = (t: Timeline): Array<{ track: Track; clip: Clip }> => t.tracks.flatMap((track) => track.clips.map((clip) => ({ track, clip })));
export const findClip = (t: Timeline, id: string | null): { track: Track; clip: Clip } | null => clipsOf(t).find((x) => x.clip.id === id) ?? null;

export const lengthOf = (t: Timeline): number => Math.max(0, ...clipsOf(t).map(({ clip }) => clip.start + clip.duration), ...t.subtitles.map((c) => c.end));

const nextId = (t: Timeline): string => `c${Math.max(0, ...clipsOf(t).map(({ clip }) => Number(clip.id.slice(1)) || 0)) + 1}`;

/** What kind of clip a file makes. */
export const clipKind = (mime: string): 'video' | 'image' | 'audio' => (mime.startsWith('audio/') ? 'audio' : mime.startsWith('image/') ? 'image' : 'video');

const edit = (t: Timeline, id: string, change: (c: Clip) => Clip): Timeline => ({
  ...t, tracks: t.tracks.map((track) => ({ ...track, clips: track.clips.map((c) => (c.id === id ? change(c) : c)) })),
});

const trackFor = (t: Timeline, kind: Track['kind']): Track => t.tracks.find((x) => x.kind === kind) ?? { id: `t-${kind}`, kind, name: kind, clips: [] };

const put = (t: Timeline, track: Track, clip: Clip): Timeline => {
  const has = t.tracks.some((x) => x.id === track.id);
  const tracks = has ? t.tracks : [...t.tracks, track];
  return { ...t, tracks: tracks.map((x) => (x.id === track.id ? { ...x, clips: [...x.clips, clip] } : x)) };
};

const endOf = (track: Track): number => Math.max(0, ...track.clips.map((c) => c.start + c.duration));

/** Puts a file on the end of the track that fits it. A picture lasts 3 seconds; a video or sound lasts as long as it is. */
export function addSource(t: Timeline, source: Source): { timeline: Timeline; id: string } {
  const kind = clipKind(source.mime);
  const track = trackFor(t, kind === 'audio' ? 'audio' : 'video');
  const id = nextId(t);
  const duration = kind === 'image' || source.ms <= 0 ? 3000 : source.ms;
  const clip: Clip = { id, kind, label: source.name, source, start: endOf(track), duration, trim: 0, volume: 1, text: '', x: 50, y: 50, size: 56, color: '#ffffff' };
  return { timeline: put(t, track, clip), id };
}

/** A text on top of the picture, from where the playhead is. */
export function addText(t: Timeline, text: string, at: number): { timeline: Timeline; id: string } {
  const id = nextId(t);
  const clip: Clip = { id, kind: 'text', label: '', source: null, start: snap(at), duration: 2000, trim: 0, volume: 1, text, x: 50, y: 80, size: 56, color: '#ffffff' };
  return { timeline: put(t, trackFor(t, 'text'), clip), id };
}

export const changeClip = (t: Timeline, id: string, patch: Partial<Clip>): Timeline => edit(t, id, (c) => ({ ...c, ...patch }));
export const removeClip = (t: Timeline, id: string): Timeline => ({ ...t, tracks: t.tracks.map((x) => ({ ...x, clips: x.clips.filter((c) => c.id !== id) })) });
export const moveClip = (t: Timeline, id: string, start: number): Timeline => changeClip(t, id, { start: snap(start) });

/** Takes `by` ms off the start of a clip (negative: gives them back), keeping the end where it is. */
export const trimStart = (t: Timeline, id: string, by: number): Timeline =>
  edit(t, id, (c) => {
    const cut = Math.max(-Math.min(c.start, c.trim), Math.min(step(by), c.duration - SHORTEST));
    return { ...c, start: c.start + cut, trim: c.trim + cut, duration: c.duration - cut };
  });

export const trimEnd = (t: Timeline, id: string, duration: number): Timeline => changeClip(t, id, { duration: Math.max(SHORTEST, snap(duration)) });

/** Cuts the clip at `at` in two; nothing happens when `at` is not inside it. */
export function split(t: Timeline, id: string, at: number): { timeline: Timeline; id: string | null } {
  const found = findClip(t, id);
  const cut = snap(at);
  if (!found || cut <= found.clip.start + SHORTEST - 1 || cut >= found.clip.start + found.clip.duration - SHORTEST + 1) return { timeline: t, id: null };
  const { clip, track } = found;
  const made = nextId(t);
  const first = cut - clip.start;
  const second: Clip = { ...clip, id: made, start: cut, trim: clip.trim + first, duration: clip.duration - first };
  const tracks = t.tracks.map((x) => (x.id === track.id ? { ...x, clips: [...x.clips.map((c) => (c.id === id ? { ...c, duration: first } : c)), second] } : x));
  return { timeline: { ...t, tracks }, id: made };
}

export const cueAt = (t: Timeline, time: number): Cue | null => t.subtitles.find((c) => time >= c.start && time < c.end) ?? null;
export const visibleAt = (t: Timeline, time: number): Clip[] => clipsOf(t).map((x) => x.clip).filter((c) => time >= c.start && time < c.start + c.duration);

/** Where in a clip's media the playhead is, in seconds. */
export const mediaTime = (c: Clip, time: number): number => (time - c.start + c.trim) / 1000;
