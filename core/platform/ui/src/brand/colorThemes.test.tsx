import { useTheme } from '@mui/material/styles';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import { ColorModeProvider, COLORS_KEY, COOKIE, cookieValue, saveColorTheme, storedColorTheme } from '../colorMode.tsx';
import { ThemeToggle } from '../shell/ThemeToggle.tsx';
import { palettes, paletteOf } from '../theme.ts';
import type { Brand } from '../types.ts';
import { useBrand } from './brand.ts';
import { COLOR_THEMES, TEXT_READABLE, themePalette, type ColorTheme } from './colorThemes.ts';
import { contrast, mix, READABLE } from './palette.ts';

const acme: Brand = {
  name: 'Acme', tagline: '', emailFooter: '', supportEmail: '', supportPhone: '', primary: '#0b5cad', accent: '', primaryDark: '', accentDark: '',
  website: '', termsUrl: '', privacyUrl: '', colorMode: 'system', tokens: { light: {}, dark: {} }, logo: null, logoDark: null, favicon: null, emailLogo: null,
};

afterEach(() => {
  for (const name of [COOKIE, COLORS_KEY]) document.cookie = `${name}=; Path=/; Max-Age=0`;
  window.localStorage.clear();
});

describe('the colours of a theme', () => {
  it('leaves DashApp as it is', () => {
    expect(themePalette('dash', 'light')).toBe(palettes.light);
    expect(themePalette('dash', 'dark')).toBe(palettes.dark);
  });

  it('makes the accent and the main button from the colour, on the app’s own surfaces', () => {
    expect(themePalette('ocean', 'light')).toMatchObject({ accent: '#0a5bbe', button: '#0a5bbe', onButton: '#ffffff', onAccent: '#ffffff', page: palettes.light.page });
    expect(themePalette('ocean', 'dark')).toMatchObject({ onButton: '#000000', page: palettes.dark.page });
  });

  it.each(COLOR_THEMES.flatMap(({ value }) => (value === 'dash' ? [] : (['light', 'dark'] as const).map((mode) => [value, mode] as const))))('can be read everywhere: %s, %s', (value, mode) => {
    const p = themePalette(value, mode);
    const tint = mode === 'dark' ? 0.14 : 0.08;
    for (const ground of [p.page, p.card, p.raised, p.sunken]) {
      for (const color of [p.accent, p.accentText]) {
        expect(contrast(color, ground)).toBeGreaterThanOrEqual(READABLE);
        expect(contrast(color, mix(ground, p.accent, tint))).toBeGreaterThanOrEqual(READABLE);
      }
    }
    expect(contrast(p.accentText, p.page)).toBeGreaterThanOrEqual(TEXT_READABLE);
    expect(contrast(p.onAccent, p.accent)).toBeGreaterThanOrEqual(READABLE);
    expect(contrast(p.onButton, p.button)).toBeGreaterThanOrEqual(READABLE);
    expect(contrast(p.onButton, p.buttonHover)).toBeGreaterThanOrEqual(READABLE);
    expect(p.buttonHover).not.toBe(p.button);
  });
});

function Probe({ brand = null }: Readonly<{ brand?: Brand | null }>) {
  useBrand(brand);
  return <output aria-label="button">{paletteOf(useTheme()).button}</output>;
}
const shown = () => screen.getByLabelText('button').textContent;
const show = (brand?: Brand, mode?: 'light' | 'dark') => render(<ColorModeProvider initial={mode ?? 'light'}><ThemeToggle /><Probe brand={brand} /></ColorModeProvider>);
const open = () => userEvent.click(screen.getByRole('button', { name: /^Theme/ }));
const names = () => within(screen.getByRole('group', { name: 'Colours' })).getAllByRole('menuitemradio').map((item) => item.textContent);
const option = (name: string) => screen.getByRole('menuitemradio', { name });

describe('choosing a colour theme', () => {
  it('offers every theme by name, DashApp until another is chosen, and remembers the choice', async () => {
    const view = show();
    await open();
    expect(names()).toEqual(['DashApp', 'Ocean', 'Forest', 'Violet', 'Amber', 'Graphite']);
    expect(within(screen.getByRole('group', { name: 'Light or dark' })).getAllByRole('menuitemradio')).toHaveLength(3);
    expect(option('DashApp')).toBeChecked();
    // Not by colour alone: the chosen one has a tick.
    expect(within(option('DashApp')).getByTestId('CheckIcon')).toBeInTheDocument();
    expect(within(option('Forest')).queryByTestId('CheckIcon')).toBeNull();
    await userEvent.click(option('Forest'));
    expect(shown()).toBe('#176b3f');
    expect(document.head.textContent).toContain('--dash-accent:#176b3f');
    expect(window.localStorage.getItem(COLORS_KEY)).toBe('forest');
    expect(cookieValue(document.cookie, COLORS_KEY)).toBe('forest');
    view.unmount();

    // Right on the first render, so nothing flashes.
    show();
    expect(shown()).toBe('#176b3f');
    await open();
    expect(option('Forest')).toBeChecked();
    expect(option('DashApp')).not.toBeChecked();
  });

  it('works from the keyboard, past the light and dark choices', async () => {
    show();
    screen.getByRole('button', { name: /^Theme/ }).focus();
    await userEvent.keyboard('{Enter}{Home}{ArrowDown}{ArrowDown}{ArrowDown}{ArrowDown}');
    expect(option('Ocean')).toHaveFocus();
    await userEvent.keyboard('{Enter}');
    expect(shown()).toBe('#0a5bbe');
  });

  it('wins over the organization’s colours, which stay the default and can be taken back', async () => {
    show(acme);
    expect(shown()).toBe('#0b5cad');
    await open();
    expect(names()[0]).toBe('Brand colours');
    expect(option('Brand colours')).toBeChecked();
    expect(option('DashApp')).not.toBeChecked();
    await userEvent.click(option('DashApp'));
    expect(shown()).toBe(palettes.light.button);
    await open();
    expect(option('DashApp')).toBeChecked();
    await userEvent.click(option('Brand colours'));
    expect(shown()).toBe('#0b5cad');
    expect(storedColorTheme()).toBeNull();
  });

  it('offers the brand also in the mode it has no colours for', async () => {
    show({ ...acme, primary: '', tokens: { light: {}, dark: { background: '#101820' } } });
    await open();
    expect(option('Brand colours')).toBeChecked();
  });

  it('does not offer a brand without colours', async () => {
    show({ ...acme, primary: '' }, 'dark');
    await open();
    expect(names()[0]).toBe('DashApp');
    expect(option('DashApp')).toBeChecked();
  });

  it('takes the shared cookie before this host’s storage, and only known names', () => {
    window.localStorage.setItem(COLORS_KEY, 'amber' satisfies ColorTheme);
    expect(storedColorTheme()).toBe('amber');
    document.cookie = `${COLORS_KEY}=brand; Path=/`;
    expect(storedColorTheme()).toBeNull();
    document.cookie = `${COLORS_KEY}=pink; Path=/`;
    expect(storedColorTheme()).toBeNull();
    saveColorTheme('graphite');
    expect(storedColorTheme()).toBe('graphite');
  });
});
