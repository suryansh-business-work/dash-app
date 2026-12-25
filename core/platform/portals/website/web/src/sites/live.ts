/**
 * Live blocks in the designer: what each one can be told, and how it looks now. The server draws them (`live-blocks`),
 * in the preview and again when a visitor opens the page, so both show the same.
 */
import { useDebounced } from '@dashapp/platform-ui';
import { useEffect, useMemo, useState } from 'react';
import { post, type Rec, txt } from '../api.ts';
import { useSite } from '../common.tsx';

export type LiveKind = 'posts' | 'jobs' | 'offers' | 'plans' | 'social' | 'videos' | 'video' | 'form' | 'items' | 'pager' | 'categories' | 'field';
export type Options = Record<string, string | number | boolean>;

type Choices = ReadonlyArray<readonly [string, string]>;
export type OptionField = Readonly<{
  key: string;
  label: string;
  type: 'choice' | 'text' | 'number' | 'switch' | 'picture' | 'category';
  options?: Choices;
  /** What applies while nothing is set. */
  normal?: string | number | boolean;
  max?: number;
  help?: string;
  /** Shown only for these values of another option. */
  when?: readonly [string, readonly string[]];
}>;

const LAYOUTS: Choices = [['grid', 'Cards beside each other'], ['list', 'One below the other'], ['slider', 'A row to swipe']];
const layout: OptionField = { key: 'layout', label: 'Layout', type: 'choice', options: LAYOUTS, normal: 'grid' };
const columns = (normal: number): OptionField => ({ key: 'columns', label: 'Columns', type: 'number', normal, max: 4, when: ['layout', ['grid']] });
const empty: OptionField = { key: 'empty', label: 'Words while there is nothing', type: 'text', help: 'Blank shows “Nothing here yet.”' };
const picture: OptionField = { key: 'picture', label: 'Show pictures', type: 'switch', normal: true };
const summary: OptionField = { key: 'summary', label: 'Show the summary', type: 'switch', normal: true };
const plays: OptionField[] = [
  { key: 'autoplay', label: 'Play by itself', type: 'switch', normal: false, help: 'Without sound, as browsers allow only that. Visitors can turn it on.' },
  { key: 'loop', label: 'Start again at the end', type: 'switch', normal: false },
];
const date: OptionField = { key: 'date', label: 'Show the date and author', type: 'switch', normal: true };

export const LIVE_FIELDS: Record<LiveKind, readonly OptionField[]> = {
  posts: [
    { key: 'source', label: 'What to show', type: 'choice', normal: 'blog', options: [['blog', 'Blog posts'], ['newsroom', 'Newsroom'], ['products', 'Products'], ['solutions', 'Solutions'], ['case-studies', 'Case studies'], ['newsletter', 'Newsletter issues']] },
    { key: 'count', label: 'How many', type: 'number', normal: 3, max: 48 },
    { key: 'category', label: 'Category', type: 'category', when: ['source', ['blog', 'products', 'solutions']] },
    { key: 'tag', label: 'Only with this tag', type: 'text' },
    layout, columns(3), picture, summary, date, empty,
  ],
  jobs: [
    { key: 'count', label: 'How many', type: 'number', normal: 10, max: 48 },
    { key: 'category', label: 'Only this department', type: 'text' },
    layout, columns(2), summary, empty,
  ],
  offers: [
    { key: 'count', label: 'How many', type: 'number', normal: 3, max: 12 }, columns(3),
    { key: 'empty', label: 'Words between two offers', type: 'text', help: 'Blank shows nothing at all' },
  ],
  plans: [
    { key: 'url', label: 'Where the buttons go', type: 'text', help: 'Like /contact. Blank shows no buttons.' }, columns(3),
    { key: 'benefits', label: 'Show what each plan gets', type: 'switch', normal: true },
    { key: 'table', label: 'Add a table to compare them', type: 'switch', normal: false },
    empty,
  ],
  social: [
    { key: 'names', label: 'Add the name of each account', type: 'switch', normal: false },
    { key: 'empty', label: 'Words while there are none', type: 'text', help: 'Blank shows nothing at all. The links are the profile links of Marketing’s active accounts.' },
  ],
  videos: [
    { key: 'kind', label: 'Which', type: 'choice', normal: 'video', options: [['video', 'Videos'], ['reel', 'Short upright videos']] },
    { key: 'topic', label: 'Topic', type: 'category' },
    { key: 'count', label: 'How many', type: 'number', normal: 6, max: 24 },
    layout, columns(3), summary, ...plays, empty,
  ],
  video: [
    { key: 'url', label: 'Video link', type: 'text', help: 'YouTube, Vimeo, or an https link to an MP4 or WebM file' },
    { key: 'title', label: 'What it shows', type: 'text', help: 'Read out to people who cannot see it' },
    { key: 'poster', label: 'Picture before it plays', type: 'picture', help: 'For a video file' },
    { key: 'upright', label: 'Upright, like on a phone', type: 'switch', normal: false }, ...plays,
  ],
  form: [
    { key: 'form', label: 'Form', type: 'choice', normal: 'contact', options: [['contact', 'Write to us'], ['newsletter', 'Newsletter'], ['application', 'Apply for a job']] },
    { key: 'formType', label: 'Filed as', type: 'choice', normal: 'contact', options: [['contact', 'Contact'], ['demo', 'Demo'], ['quote', 'Quote'], ['other', 'Other']], when: ['form', ['contact']] },
    { key: 'phone', label: 'Ask for the phone', type: 'switch', normal: false, when: ['form', ['contact']] },
    { key: 'company', label: 'Ask for the company', type: 'switch', normal: false, when: ['form', ['contact']] },
    { key: 'name', label: 'Ask for the name', type: 'switch', normal: false, when: ['form', ['newsletter']] },
    { key: 'job', label: 'Web address of the job', type: 'text', help: 'Like backend-engineer. On a job’s own page it is known.', when: ['form', ['application']] },
    { key: 'button', label: 'Button', type: 'text' },
    { key: 'thanks', label: 'Words after it is sent', type: 'text' },
  ],
  items: [{ key: 'pageSize', label: 'How many on a page', type: 'number', normal: 12, max: 48 }, layout, columns(3), picture, summary, date, empty],
  pager: [],
  categories: [],
  field: [
    { key: 'field', label: 'What to show', type: 'choice', normal: 'title', options: [
      ['title', 'Title'], ['summary', 'Summary'], ['image', 'Picture'], ['meta', 'Date and author'], ['price', 'Price'], ['body', 'Text'], ['features', 'Features'],
      ['tags', 'Tags'], ['facts', 'Facts, like place and pay'], ['buttons', 'Buttons'], ['back', 'Link back to the list'],
    ] },
  ],
};

/** The options to ask about now: some depend on another one. */
export function shownFields(kind: LiveKind, options: Options): OptionField[] {
  const fields = LIVE_FIELDS[kind];
  return fields.filter(({ when }) => {
    if (!when) return true;
    const other = fields.find((f) => f.key === when[0]);
    return !other || when[1].includes(String(options[when[0]] ?? other.normal));
  });
}

/** The options worth keeping: not those that say what applies anyway, and none of another kind. */
export function keptOptions(kind: LiveKind, options: Options): Options {
  const kept = shownFields(kind, options).filter((f) => options[f.key] !== undefined && options[f.key] !== '' && options[f.key] !== f.normal);
  return Object.fromEntries(kept.map((f) => [f.key, options[f.key]!]));
}

export const escapeHtml = (s: string) =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const plainText = (s: string) => s.replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');

/** A live block in a design's HTML; the server reads exactly this form. */
export const liveTag = (kind: LiveKind, options: Options) =>
  `<cms-live data-kind="${kind}" data-options="${escapeHtml(JSON.stringify(keptOptions(kind, options)))}"></cms-live>`;
export const LIVE_TAG = /<cms-live data-kind="([a-z]+)" data-options="([^"]*)"><\/cms-live>/g;

/** The most the server draws for one page. */
const MOST = 40;

/** Every different live block of `html`, as the server is asked for it. */
export function liveIn(html: string): Array<{ tag: string; kind: string; options: Options }> {
  const found = new Map<string, { tag: string; kind: string; options: Options }>();
  for (const [tag, kind, options] of html.matchAll(LIVE_TAG)) {
    if (found.has(tag)) continue;
    let read: Options = {};
    try {
      read = JSON.parse(plainText(options!)) as Options;
    } catch {
      // Written by hand and broken: the server draws it without options too.
    }
    found.set(tag, { tag, kind: kind!, options: read });
  }
  return [...found.values()].slice(0, MOST);
}

/** How the live blocks of `html` look now, by tag. Asks the server a moment after the last change. */
export function useLive(html: string, site: string | null, page: Rec | null): { drawn: Record<string, string>; problem: string | null } {
  const { org } = useSite();
  const template = page && txt(page, 'kind').startsWith('collection-') ? page.id : null;
  const asked = useDebounced(useMemo(() => JSON.stringify(liveIn(html)), [html]), 400);
  const [state, setState] = useState<{ drawn: Record<string, string>; problem: string | null }>({ drawn: {}, problem: null });
  useEffect(() => {
    const blocks = JSON.parse(asked) as ReturnType<typeof liveIn>;
    if (!blocks.length) return undefined;
    let current = true;
    const body = { ...(site ? { site } : {}), ...(template ? { page: template } : {}), blocks: blocks.map(({ kind, options }) => ({ kind, options })) };
    post<{ blocks: string[] }>(org, 'live-blocks', body).then(
      (answer) => { if (current) setState({ drawn: Object.fromEntries(blocks.map((b, i) => [b.tag, answer.blocks[i]!])), problem: null }); },
      (error: Error) => { if (current) setState((s) => ({ ...s, problem: error.message })); },
    );
    return () => { current = false; };
  }, [org, site, template, asked]);
  return state;
}
