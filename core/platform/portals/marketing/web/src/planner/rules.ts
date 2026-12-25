/** What the planner's pages work out themselves: what a network still needs, the next time of a weekday, hashtags. */
import type { BulkAnswer, NetworkRule, Planner, Target } from './api.ts';

export const WEEKDAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];

export const FORMATS: Record<string, string> = { post: 'Post', carousel: 'Carousel', reel: 'Reel', story: 'Story' };

/** A post as one network would get it; `media` are the addresses in order, `format` is empty when nothing was picked. */
export type Draft = { text: string; media: string[]; link: string; format: string; comment: string };

const ending = (address: string) => /\.(\w+)$/.exec(address.split(/[?#]/)[0]!)?.[1]?.toLowerCase() ?? '';
const isPicture = (address: string) => ['jpg', 'jpeg', 'png', 'webp', 'gif', 'avif'].includes(ending(address));
const isVideo = (address: string) => ['mp4', 'mov', 'm4v', 'webm'].includes(ending(address));

/** What it goes out as when nothing was picked: a carousel when there are several pictures and the network takes one. */
export const formatOf = (rule: NetworkRule, d: Draft): string => d.format || (d.media.length > 1 && rule.formats.includes('carousel') ? 'carousel' : 'post');

function shapeNeeds(rule: NetworkRule, d: Draft): string[] {
  const format = formatOf(rule, d);
  const first = d.media[0];
  if (format === 'carousel') {
    if (d.media.length < 2 || d.media.length > rule.most) return [`2 to ${rule.most} pictures for a carousel`];
    return rule.pictures && d.media.some(isVideo) ? ['pictures only in a carousel'] : [];
  }
  if (format === 'reel' && (!first || isPicture(first))) return ['a video for a reel'];
  if (format === 'story' && !first) return ['a picture or video for a story'];
  return d.media.length > 1 && rule.drops !== 'all' ? ['only one picture or video'] : [];
}

/** What stands between this post and its network; the server checks the same before it goes out. */
export function stillNeeds(rule: NetworkRule, d: Draft): string[] {
  const out: string[] = [];
  const under = rule.id === 'threads' && d.link && !d.text.includes(d.link) ? d.link.length + 2 : 0;
  const length = [...d.text].length + under;
  if (length > rule.max) out.push(`${length - rule.max} characters too many`);
  if (!d.text && (rule.text || (d.media.length === 0 && !d.link))) out.push('a text');
  if (rule.media && d.media.length === 0) out.push(rule.media === 'video' ? 'a video' : 'an image or a video');
  return [...out, ...shapeNeeds(rule, d)];
}

/** What the network leaves out of the post. */
export function staysOut(rule: NetworkRule, d: Draft): string[] {
  const out: string[] = [];
  if (rule.drops === 'all' && d.media.length > 0) out.push('the pictures and videos');
  if (rule.drops === 'video' && d.media.some(isVideo)) out.push('the video');
  if (d.comment && (!rule.comment || formatOf(rule, d) === 'story')) out.push('the first comment');
  return out;
}

/** The narrowest and widest picture a network shows whole, as width by height; a network that is not here takes any. */
const SHAPES: Record<string, { from: number; to: number; say: string }> = {
  instagram: { from: 0.8, to: 1.91, say: '4:5 to 1.91:1' },
  threads: { from: 0.1, to: 10, say: '1:10 to 10:1' },
};
const SMALLEST = 320;

/** What does not fit about a picture's shape and size, or nothing. A story and a reel fill a phone. */
export function shapeProblem(network: string, format: string, width: number, height: number): string | null {
  const ratio = width / height;
  if (width < SMALLEST) return `It is only ${width} pixels wide; use at least ${SMALLEST}, better 1080.`;
  if (format === 'story' || format === 'reel') return Math.abs(ratio - 9 / 16) > 0.03 ? 'A story fits best at 9:16, like 1080 by 1920. This one gets bars or is cut.' : null;
  const s = SHAPES[network];
  return s && (ratio < s.from - 0.005 || ratio > s.to + 0.005) ? `This network takes pictures from ${s.say}. This one is ${width} by ${height}: crop it first.` : null;
}

/** Every address of a post in order, each once. */
export const mediaOf = (first: string, more: string): string[] => [...new Set([first, ...more.split('\n')].map((m) => m.trim()).filter(Boolean))];

/** The next moment a weekday (1 is Monday) and time come round on a clock `offset` minutes ahead of UTC. */
export function nextAt(weekday: number, time: string, offset: number, now = new Date()): string {
  const local = new Date(now.getTime() + offset * 60_000);
  const [h = 0, m = 0] = time.split(':').map(Number);
  const days = (weekday - 1 - ((local.getUTCDay() + 6) % 7) + 7) % 7;
  const at = Date.UTC(local.getUTCFullYear(), local.getUTCMonth(), local.getUTCDate() + days, h, m) - offset * 60_000;
  return new Date(at > now.getTime() ? at : at + 7 * 86_400_000).toISOString();
}

/** Puts hashtags under a text, leaving out the ones it has already. */
export function withTags(text: string, tags: string[]): string {
  const there = new Set(text.toLowerCase().split(/\s+/));
  const fresh = tags.map((t) => `#${t}`).filter((t) => !there.has(t.toLowerCase()));
  return [text.trimEnd(), fresh.join(' ')].filter(Boolean).join('\n\n');
}

/** Every place a post can go: each account, and the network itself where no account is added yet. */
export function places(planner: Planner): Array<Target & { key: string; label: string }> {
  return planner.rules.flatMap((r) => {
    const mine = planner.accounts.filter((a) => a.network === r.id);
    if (mine.length === 0) return [{ key: r.id, network: r.id, account: '', label: r.name }];
    return mine.map((a) => ({ key: `${r.id}:${a.id}`, network: r.id, account: a.id, label: `${r.name}: ${a.name ?? 'unnamed account'}` }));
  });
}

/** "3 posts changed", and why the others did not. */
export function bulkText(r: BulkAnswer, done: string): string {
  const said = `${r.done} ${r.done === 1 ? 'post' : 'posts'} ${done}.`;
  if (r.failed === 0) return said;
  const why = [...new Set(r.results.flatMap((x) => (x.message ? [x.message] : [])))].slice(0, 3).join(' ');
  return `${said} ${r.failed} could not: ${why}`;
}

/** One entry a line, or separated by commas. */
export const entries = (s: string): string[] => s.split(/[\n,]+/).map((x) => x.trim()).filter(Boolean);
