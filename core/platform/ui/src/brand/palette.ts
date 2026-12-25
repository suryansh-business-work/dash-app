import { palettes, type Mode, type Palette } from '../theme.ts';
import type { Brand } from '../types.ts';

/** The least contrast of text (WCAG AA), and of the shape of a button. */
export const READABLE = 4.5;
const VISIBLE = 3;
/** A surface is used only where black (light mode) or white (dark mode) is this clear on it, so every text can be. */
const CLEAR = 8;

type Rgb = readonly [number, number, number];

function channels(hex: string): Rgb {
  const full = hex.length === 4 ? hex.replace(/[0-9a-f]/gi, '$&$&') : hex;
  const n = Number.parseInt(full.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function luminance(hex: string): number {
  const [r, g, b] = channels(hex).map((c) => (c / 255 <= 0.04045 ? c / 255 / 12.92 : ((c / 255 + 0.055) / 1.055) ** 2.4)) as unknown as Rgb;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** How far two hex colours are apart, from 1 (the same) to 21 (black and white). */
export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/** `a` with `share` (0 to 1) of `b` in it. */
export function mix(a: string, b: string, share: number): string {
  const to = channels(b);
  return `#${channels(a).map((c, i) => Math.round(c + (to[i]! - c) * share).toString(16).padStart(2, '0')).join('')}`;
}

export const soft = (hex: string, alpha: number) => `rgb(${channels(hex).join(' ')} / ${alpha})`;

/** `color`, moved towards `ink` until it has the contrast `least` on every ground, also where that ground is tinted with it. */
export function moved(color: string, ink: string, grounds: readonly string[], least: number, tint = 0): string {
  for (let share = 0; share < 1; share += 0.04) {
    const next = mix(color, ink, share);
    if (grounds.every((ground) => contrast(next, ground) >= least && contrast(next, mix(ground, next, tint)) >= least)) return next;
  }
  return ink;
}

/** Black or white, whichever reads better on `color`. */
export const inkOn = (color: string) => (contrast('#ffffff', color) >= contrast('#000000', color) ? '#ffffff' : '#000000');

/** A button under the pointer: away from the text on it; one that is (almost) black or white already goes a little towards it. */
export function buttonHover(button: string, onButton: string): string {
  const away = mix(button, onButton === '#ffffff' ? '#000000' : '#ffffff', 0.14);
  const towards = mix(button, onButton, 0.14);
  return contrast(button, away) < 1.1 && contrast(onButton, towards) >= READABLE ? towards : away;
}

/**
 * The colours of one mode with an organization's own in them, or null when it chose none. Whatever it chose stays
 * readable: a colour that cannot be read where it is used is moved towards black (light) or white (dark) until it can,
 * and a background that no text could be read on is left out.
 */
export function brandPalette(brand: Brand, mode: Mode): Palette | null {
  const base = palettes[mode];
  const own = brand.tokens[mode];
  const dark = mode === 'dark';
  const accentWish = (dark && brand.accentDark) || brand.accent;
  const primaryWish = (dark && brand.primaryDark) || brand.primary;
  if (!accentWish && !primaryWish && Object.keys(own).length === 0) return null;

  const ink = dark ? '#ffffff' : '#000000';
  const tint = dark ? 0.14 : 0.08;
  const surface = (wish: string | undefined, otherwise: string) => (wish && contrast(ink, wish) >= CLEAR ? mix(wish, wish, 0) : otherwise);
  const page = surface(own.background, base.page);
  const card = surface(own.surface, base.card);
  const raised = card === base.card ? base.raised : mix(card, ink, 0.06);
  const sunken = page === base.page ? base.sunken : mix(page, ink, 0.06);
  const grounds = [page, card, raised, sunken];
  const ours = page === base.page && card === base.card;
  // What was not chosen stays the app's, unless it has to stand on a surface of the organization.
  const read = (wish: string | undefined, otherwise: string, tinted = 0) => (!wish && ours ? otherwise : moved(wish || otherwise, ink, grounds, READABLE, tinted));

  const accent = read(accentWish || primaryWish, base.accent, tint);
  const violet = read(own.info || primaryWish, base.violet, tint);
  const same = accent === base.accent;
  const button = moved(primaryWish || base.button, ink, [page, card], VISIBLE);
  const onButton = inkOn(button);
  const border = own.border ? mix(own.border, own.border, 0) : card === base.card ? base.border : mix(card, ink, 0.14);
  const textSecondary = read(own.mutedText, base.textSecondary);
  const text = read(own.text, base.text);
  return {
    page, card, raised, sunken,
    text, textSecondary, textMuted: read(own.mutedText, base.textMuted),
    border, borderStrong: border === base.border ? base.borderStrong : mix(border, ink, 0.16),
    accent, accentText: same ? base.accentText : accent, accentSoft: soft(accent, tint), onAccent: same ? base.onAccent : inkOn(accent),
    violet, violetSoft: soft(violet, tint),
    button, buttonHover: buttonHover(button, onButton), onButton,
    error: read(own.danger, base.error, tint), success: read(own.success, base.success, tint), warning: read(own.warning, base.warning, tint),
    focus: violet === base.violet ? base.focus : violet, hover: base.hover, logoInk: text, logoMuted: textSecondary,
  };
}
