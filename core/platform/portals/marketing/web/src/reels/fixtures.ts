/** Reels for the tests of the studio. */
import { record } from '@dashapp/platform-ui/testing';
import { API } from '../fixtures.ts';
import type { Clip, Detail, Job, Reel, Source, Timeline } from './api.ts';

export const R = `${API}/reels`;
export const source = (url: string, mime: string, name = 'file', ms = 0): Source => ({ kind: 'upload', url, name, mime, thumb: '', ms });
export const clip = (id: string, kind: Clip['kind'], more: Partial<Clip> = {}): Clip => ({
  id, kind, label: '', source: null, start: 0, duration: 4000, trim: 0, volume: 1, text: '', x: 50, y: 50, size: 48, color: '#ffffff', ...more,
});
export const walk = clip('c1', 'video', { label: 'Walk', source: source('https://cdn.example/walk.mp4', 'video/mp4', 'walk.mp4', 9000), duration: 4000 });
export const words = clip('c2', 'text', { text: 'Hello there', start: 500, duration: 2000, y: 80, color: '#ffcc00' });
export const song = clip('c3', 'audio', { label: 'Song', source: source('https://cdn.example/song.mp3', 'audio/mpeg', 'song.mp3', 20000), duration: 6000, volume: 0 });
export const door = clip('c4', 'image', { source: source('https://cdn.example/door.png', 'image/png', 'door.png'), start: 4000, duration: 3000 });

export const timeline = (more: Partial<Timeline> = {}): Timeline => ({
  version: 1, aspect: '9:16',
  tracks: [
    { id: 't1', kind: 'video', name: 'Video', clips: [walk, door] },
    { id: 't2', kind: 'audio', name: 'Audio', clips: [song] },
    { id: 't3', kind: 'text', name: 'Text', clips: [words] },
  ],
  subtitles: [{ start: 0, end: 2000, text: 'First line' }, { start: 2000, end: 4000, text: 'Second line' }],
  voice: { script: 'First line. Second line.', language: 'en', wpm: 150 },
  ...more,
});

export const reel = (id: string, values: object = {}, more: Partial<Reel> = {}): Reel => ({
  ...record({ name: 'Spring', status: 'draft', aspect: '9:16', platform: 'instagram', caption: 'Hello', durationMs: 7000, revision: 3, ...values } as never, { id }), ...more,
});
export const job = (id: string, more: Partial<Job> = {}): Job => ({
  id, reel: 'r1', format: 'mp4', resolution: '1080p', status: 'queued', progress: 0, fileUrl: '', error: '', versionNumber: 3, durationMs: 7000,
  createdAt: '2027-01-02T10:00:00Z', finishedAt: '', ...more,
});
export const detail = (more: Partial<Detail> = {}): Detail => ({
  reel: reel('r1'), timeline: timeline(),
  versions: [
    { id: 'v3', number: 3, origin: 'chat-edit', note: 'Changed by chat with AI', durationMs: 7000, at: '2027-01-02T10:00:00Z', by: 'sam@acme.com' },
    { id: 'v2', number: 2, origin: 'strange', note: '', durationMs: 6000, at: '2027-01-01T10:00:00Z', by: 'sam@acme.com' },
    { id: 'v1', number: 1, origin: 'save', note: '', durationMs: 0, at: '2027-01-01T09:00:00Z', by: 'sam@acme.com' },
  ],
  variants: [{ id: 'r2', name: 'Spring Square', aspect: '1:1', platform: 'threads', status: 'draft', variantLabel: 'Square' }],
  parent: null, exports: [], ...more,
});
