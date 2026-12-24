import { createTheme, useTheme } from '@mui/material/styles';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { seriesColor, SERIES_COLORS_DARK } from './charts/chartTheme.ts';
import { applyMode, choiceCookie, ColorModeProvider, COLORS_KEY, COOKIE, cookieValue, DENSITY_KEY, parseChoice, readChoice, resolveMode, saveColorTheme, saveDensity, STORAGE_KEY, storedChoice, storedColorTheme, storedDensity } from './colorMode.tsx';
import { ThemeToggle } from './shell/ThemeToggle.tsx';
import { cssVariables, makeTheme, palettes, paletteOf, roomySpacing, theme, themes, tokens } from './theme.ts';

function clearCookie() {
  for (const name of [COOKIE, DENSITY_KEY, COLORS_KEY]) document.cookie = `${name}=; Path=/; Max-Age=0`;
}

afterEach(() => {
  clearCookie();
  window.localStorage.clear();
});

describe('themes', () => {
  it('grows the comfortable spacing with the screen', () => {
    expect(roomySpacing(1)).toBe('8px');
    expect(roomySpacing(2)).toBe('clamp(16px, calc(16px + (100vw - 600px) * 0.0133), 24px)');
    expect(roomySpacing(-1)).toBe('calc(-1 * 8px)');
    expect(roomySpacing('auto')).toBe('auto');
  });

  it('builds light and dark from the website tokens', () => {
    const light = makeTheme('light');
    const dark = makeTheme('dark');
    expect(light.palette.mode).toBe('light');
    expect(light.palette.background.default).toBe('#f6f5f8');
    expect(light.palette.background.paper).toBe('#ffffff');
    expect(light.palette.primary.main).toBe('#d10f49');
    expect(dark.palette.mode).toBe('dark');
    expect(dark.palette.background.default).toBe('#0d0c10');
    expect(dark.palette.background.paper).toBe('#16141a');
    expect(dark.palette.text.primary).toBe('#f3f1f6');
    expect(dark.palette.primary.main).toBe('#ff4d7d');
    expect(theme).toBe(themes.light);
    expect(paletteOf(dark)).toBe(palettes.dark);
    // Themes nobody gave a palette: the mode's.
    expect(paletteOf(createTheme())).toBe(palettes.light);
    expect(paletteOf(createTheme({ palette: { mode: 'dark' } }))).toBe(palettes.dark);
    expect(paletteOf(light)).toBe(palettes.light);
  });

  it('gives both modes every token, as CSS variables', () => {
    expect(Object.keys(palettes.dark).sort()).toEqual(Object.keys(palettes.light).sort());
    expect(tokens.card).toBe('var(--dash-card)');
    expect(tokens.textSecondary).toBe('var(--dash-text-secondary)');
    expect(tokens.radius).toBe(4);
    expect(cssVariables('dark')['--dash-card']).toBe('#16141a');
    expect(cssVariables('light')['--dash-accent-soft']).toBe('rgb(209 15 73 / 0.08)');
  });

  it('colours chart series for the mode', () => {
    expect(seriesColor(0)).toBe('#d10f49');
    expect(seriesColor(0, 'dark')).toBe('#ff4d7d');
    expect(seriesColor(SERIES_COLORS_DARK.length + 1, 'dark')).toBe(SERIES_COLORS_DARK[1]);
  });
});

describe('the saved choice', () => {
  it('parses only known values', () => {
    expect(parseChoice('dark')).toBe('dark');
    expect(parseChoice('light')).toBe('light');
    expect(parseChoice('system')).toBe('system');
    expect(parseChoice('blue')).toBeNull();
    expect(parseChoice(null)).toBeNull();
    expect(parseChoice(undefined)).toBeNull();
  });

  it('reads one cookie out of many', () => {
    expect(cookieValue('a=1; dashapp_theme=dark; b=2', COOKIE)).toBe('dark');
    expect(cookieValue('a=1', COOKIE)).toBeNull();
    expect(cookieValue('', COOKIE)).toBeNull();
  });

  it('prefers the shared cookie, then storage, else System', () => {
    expect(readChoice('dashapp_theme=dark', 'light')).toBe('dark');
    expect(readChoice('dashapp_theme=system', 'light')).toBe('system');
    expect(readChoice('dashapp_theme=nonsense', 'light')).toBe('light');
    expect(readChoice('', 'dark')).toBe('dark');
    expect(readChoice('', null)).toBe('system');
    expect(readChoice('', 'garbage')).toBe('system');
  });

  it('follows the device only for System', () => {
    expect(resolveMode('system', true)).toBe('dark');
    expect(resolveMode('system', false)).toBe('light');
    expect(resolveMode('light', true)).toBe('light');
    expect(resolveMode('dark', false)).toBe('dark');
  });

  it('shares the cookie on .dashapp.cloud only for its hosts', () => {
    expect(choiceCookie('dark', 'crm.dashapp.cloud', true)).toBe('dashapp_theme=dark; Path=/; Max-Age=31536000; SameSite=Lax; Domain=.dashapp.cloud; Secure');
    expect(choiceCookie('light', 'dashapp.cloud', true)).toContain('Domain=.dashapp.cloud');
    expect(choiceCookie('system', 'localhost', false)).toBe('dashapp_theme=system; Path=/; Max-Age=31536000; SameSite=Lax');
    expect(choiceCookie('dark', 'evil-dashapp.cloud.example', true)).not.toContain('Domain');
  });

  it('reads the browser state', () => {
    expect(storedChoice()).toBe('system');
    window.localStorage.setItem(STORAGE_KEY, 'dark');
    expect(storedChoice()).toBe('dark');
    document.cookie = `${COOKIE}=light; Path=/`;
    expect(storedChoice()).toBe('light');
  });

  it('marks the page with the mode', () => {
    const meta = document.createElement('meta');
    meta.name = 'theme-color';
    meta.content = '#f6f5f8';
    document.head.append(meta);
    applyMode('dark');
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    expect(document.documentElement.style.colorScheme).toBe('dark');
    expect(meta.content).toBe('#0d0c10');
    applyMode('light');
    expect(meta.content).toBe('#f6f5f8');
    meta.remove();
  });
});

function ModeProbe() {
  return <output aria-label="mode">{useTheme().palette.mode}</output>;
}

/** The least height the theme gives a button. */
function DensityProbe() {
  const root = useTheme().components!.MuiButton!.styleOverrides!.root as { minHeight: number };
  return <output aria-label="button height">{root.minHeight}</output>;
}

describe('ThemeToggle', () => {
  it('switches the theme and saves the choice the website reads', async () => {
    const user = userEvent.setup();
    render(<ColorModeProvider initial="light"><ThemeToggle /><ModeProbe /></ColorModeProvider>);
    expect(screen.getByLabelText('mode')).toHaveTextContent('light');

    await user.click(screen.getByRole('button', { name: 'Theme: Light' }));
    await user.click(screen.getByRole('menuitemradio', { name: 'Dark' }));
    expect(screen.getByLabelText('mode')).toHaveTextContent('dark');
    expect(window.localStorage.getItem(STORAGE_KEY)).toBe('dark');
    expect(cookieValue(document.cookie, COOKIE)).toBe('dark');
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');

    await user.click(screen.getByRole('button', { name: 'Theme: Dark' }));
    expect(screen.getByRole('menuitemradio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true');
    await user.click(screen.getByRole('menuitemradio', { name: 'System' }));
    // The test setup's matchMedia does not match the dark query, so System is light here.
    expect(screen.getByLabelText('mode')).toHaveTextContent('light');
    expect(window.localStorage.getItem(STORAGE_KEY)).toBeNull();
    expect(cookieValue(document.cookie, COOKIE)).toBe('system');
    expect(screen.getByRole('button', { name: 'Theme: System (light)' })).toBeInTheDocument();
  });

  it('works from the keyboard', async () => {
    const user = userEvent.setup();
    render(<ColorModeProvider initial="dark"><ThemeToggle /><ModeProbe /></ColorModeProvider>);
    screen.getByRole('button', { name: 'Theme: Dark' }).focus();
    await user.keyboard('{Enter}');
    await user.keyboard('{Home}{ArrowDown}');
    await user.keyboard('{Enter}');
    expect(screen.getByLabelText('mode')).toHaveTextContent('light');
  });

  it('offers Compact as a personal choice, remembered in this browser', async () => {
    const user = userEvent.setup();
    const view = render(<ColorModeProvider><ThemeToggle /><DensityProbe /></ColorModeProvider>);
    expect(screen.getByLabelText('button height')).toHaveTextContent('44');
    await user.click(screen.getByRole('button', { name: /^Theme/ }));
    expect(screen.getByRole('menuitemcheckbox', { name: 'Compact' })).toHaveAttribute('aria-checked', 'false');
    await user.click(screen.getByRole('menuitemcheckbox', { name: 'Compact' }));
    expect(screen.getByLabelText('button height')).toHaveTextContent('30');
    expect(window.localStorage.getItem(DENSITY_KEY)).toBe('compact');
    expect(cookieValue(document.cookie, DENSITY_KEY)).toBe('compact');
    view.unmount();

    render(<ColorModeProvider><ThemeToggle /><DensityProbe /></ColorModeProvider>);
    expect(screen.getByLabelText('button height')).toHaveTextContent('30');
    await user.click(screen.getByRole('button', { name: /^Theme/ }));
    expect(screen.getByRole('menuitemcheckbox', { name: 'Compact' })).toHaveAttribute('aria-checked', 'true');
    await user.click(screen.getByRole('menuitemcheckbox', { name: 'Compact' }));
    expect(screen.getByLabelText('button height')).toHaveTextContent('44');
    expect(storedDensity()).toBe('comfortable');
  });

  it('opens with the usual look when the browser blocks reading storage', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => { throw new Error('blocked'); });
    expect(storedChoice()).toBe('system');
    expect(storedDensity()).toBe('comfortable');
    expect(storedColorTheme()).toBeNull();
  });

  it('keeps the density in the cookie when storage is full', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('full'); });
    saveDensity('compact');
    saveColorTheme('ocean');
    expect(storedDensity()).toBe('compact');
    expect(storedColorTheme()).toBe('ocean');
  });

  it('starts from the saved choice', () => {
    document.cookie = `${COOKIE}=dark; Path=/`;
    render(<ColorModeProvider><ModeProbe /></ColorModeProvider>);
    expect(screen.getByLabelText('mode')).toHaveTextContent('dark');
  });
});
