import { describe, expect, it } from 'vitest';
import type { Source } from './api.ts';
import { addSource, addText, blank, changeClip, clipKind, clipsOf, clock, cueAt, findClip, lengthOf, mediaTime, moveClip, ratioOf, removeClip, snap, split, trimEnd, trimStart, visibleAt } from './model.ts';

const src = (mime: string, ms = 0, name = 'file'): Source => ({ kind: 'url', url: 'https://cdn.example/f', name, mime, thumb: '', ms });

describe('time', () => {
  it('reads as minutes and seconds, and snaps to a tenth', () => {
    expect(clock(3200)).toBe('0:03.2');
    expect(clock(75_000)).toBe('1:15.0');
    expect(clock(-5)).toBe('0:00.0');
    expect(snap(149)).toBe(100);
    expect(snap(-400)).toBe(0);
    expect(ratioOf('1:1')).toBe(1);
    expect(ratioOf('weird')).toBe(9 / 16);
    expect(clipKind('audio/mpeg')).toBe('audio');
    expect(clipKind('image/png')).toBe('image');
    expect(clipKind('video/mp4')).toBe('video');
  });
});

describe('clips', () => {
  it('puts files and text where they belong', () => {
    const empty = blank('1:1');
    expect(empty.aspect).toBe('1:1');
    expect(lengthOf(empty)).toBe(0);
    const a = addSource(empty, src('image/png', 0, 'door'));
    const b = addSource(a.timeline, src('video/mp4', 5000, 'walk'));
    const c = addSource(b.timeline, src('audio/mpeg', 8000, 'song'));
    const d = addSource(c.timeline, src('video/mp4', 0, 'unknown length'));
    const e = addText(d.timeline, 'Hello', 1234);
    const clips = clipsOf(e.timeline).map((x) => [x.track.kind, x.clip.id, x.clip.start, x.clip.duration]);
    expect(clips).toEqual([['video', 'c1', 0, 3000], ['video', 'c2', 3000, 5000], ['video', 'c4', 8000, 3000], ['audio', 'c3', 0, 8000], ['text', 'c5', 1200, 2000]]);
    expect(findClip(e.timeline, 'c5')?.clip.text).toBe('Hello');
    expect(findClip(e.timeline, null)).toBeNull();
    expect(lengthOf(e.timeline)).toBe(11_000);
  });

  it('makes a track that is missing', () => {
    const none = { ...blank(), tracks: [] };
    const a = addSource(none, src('video/mp4', 1000));
    expect(a.timeline.tracks).toHaveLength(1);
    expect(a.timeline.tracks[0]?.id).toBe('t-video');
    const b = addText(a.timeline, 'x', 0);
    expect(b.timeline.tracks.map((t) => t.kind)).toEqual(['video', 'text']);
    const odd = { ...blank(), tracks: [{ id: 't1', kind: 'video' as const, name: 'V', clips: [{ ...addSource(blank(), src('video/mp4')).timeline.tracks[0]!.clips[0]!, id: 'x' }] }] };
    expect(addText(odd, 'y', 0).id).toBe('c1');
  });

  it('changes, moves, trims and removes', () => {
    const { timeline } = addSource(blank(), src('video/mp4', 6000));
    const moved = moveClip(timeline, 'c1', 1049);
    expect(findClip(moved, 'c1')?.clip.start).toBe(1000);
    expect(findClip(changeClip(moved, 'c1', { volume: 0.5 }), 'c1')?.clip.volume).toBe(0.5);
    expect(findClip(changeClip(moved, 'c9', { volume: 0.5 }), 'c1')?.clip.volume).toBe(1);
    const cut = trimStart(moved, 'c1', 1000);
    expect(findClip(cut, 'c1')?.clip).toMatchObject({ start: 2000, trim: 1000, duration: 5000 });
    const back = trimStart(cut, 'c1', -5000);
    expect(findClip(back, 'c1')?.clip).toMatchObject({ start: 1000, trim: 0, duration: 6000 });
    const most = trimStart(moved, 'c1', 99_000);
    expect(findClip(most, 'c1')?.clip.duration).toBe(100);
    expect(findClip(trimEnd(moved, 'c1', 2040), 'c1')?.clip.duration).toBe(2000);
    expect(findClip(trimEnd(moved, 'c1', 0), 'c1')?.clip.duration).toBe(100);
    expect(clipsOf(removeClip(moved, 'c1'))).toEqual([]);
  });

  it('cuts a clip in two', () => {
    const { timeline } = addSource(blank(), src('video/mp4', 6000));
    const cut = split(timeline, 'c1', 2000);
    expect(cut.id).toBe('c2');
    expect(findClip(cut.timeline, 'c1')?.clip.duration).toBe(2000);
    expect(findClip(cut.timeline, 'c2')?.clip).toMatchObject({ start: 2000, trim: 2000, duration: 4000 });
    for (const [id, at] of [['c1', 0], ['c1', 6000], ['c1', 40], ['nope', 100]] as const) {
      expect(split(timeline, id, at)).toEqual({ timeline, id: null });
    }
  });

  it('knows what shows at a moment', () => {
    const { timeline } = addSource(blank(), src('video/mp4', 2000));
    const withCue = { ...timeline, subtitles: [{ start: 500, end: 900, text: 'Hi' }] };
    expect(visibleAt(withCue, 1999)).toHaveLength(1);
    expect(visibleAt(withCue, 2000)).toHaveLength(0);
    expect(cueAt(withCue, 600)?.text).toBe('Hi');
    expect(cueAt(withCue, 900)).toBeNull();
    expect(lengthOf({ ...withCue, subtitles: [{ start: 0, end: 9000, text: '' }] })).toBe(9000);
    expect(mediaTime({ ...findClip(timeline, 'c1')!.clip, trim: 1000 }, 500)).toBe(1.5);
  });
});
