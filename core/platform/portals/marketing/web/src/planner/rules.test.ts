import { describe, expect, it } from 'vitest';
import { planner } from './fixtures.ts';
import { bulkText, mediaOf, nextAt, places, shapeProblem, staysOut, stillNeeds, withTags, type Draft } from './rules.ts';

describe('planner rules', () => {
  it('says what a network still needs', () => {
    const [instagram, linkedin, x] = planner.rules as [typeof planner.rules[0], typeof planner.rules[0], typeof planner.rules[0]];
    const draft = (more: Partial<Draft> = {}): Draft => ({ text: '', media: [], link: '', format: '', comment: '', ...more });
    const jpg = (n: number) => Array.from({ length: n }, (_, i) => `https://x.example/${i}.jpg`);
    const clip = 'https://x.example/a.mp4?w=1';
    expect(stillNeeds(instagram, draft())).toEqual(['a text', 'an image or a video']);
    expect(stillNeeds({ ...instagram, media: 'video' }, draft({ text: 'Hi' }))).toEqual(['a video']);
    expect(stillNeeds(instagram, draft({ media: jpg(1) }))).toEqual([]);
    expect(stillNeeds(linkedin, draft({ link: 'https://a.example' }))).toEqual(['a text']);
    expect(stillNeeds(x, draft({ text: 'a'.repeat(23) }))).toEqual(['3 characters too many']);
    // Threads puts the link under the text, unless it is in it.
    const threads = { ...x, id: 'threads' };
    expect(stillNeeds(threads, draft({ text: 'a'.repeat(10), link: 'https://a.b' }))).toEqual(['3 characters too many']);
    expect(stillNeeds(threads, draft({ text: 'See https://a.b', link: 'https://a.b' }))).toEqual([]);
    // The format: several pictures are a carousel where there is one.
    expect(stillNeeds(instagram, draft({ media: jpg(3) }))).toEqual([]);
    expect(stillNeeds(instagram, draft({ media: jpg(4) }))).toEqual(['2 to 3 pictures for a carousel']);
    expect(stillNeeds(instagram, draft({ media: jpg(1), format: 'carousel' }))).toEqual(['2 to 3 pictures for a carousel']);
    expect(stillNeeds(linkedin, draft({ text: 'Hi', media: [...jpg(1), clip] }))).toEqual(['pictures only in a carousel']);
    expect(stillNeeds(instagram, draft({ media: jpg(1), format: 'reel' }))).toEqual(['a video for a reel']);
    expect(stillNeeds(linkedin, draft({ text: 'Hi', format: 'reel' }))).toEqual(['a video for a reel']);
    expect(stillNeeds(instagram, draft({ media: ['https://x.example/film'], format: 'reel' }))).toEqual([]);
    expect(stillNeeds(linkedin, draft({ text: 'Hi', format: 'story' }))).toEqual(['a picture or video for a story']);
    expect(stillNeeds(instagram, draft({ media: jpg(2), format: 'post' }))).toEqual(['only one picture or video']);
    expect(stillNeeds(x, draft({ media: jpg(2) }))).toEqual([]);

    expect(staysOut(x, draft({ media: jpg(1), comment: 'First' }))).toEqual(['the pictures and videos']);
    expect(staysOut(linkedin, draft({ media: [clip] }))).toEqual(['the video']);
    expect(staysOut(linkedin, draft({ media: jpg(1) }))).toEqual([]);
    expect(staysOut(instagram, draft({ format: 'story', comment: 'First' }))).toEqual(['the first comment']);
    expect(staysOut({ ...x, comment: false }, draft({ comment: 'First' }))).toEqual(['the first comment']);
    expect(mediaOf(' a ', 'b\n\na\n c')).toEqual(['a', 'b', 'c']);
  });

  it('finds the next time of a weekday on the organization\'s clock', () => {
    // Monday 2026-12-21, 10:00 in India.
    const now = new Date('2026-12-21T04:30:00Z');
    expect(nextAt(1, '18:00', 330, now)).toBe('2026-12-21T12:30:00.000Z');
    expect(nextAt(1, '09:00', 330, now)).toBe('2026-12-28T03:30:00.000Z');
    expect(nextAt(7, '09:00', 330, now)).toBe('2026-12-27T03:30:00.000Z');
  });

  it('adds hashtags once', () => {
    expect(withTags('Hello #New ', ['new', 'acme'])).toBe('Hello #New\n\n#acme');
    expect(withTags('', ['a'])).toBe('#a');
    expect(withTags('Hi #a', ['a'])).toBe('Hi #a');
  });

  it('lists each account, and the network where there is none', () => {
    expect(places(planner).map((p) => p.label)).toEqual(['Instagram: Acme shop', 'Instagram: unnamed account', 'LinkedIn', 'X']);
  });

  it('says how a change of many posts went', () => {
    expect(bulkText({ done: 1, failed: 0, results: [] }, 'changed')).toBe('1 post changed.');
    const bad = { ok: false, message: 'Too late.' };
    expect(bulkText({ done: 2, failed: 2, results: [{ id: '1', ok: true }, { id: '2', ...bad }, { id: '3', ...bad }] }, 'changed')).toBe('2 posts changed. 2 could not: Too late.');
  });
});

describe('the shape of a picture', () => {
  it.each([
    ['instagram', 'post', 1080, 1080, null],
    ['instagram', 'post', 1080, 1350, null],
    ['instagram', 'post', 1080, 1920, 'This network takes pictures from 4:5 to 1.91:1. This one is 1080 by 1920: crop it first.'],
    ['instagram', 'carousel', 2000, 800, 'This network takes pictures from 4:5 to 1.91:1. This one is 2000 by 800: crop it first.'],
    ['instagram', 'story', 1080, 1920, null],
    ['facebook', 'story', 1080, 1080, 'A story fits best at 9:16, like 1080 by 1920. This one gets bars or is cut.'],
    ['linkedin', 'post', 2000, 500, null],
    ['x', 'post', 200, 200, 'It is only 200 pixels wide; use at least 320, better 1080.'],
  ])('%s %s %i by %i', (network, format, w, h, says) => {
    expect(shapeProblem(network, format, w, h)).toBe(says);
  });
});
