/**
 * Light, dark or System (the device setting, the default). The choice is the website's: `localStorage.theme` is
 * `light` or `dark` (absent for System, as core/dashapp/website/public/boot.js reads it), and the cookie
 * `dashapp_theme` on `.dashapp.cloud` carries it across the website and every portal (localStorage is per host).
 * The cookie is read first.
 *
 * The density (Comfortable, the default, or Compact for people who want dense tables) is kept the same way, under
 * `dashapp_density`, and so is the colour theme, under `dashapp_colors`: one of `COLOR_THEMES`, or `brand` for the
 * organization's own colours (the default where it has any, else DashApp).
 */
import CssBaseline from '@mui/material/CssBaseline';
import { ThemeProvider } from '@mui/material/styles';
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { WearBrand } from './brand/brand.ts';
import { parseColorTheme, themePalette, type ColorTheme } from './brand/colorThemes.ts';
import { brandPalette } from './brand/palette.ts';
import { allThemes, makeTheme, palettes, type Density, type Mode } from './theme.ts';
import type { Brand } from './types.ts';

export type ColorChoice = 'system' | Mode;

export const STORAGE_KEY = 'theme';
export const COOKIE = 'dashapp_theme';
export const DENSITY_KEY = 'dashapp_density';
export const COLORS_KEY = 'dashapp_colors';
const YEAR = 60 * 60 * 24 * 365;
const DARK_QUERY = '(prefers-color-scheme: dark)';

/** `light`, `dark` or `system`; anything else is null (no choice saved). */
export function parseChoice(value: string | null | undefined): ColorChoice | null {
  return value === 'light' || value === 'dark' || value === 'system' ? value : null;
}

/** The value of `name` in a `document.cookie` string. */
export function cookieValue(cookies: string, name: string): string | null {
  for (const part of cookies.split(';')) {
    const [key, ...rest] = part.trim().split('=');
    if (key === name) return decodeURIComponent(rest.join('='));
  }
  return null;
}

const savedChoice = (cookies: string, stored: string | null) => parseChoice(cookieValue(cookies, COOKIE)) ?? parseChoice(stored);

/** The saved choice: the shared cookie first, then this host's storage, else System. */
export function readChoice(cookies: string, stored: string | null): ColorChoice {
  return savedChoice(cookies, stored) ?? 'system';
}

export function resolveMode(choice: ColorChoice, prefersDark: boolean): Mode {
  if (choice === 'system') return prefersDark ? 'dark' : 'light';
  return choice;
}

/** The cookie that shares `choice`: on `.dashapp.cloud` for its hosts, else this host only. */
export function choiceCookie(choice: ColorChoice | Density | ColorTheme | 'brand', hostname: string, secure: boolean, name = COOKIE): string {
  const shared = hostname === 'dashapp.cloud' || hostname.endsWith('.dashapp.cloud');
  return [`${name}=${choice}`, 'Path=/', `Max-Age=${YEAR}`, 'SameSite=Lax', shared ? 'Domain=.dashapp.cloud' : '', secure ? 'Secure' : '']
    .filter(Boolean)
    .join('; ');
}

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null; // storage blocked
  }
}

/** The value saved under `key` in this host's storage, or null when there is none or the browser blocks it. */
function stored(key: string): string | null {
  try {
    return storage()?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

function prefersDark(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia(DARK_QUERY).matches;
}

/** The choice saved in this browser. */
export function storedChoice(): ColorChoice {
  return readChoice(document.cookie, stored(STORAGE_KEY));
}

/** Saves `choice` in this host's storage (the website's format) and the shared cookie. */
export function saveChoice(choice: ColorChoice): void {
  const s = storage();
  try {
    if (choice === 'system') s?.removeItem(STORAGE_KEY);
    else s?.setItem(STORAGE_KEY, choice);
  } catch {
    // storage full or blocked: the cookie still carries the choice
  }
  document.cookie = choiceCookie(choice, window.location.hostname, window.location.protocol === 'https:');
}

/** Saves a choice that only the portals read, under one name in this host's storage and the shared cookie. */
function savePersonal(key: string, value: Density | ColorTheme | 'brand'): void {
  try {
    storage()?.setItem(key, value);
  } catch {
    // storage full or blocked: the cookie still carries the choice
  }
  document.cookie = choiceCookie(value, window.location.hostname, window.location.protocol === 'https:', key);
}

const storedPersonal = (key: string) => cookieValue(document.cookie, key) ?? stored(key);

/** The density saved in this browser. */
export function storedDensity(): Density {
  return storedPersonal(DENSITY_KEY) === 'compact' ? 'compact' : 'comfortable';
}

export function saveDensity(density: Density): void {
  savePersonal(DENSITY_KEY, density);
}

/** The colour theme saved in this browser, or null when the person leaves it to the organization. */
export function storedColorTheme(): ColorTheme | null {
  return parseColorTheme(storedPersonal(COLORS_KEY));
}

export function saveColorTheme(theme: ColorTheme | null): void {
  savePersonal(COLORS_KEY, theme ?? 'brand');
}

/** Marks the page with the mode (data-theme, color-scheme, the browser's theme colour), as the website does. */
export function applyMode(mode: Mode, page = palettes[mode].page): void {
  const root = document.documentElement;
  root.setAttribute('data-theme', mode);
  root.style.colorScheme = mode;
  for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
    meta.content = page;
  }
}

type ColorModeValue = {
  choice: ColorChoice; mode: Mode; setChoice: (choice: ColorChoice) => void;
  density: Density; setDensity: (density: Density) => void;
  /** The person's own colour theme; null leaves it to the organization, else DashApp. */
  colorTheme: ColorTheme | null; setColorTheme: (theme: ColorTheme | null) => void;
  /** The accent of the open organization's own colours, or null when it has none. */
  brandAccent: string | null;
};

const ColorModeContext = createContext<ColorModeValue>({
  choice: 'light', mode: 'light', setChoice: () => {}, density: 'comfortable', setDensity: () => {},
  colorTheme: null, setColorTheme: () => {}, brandAccent: null,
});

export function useColorMode(): ColorModeValue {
  return useContext(ColorModeContext);
}

/**
 * The MUI theme of the saved choice (following the device while it is System) and density, with CssBaseline. The open
 * organization's brand (`useBrand`) puts its colours in, and its mode, for people who chose none.
 */
export function ColorModeProvider({ children, initial }: Readonly<{ children: ReactNode; initial?: ColorChoice }>) {
  const [saved, setState] = useState<ColorChoice | null>(() => initial ?? savedChoice(document.cookie, stored(STORAGE_KEY)));
  const [brand, wear] = useState<Brand | null>(null);
  const choice = saved ?? brand?.colorMode ?? 'system';
  const [density, setDensityState] = useState<Density>(storedDensity);
  const [colorTheme, setColorThemeState] = useState<ColorTheme | null>(storedColorTheme);
  const [dark, setDark] = useState(prefersDark);
  const mode = resolveMode(choice, dark);

  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return undefined;
    const query = window.matchMedia(DARK_QUERY);
    const onChange = (event: MediaQueryListEvent) => setDark(event.matches);
    query.addEventListener?.('change', onChange);
    return () => query.removeEventListener?.('change', onChange);
  }, []);

  const branded = useMemo(() => brand && brandPalette(brand, mode), [brand, mode]);
  const own = useMemo(() => (colorTheme ? themePalette(colorTheme, mode) : branded), [colorTheme, mode, branded]);
  // A brand with colours for the other mode only has none here, but choosing it still means something.
  const brandAccent = useMemo(() => branded?.accent ?? (brand && brandPalette(brand, mode === 'dark' ? 'light' : 'dark')?.accent) ?? null, [branded, brand, mode]);
  const theme = useMemo(() => (own ? makeTheme(mode, density, own) : allThemes[density][mode]), [own, mode, density]);

  useEffect(() => applyMode(mode, own?.page), [mode, own]);

  const setChoice = useCallback((next: ColorChoice) => {
    saveChoice(next);
    setState(next);
  }, []);

  const setDensity = useCallback((next: Density) => {
    saveDensity(next);
    setDensityState(next);
  }, []);

  const setColorTheme = useCallback((next: ColorTheme | null) => {
    saveColorTheme(next);
    setColorThemeState(next);
  }, []);

  const value = useMemo(
    () => ({ choice, mode, setChoice, density, setDensity, colorTheme, setColorTheme, brandAccent }),
    [choice, mode, setChoice, density, setDensity, colorTheme, setColorTheme, brandAccent],
  );
  return (
    <ColorModeContext.Provider value={value}>
      <WearBrand.Provider value={wear}>
        <ThemeProvider theme={theme}>
          <CssBaseline />
          {children}
        </ThemeProvider>
      </WearBrand.Provider>
    </ColorModeContext.Provider>
  );
}
