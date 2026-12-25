/**
 * Draws a partner's banner on a canvas: the photo on one side, the logo and the words on the brand colour. The colour is
 * the partner's own; the words are black or white, whichever reads better on it, so they always have the contrast WCAG asks for.
 */
import { contrast, msg } from '@dashapp/platform-ui';

export type Size = { id: string; label: string; w: number; h: number };
export const SIZES: readonly Size[] = [
  { id: 'link', label: msg('Link preview'), w: 1200, h: 630 },
  { id: 'square', label: msg('Square post'), w: 1080, h: 1080 },
  { id: 'story', label: msg('Story'), w: 1080, h: 1920 },
  { id: 'cover', label: msg('Cover picture'), w: 1584, h: 396 },
];

/** A picture that is loaded: what canvas draws, with its own size. */
export type Picture = CanvasImageSource & { naturalWidth: number; naturalHeight: number };
export type Kit = { name: string; tagline: string; colour: string; logo: Picture | null; photo: Picture | null };
type Box = { x: number; y: number; w: number; h: number };

const [WHITE, BLACK] = ['#ffffff', '#000000'];
export const inkOn = (colour: string) => (contrast(WHITE, colour) >= contrast(BLACK, colour) ? WHITE : BLACK);
const font = (size: number, weight: number) => `${weight} ${size}px 'Inter Variable', Inter, system-ui, sans-serif`;

/** The words in lines no wider than `width`; a word that is wider alone stands on its own line. */
function lines(ctx: CanvasRenderingContext2D, text: string, width: number): string[] {
  const out: string[] = [];
  for (const word of text.split(/\s+/)) {
    const longer = `${out.at(-1)} ${word}`;
    if (out.length > 0 && ctx.measureText(longer).width <= width) out[out.length - 1] = longer;
    else out.push(word);
  }
  return out;
}

/** The largest type from `most` down in which the text fits the box; at the smallest, what fits. */
export function fit(ctx: CanvasRenderingContext2D, text: string, width: number, height: number, most: number): { size: number; rows: string[] } {
  const least = Math.max(16, Math.round(most / 4));
  for (let size = most; ; size = Math.max(least, Math.round(size * 0.92))) {
    ctx.font = font(size, 700);
    const rows = lines(ctx, text, width);
    const room = Math.max(1, Math.floor(height / (size * 1.2)));
    const fits = rows.length <= room && rows.every((r) => ctx.measureText(r).width <= width);
    if (fits || size === least) return { size, rows: rows.slice(0, room) };
  }
}

/** The middle of a picture, as much of it as fills the box. */
function cover(ctx: CanvasRenderingContext2D, p: Picture, b: Box) {
  const scale = Math.max(b.w / p.naturalWidth, b.h / p.naturalHeight);
  const [w, h] = [b.w / scale, b.h / scale];
  ctx.drawImage(p, (p.naturalWidth - w) / 2, (p.naturalHeight - h) / 2, w, h, b.x, b.y, b.w, b.h);
}

export function draw(ctx: CanvasRenderingContext2D, size: Size, kit: Kit) {
  const { w, h } = size;
  const wide = w > h;
  ctx.fillStyle = kit.colour;
  ctx.fillRect(0, 0, w, h);
  let area: Box = { x: 0, y: 0, w, h };
  if (kit.photo) {
    const at = Math.round((wide ? w : h) * 0.55);
    cover(ctx, kit.photo, wide ? { x: at, y: 0, w: w - at, h } : { x: 0, y: 0, w, h: h - at });
    area = wide ? { x: 0, y: 0, w: at, h } : { x: 0, y: h - at, w, h: at };
  }
  const pad = Math.round(Math.min(w, h) * 0.08);
  const width = area.w - 2 * pad;
  let top = area.y + pad;
  const end = area.y + area.h - pad;
  if (kit.logo) {
    // On white, as most logos are made for it.
    const edge = Math.round(pad / 4);
    const [lw, lh] = [kit.logo.naturalWidth, kit.logo.naturalHeight];
    const scale = Math.min((width * 0.7) / lw, (area.h * 0.26) / lh);
    ctx.fillStyle = WHITE;
    ctx.fillRect(area.x + pad, top, lw * scale + 2 * edge, lh * scale + 2 * edge);
    ctx.drawImage(kit.logo, area.x + pad + edge, top + edge, lw * scale, lh * scale);
    top += lh * scale + 2 * edge + pad / 2;
  }
  // The name goes under the line of words; without one it is the headline itself.
  const small = kit.tagline ? Math.round(pad * 0.55) : 0;
  const { size: type, rows } = fit(ctx, kit.tagline || kit.name, width, end - top - small * 1.8, Math.round(pad * 1.6));
  ctx.fillStyle = inkOn(kit.colour);
  ctx.textBaseline = 'top';
  rows.forEach((row, i) => ctx.fillText(row, area.x + pad, top + i * type * 1.2, width));
  if (small) {
    ctx.font = font(small, 500);
    ctx.fillText(kit.name, area.x + pad, end - small, width);
  }
}
