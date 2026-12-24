import { msg } from '../i18n/texts.ts';
import { palettes, type Mode, type Palette } from '../theme.ts';
import { buttonHover, inkOn, moved, READABLE, soft } from './palette.ts';

/** The colour themes a person can choose, with the colour each is made from. The phone app has the same ones. */
export const COLOR_THEMES = [
  { value: 'dash', label: msg('DashApp'), color: null },
  { value: 'ocean', label: msg('Ocean'), color: '#0B63CE' },
  { value: 'forest', label: msg('Forest'), color: '#1B7F4B' },
  { value: 'violet', label: msg('Violet'), color: '#5B2BC9' },
  { value: 'amber', label: msg('Amber'), color: '#B4540A' },
  { value: 'graphite', label: msg('Graphite'), color: '#4A4853' },
] as const;

export type ColorTheme = (typeof COLOR_THEMES)[number]['value'];

/** The contrast of accent-coloured text on the page. */
export const TEXT_READABLE = 6;

/** A known theme, or null (nothing chosen: the organization's colours, else DashApp). */
export function parseColorTheme(value: string | null): ColorTheme | null {
  return COLOR_THEMES.find((theme) => theme.value === value)?.value ?? null;
}

/**
 * The colours of a theme in one mode: the app's own with the theme's colour as accent and main button, moved towards
 * black (light) or white (dark) until it can be read everywhere it is used, as the phone app does (`branded` in
 * sdui-compose's Theme.kt).
 */
export function themePalette(theme: ColorTheme, mode: Mode): Palette {
  const base = palettes[mode];
  const { color } = COLOR_THEMES.find((t) => t.value === theme)!;
  if (!color) return base;
  const [ink, tint] = mode === 'dark' ? ['#ffffff', 0.14] as const : ['#000000', 0.08] as const;
  const accent = moved(color, ink, [base.page, base.card, base.raised, base.sunken], READABLE, tint);
  const on = inkOn(accent);
  return {
    ...base,
    accent, accentText: moved(accent, ink, [base.page], TEXT_READABLE), accentSoft: soft(accent, tint), onAccent: on,
    button: accent, buttonHover: buttonHover(accent, on), onButton: on,
  };
}
