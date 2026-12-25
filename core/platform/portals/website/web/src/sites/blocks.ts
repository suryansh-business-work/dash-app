/**
 * The designer's building blocks and the HTML they make. A design is saved as its blocks (to edit again) and as the
 * HTML they render to (what the site serves). Text is escaped; links, images and styles take only safe values; a
 * component block is the `<cms-fragment>` placeholder the server swaps for the live component, and a live block (latest
 * posts, a form…) the `<cms-live>` placeholder it fills in.
 */
import { escapeHtml, LIVE_FIELDS, LIVE_TAG, liveTag, type LiveKind, type Options } from './live.ts';

export { escapeHtml };

export type BlockType =
  | 'heading' | 'text' | 'image' | 'button' | 'list' | 'quote' | 'divider' | 'spacer' | 'html' | 'component'
  | 'section' | 'columns' | 'column' | LiveKind;

/** How one block looks; colours are a hex code or one of the site's tokens, `var(--color-primary)`. */
export type BlockStyle = {
  color?: string; background?: string; align?: 'left' | 'center' | 'right'; padding?: number; width?: number; radius?: number; hide?: 'phone' | 'desktop';
};

export type Block = {
  id: string;
  type: BlockType;
  text?: string;
  level?: 1 | 2 | 3;
  src?: string;
  alt?: string;
  href?: string;
  cite?: string;
  size?: number;
  html?: string;
  key?: string;
  className?: string;
  /** What stands inside a section, a row of columns or a column. */
  children?: Block[];
  /** How wide a section's content is. */
  wide?: 'narrow' | 'full';
  /** Which column is the wide one. */
  ratio?: 'left' | 'right';
  /** The columns' content in the middle of their height. */
  middle?: boolean;
  options?: Options;
  style?: BlockStyle;
};

type Named = ReadonlyArray<readonly [BlockType, string]>;
export const BLOCK_TYPES: Named = [
  ['heading', 'Heading'], ['text', 'Paragraph'], ['image', 'Image'], ['button', 'Button'], ['list', 'List'], ['quote', 'Quote'],
  ['divider', 'Divider'], ['spacer', 'Spacer'], ['section', 'Section'], ['columns', 'Columns'], ['video', 'Video'],
  ['posts', 'Latest content'], ['jobs', 'Open jobs'], ['offers', 'Offers'], ['plans', 'Plans and prices'], ['social', 'Social profiles'], ['videos', 'Video library'], ['form', 'Form'],
  ['html', 'HTML'], ['component', 'Component'],
];
/** Blocks that only work on the list page or the item page of a collection. */
export const LIST_BLOCKS: Named = [['items', 'Items of the list'], ['pager', 'Page links'], ['categories', 'Category links'], ['field', 'Part of the page']];
export const ITEM_BLOCKS: Named = [['field', 'Part of the item']];
export const BLOCK_NAMES = Object.fromEntries([...BLOCK_TYPES, ...LIST_BLOCKS, ...ITEM_BLOCKS, ['column', 'Column']]) as Record<BlockType, string>;

export const isLive = (type: BlockType): type is LiveKind => type in LIVE_FIELDS;
/** Can other blocks stand inside it? */
export const holds = (b: Block) => b.type === 'section' || b.type === 'column';
/** The blocks inside one; none for a plain block. */
export const kids = (b: Block): Block[] => b.children ?? [];

let counter = 0;
export const newId = () => `b${Date.now().toString(36)}${(counter++).toString(36)}`;
const column = (): Block => ({ id: newId(), type: 'column', children: [] });

export function newBlock(type: BlockType): Block {
  const id = newId();
  if (isLive(type)) return { id, type, options: {} };
  switch (type) {
    case 'heading': return { id, type, text: 'Heading', level: 2 };
    case 'text': return { id, type, text: 'Write something here.' };
    case 'image': return { id, type, src: '', alt: '' };
    case 'button': return { id, type, text: 'Learn more', href: '/' };
    case 'list': return { id, type, text: 'First point\nSecond point' };
    case 'quote': return { id, type, text: 'A quote.', cite: '' };
    case 'spacer': return { id, type, size: 32 };
    case 'html': return { id, type, html: '<div></div>' };
    case 'component': return { id, type, key: '' };
    case 'section': return { id, type, children: [] };
    case 'columns': return { id, type, children: [column(), column()] };
    default: return { id, type };
  }
}

/** A row with `n` columns; what stood in a column that goes moves into the last one that stays. */
export function withColumns(b: Block, n: number): Block {
  const now = kids(b);
  if (n >= now.length) return { ...b, children: [...now, ...Array.from({ length: n - now.length }, column)] };
  const gone = now.slice(n).flatMap(kids);
  return { ...b, children: now.slice(0, n).map((c, i) => (i === n - 1 ? { ...c, children: [...kids(c), ...gone] } : c)) };
}

/** A list or item page to start from: the same parts as the page the collection shows until then. */
export function templateBlocks(kind: 'collection-list' | 'collection-detail', collection: string): Block[] {
  const live = (type: LiveKind, options: Options = {}): Block => ({ id: newId(), type, options });
  const field = (name: string) => live('field', { field: name });
  const section = (children: Block[], more: Partial<Block> = {}): Block[] => [{ id: newId(), type: 'section', children, ...more }];
  if (kind === 'collection-list') {
    return section([field('title'), ...(collection === 'newsletter' ? [live('form', { form: 'newsletter' })] : []), live('categories'), live('items'), live('pager')]);
  }
  const parts: Record<string, readonly string[]> = {
    careers: ['back', 'title', 'summary', 'image', 'facts', 'body'],
    products: ['back', 'image', 'title', 'price', 'summary', 'buttons', 'features', 'body', 'tags'],
  };
  const fields = (parts[collection] ?? ['back', 'title', 'meta', 'image', 'summary', 'facts', 'body', 'buttons', 'tags']).map(field);
  return section([...fields, ...(collection === 'careers' ? [live('form', { form: 'application' })] : [])], { wide: 'narrow' });
}

const SAFE_HREF = /^(\/\S*|#\S*|https?:\/\/\S+|mailto:\S+|tel:\S+)$/;
// The website's own pictures (`/media/<org>/<id>`) also without https, for a local server.
const SAFE_SRC = /^(\/\S*|https:\/\/\S+|http:\/\/localhost(:\d+)?\/media\/\S+|data:image\/(png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+)$/;
const COMPONENT_KEY = /^[a-z0-9-]+$/;
const COLOUR = /^(#[0-9a-f]{3}|#[0-9a-f]{6}|var\(--[a-z0-9-]{1,60}\))$/i;

export const safeHref = (s = '') => (SAFE_HREF.test(s.trim()) ? s.trim() : '#');
export const safeSrc = (s = '') => (SAFE_SRC.test(s.trim()) ? s.trim() : '');
const paragraphs = (s: string) => escapeHtml(s).replace(/\r?\n/g, '<br>');
const within = (n: number, most: number) => Math.max(0, Math.min(most, Math.round(n)));

/** The style rules a block's look makes; '' for none. */
function look({ style: s = {} }: Block): string {
  const px = (name: string, value: number | undefined, most: number) => (value === undefined ? '' : `${name}:${within(value, most)}px`);
  const colour = (name: string, value = '') => (COLOUR.test(value) ? `${name}:${value}` : '');
  return [
    colour('color', s.color), colour('background', s.background), s.align ? `text-align:${s.align}` : '', px('padding', s.padding, 200),
    s.width === undefined ? '' : `max-width:${within(s.width, 2000)}px;margin-left:auto;margin-right:auto`, px('border-radius', s.radius, 200),
  ].filter(Boolean).join(';');
}

/** The class and style of a block's element: the designer's own classes first, which tell the server to add their CSS. */
function attributes(b: Block, own: readonly string[] = [], rules = '', normal = ''): string {
  const hide = b.style?.hide === 'phone' ? 'cms-hide-phone' : b.style?.hide === 'desktop' ? 'cms-only-phone' : '';
  const names = [...own, hide, b.className?.trim() || normal].filter(Boolean).join(' ');
  const style = [rules, look(b)].filter(Boolean).join(';');
  return `${names ? ` class="${escapeHtml(names)}"` : ''}${style ? ` style="${style}"` : ''}`;
}

const inside = (b: Block) => kids(b).map(blockHtml).filter(Boolean).join('\n');

/** The HTML of one block ('' for an empty image or component). */
export function blockHtml(b: Block): string {
  if (isLive(b.type)) {
    const at = attributes(b);
    const tag = liveTag(b.type, b.options ?? {});
    return at ? `<div${at}>${tag}</div>` : tag;
  }
  switch (b.type) {
    case 'heading': {
      const level = b.level ?? 2;
      return `<h${level}${attributes(b)}>${escapeHtml(b.text ?? '')}</h${level}>`;
    }
    case 'text': return `<p${attributes(b)}>${paragraphs(b.text ?? '')}</p>`;
    case 'image': {
      const src = safeSrc(b.src);
      return src ? `<img${attributes(b)} src="${escapeHtml(src)}" alt="${escapeHtml(b.alt ?? '')}" loading="lazy">` : '';
    }
    case 'button': return `<a${attributes(b, [], '', 'button')} href="${escapeHtml(safeHref(b.href))}">${escapeHtml(b.text ?? '')}</a>`;
    case 'list': {
      const items = (b.text ?? '').split(/\r?\n/).map((x) => x.trim()).filter(Boolean);
      return `<ul${attributes(b)}>${items.map((x) => `<li>${escapeHtml(x)}</li>`).join('')}</ul>`;
    }
    case 'quote': {
      const cite = b.cite?.trim() ? `<cite>${escapeHtml(b.cite.trim())}</cite>` : '';
      return `<blockquote${attributes(b)}><p>${paragraphs(b.text ?? '')}</p>${cite}</blockquote>`;
    }
    case 'spacer': return `<div${attributes(b, [], `height:${within(b.size ?? 32, 400)}px`)} aria-hidden="true"></div>`;
    case 'html': return b.html ?? '';
    case 'component': return b.key && COMPONENT_KEY.test(b.key) ? `<cms-fragment data-key="${b.key}"></cms-fragment>` : '';
    case 'section': {
      const inner = ['cms-inner', ...(b.wide ? [`cms-${b.wide}`] : [])].join(' ');
      return `<section${attributes(b, ['cms-section'])}><div class="${inner}">${inside(b)}</div></section>`;
    }
    case 'columns': {
      const own = ['cms-columns', ...(b.ratio ? [`cms-wide-${b.ratio}`] : []), ...(b.middle ? ['cms-middle'] : [])];
      return `<div${attributes(b, own, `--cms-cols:${within(kids(b).length, 4)}`)}>${inside(b)}</div>`;
    }
    case 'column': return `<div${attributes(b)}>${inside(b)}</div>`;
    default: return `<hr${attributes(b)}>`;
  }
}

/** The design's HTML: its blocks one after the other. */
export const toHtml = (blocks: Block[]): string => blocks.map(blockHtml).filter(Boolean).join('\n');

const BOXES = new Set<BlockType>(['section', 'columns', 'column']);
/** The saved blocks this version knows, each with an id. */
function known(value: unknown): Block[] {
  if (!Array.isArray(value)) return [];
  return value
    .filter((b): b is Block => typeof b === 'object' && b !== null && Object.hasOwn(BLOCK_NAMES, (b as Block).type))
    .map((b) => ({ ...b, id: typeof b.id === 'string' && b.id ? b.id : newId(), ...(BOXES.has(b.type) ? { children: known(b.children) } : {}) }));
}

/** The blocks of a saved design; a design saved without blocks (written as HTML) opens as one HTML block. */
export function parseBlocks(saved: string, html = ''): Block[] {
  if (saved.trim()) {
    try {
      const value = JSON.parse(saved) as unknown;
      if (Array.isArray(value)) return known(value);
    } catch {
      // Not blocks: fall back to the HTML.
    }
  }
  return html.trim() ? [{ id: newId(), type: 'html', html }] : [];
}

/** Moves the item at `from` up (-1) or down (+1); the list is unchanged at either end. */
export function move<T>(list: T[], from: number, by: -1 | 1): T[] {
  const to = from + by;
  if (to < 0 || to >= list.length) return list;
  const copy = [...list];
  [copy[from], copy[to]] = [copy[to]!, copy[from]!];
  return copy;
}

// ---- The tree ----

/** A block as the list shows it: its place among the blocks of the same box. */
export type Row = { block: Block; parent: Block | null; index: number; siblings: Block[]; path: Block[] };

/** Every block in reading order. */
export function rowsOf(blocks: Block[], path: Block[] = []): Row[] {
  return blocks.flatMap((block, index) => [
    { block, parent: path.at(-1) ?? null, index, siblings: blocks, path }, ...rowsOf(kids(block), [...path, block]),
  ]);
}

/** The same blocks with the list that holds `id` (the top one for null) changed by `work`. */
function inBox(blocks: Block[], box: string | null, work: (list: Block[]) => Block[]): Block[] {
  if (box === null) return work(blocks);
  return blocks.map((b) => {
    if (b.id === box) return { ...b, children: work(kids(b)) };
    return b.children ? { ...b, children: inBox(b.children, box, work) } : b;
  });
}

const rowOf = (blocks: Block[], id: string | null) => rowsOf(blocks).find((r) => r.block.id === id);
const placed = (list: Block[], at: number, b: Block) => [...list.slice(0, at), b, ...list.slice(at)];

export const update = (blocks: Block[], id: string, change: (b: Block) => Block): Block[] =>
  blocks.map((b) => (b.id === id ? change(b) : b.children ? { ...b, children: update(b.children, id, change) } : b));
export const remove = (blocks: Block[], id: string): Block[] =>
  blocks.filter((b) => b.id !== id).map((b) => (b.children ? { ...b, children: remove(b.children, id) } : b));

/** Puts a new block where the person is working: into the chosen box, after the chosen block, or at the end. */
export function insert(blocks: Block[], b: Block, chosen: string | null): Block[] {
  const at = rowOf(blocks, chosen);
  if (!at) return [...blocks, b];
  if (holds(at.block)) return inBox(blocks, at.block.id, (list) => [...list, b]);
  const last = at.block.type === 'columns' ? kids(at.block).at(-1) : undefined;
  if (last && b.type !== 'columns') return inBox(blocks, last.id, (list) => [...list, b]);
  return inBox(blocks, at.parent?.id ?? null, (list) => placed(list, at.index + 1, b));
}

/** A copy with ids of its own. */
export const copyOf = (b: Block): Block => ({ ...b, id: newId(), ...(b.children ? { children: b.children.map(copyOf) } : {}) });
export function duplicate(blocks: Block[], id: string, copy: Block): Block[] {
  const at = rowOf(blocks, id)!;
  return inBox(blocks, at.parent?.id ?? null, (list) => placed(list, at.index + 1, copy));
}

export type Way = 'up' | 'down' | 'in' | 'out';

/** Where a block would go: the box (null: the page itself) and the place in it, once it has been taken out. */
function target(page: Block[], { block, parent, index, siblings, path }: Row, way: Way): { box: Block | null; at: number } | null {
  const before = siblings[index - 1];
  const around = path.at(-2) ?? null;
  const inColumn = parent?.type === 'column';
  switch (way) {
    case 'up':
      if (index > 0) return { box: parent, at: index - 1 };
      break;
    case 'down':
      if (index < siblings.length - 1) return { box: parent, at: index + 1 };
      break;
    case 'in': {
      if (block.type === 'column' || !before) return null;
      const box = before.type === 'columns' ? kids(before).at(-1) : before;
      return box && holds(box) ? { box, at: kids(box).length } : null;
    }
    case 'out': {
      if (block.type === 'column' || !parent) return null;
      // Out of a column means out of the whole row.
      const box = inColumn ? path.at(-3) ?? null : around;
      const from = inColumn ? around! : parent;
      return { box, at: (box ? kids(box) : page).indexOf(from) + 1 };
    }
  }
  // At the end of a column the block goes on in the next one.
  if (!inColumn) return null;
  const columns = kids(around!);
  const next = columns[columns.indexOf(parent) + (way === 'up' ? -1 : 1)];
  return next ? { box: next, at: way === 'up' ? kids(next).length : 0 } : null;
}

export function canMove(blocks: Block[], id: string, way: Way): boolean {
  const row = rowOf(blocks, id);
  return !!row && target(blocks, row, way) !== null;
}

/** The blocks with one moved up, down, into the box before it or out of its box; the same list when it cannot go there. */
export function moveBlock(blocks: Block[], id: string, way: Way): Block[] {
  const row = rowOf(blocks, id);
  const to = row && target(blocks, row, way);
  return to ? inBox(remove(blocks, id), to.box?.id ?? null, (list) => placed(list, to.at, row.block)) : blocks;
}

export type Spot = 'before' | 'after' | 'inside';

/** The blocks with one dropped before, after or into another; the same list when it cannot be there. */
export function dropBlock(blocks: Block[], id: string, on: string, spot: Spot): Block[] {
  const row = rowOf(blocks, id);
  const to = rowOf(blocks, on);
  if (!row || !to || [to.block, ...to.path].some((b) => b.id === id)) return blocks;
  const box = spot === 'inside' ? to.block : to.parent;
  if (spot === 'inside' && !holds(to.block)) return blocks;
  // Columns stand in a row of columns and nothing else does.
  if ((row.block.type === 'column') !== (box?.type === 'columns')) return blocks;
  const at = (list: Block[]) => (spot === 'inside' ? list.length : list.findIndex((b) => b.id === on) + (spot === 'after' ? 1 : 0));
  return inBox(remove(blocks, id), box?.id ?? null, (list) => placed(list, at(list), row.block));
}

/** "Paragraph, 2 of 3 in Section", for people who cannot see where it went. */
export function placeOf(blocks: Block[], id: string): string {
  const { block, parent, index, siblings } = rowOf(blocks, id)!;
  return `${BLOCK_NAMES[block.type]}, ${index + 1} of ${siblings.length}${parent ? ` in ${BLOCK_NAMES[parent.type].toLowerCase()}` : ''}`;
}

// ---- The preview ----

type Placed = { key: string; html: string; css: string };

const note = (text: string) => `<div style="padding:12px;border:1px dashed #999;color:#666;font:13px sans-serif">${escapeHtml(text)}</div>`;
/** Other sites' players need scripts, which a preview never runs: their place and name are shown. */
const stillPlayers = (html: string) => html.replace(
  /<iframe\b[^>]*\btitle="([^"]*)"[^>]*><\/iframe>/g,
  '<div style="position:absolute;inset:0;display:grid;place-items:center;color:#fff;font:15px sans-serif">▶ $1</div>',
);

/**
 * The preview document: the site's fonts and CSS, the design's CSS, and its HTML with live components and live blocks
 * put in place. Shown in a sandboxed frame without scripts, so the design's script never runs in the editor.
 */
export function previewDocument({ html, css, siteCss, fontsHref, fontUrls = [], components = [], live = {} }: Readonly<{
  html: string; css: string; siteCss: string; fontsHref?: string | null; fontUrls?: string[]; components?: Placed[]; live?: Record<string, string>;
}>): string {
  const byKey = new Map(components.map((c) => [c.key, c]));
  const used: string[] = [];
  const body = html
    .replace(/<cms-fragment data-key="([a-z0-9-]+)"><\/cms-fragment>/g, (_, key: string) => {
      const c = byKey.get(key);
      if (!c) return note(`Component “${key}” is not published`);
      if (!used.includes(key)) used.push(key);
      return c.html;
    })
    .replace(LIVE_TAG, (tag: string, kind: string) => {
      const name = BLOCK_NAMES[kind as BlockType] ?? kind;
      const drawn = live[tag];
      if (drawn === undefined) return note(`${name}: one moment…`);
      return stillPlayers(drawn) || note(`${name}: nothing to show here yet`);
    });
  const links = [fontsHref, ...fontUrls].filter((u): u is string => !!u && /^https:\/\//.test(u))
    .map((u) => `<link rel="stylesheet" href="${escapeHtml(u)}">`).join('');
  const styles = [siteCss, ...used.map((k) => byKey.get(k)!.css), css].filter((s) => s.trim()).join('\n').replace(/<\/style/gi, '<\\/style');
  return `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">${links}<style>${styles}</style></head><body>${body}</body></html>`;
}
