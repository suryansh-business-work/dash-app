/**
 * Light, dark or System (the device setting, the default). The choice is the website's: `localStorage.theme` is
 * `light` or `dark` (absent for System, as core/dashapp/website/public/boot.js reads it), and the cookie
 * `dashapp_theme` on `.dashapp.cloud` carries it across the website and every portal (localStorage is per host).
 * The cookie is read first.
 *
 * The density (Comfortable, the default, or Compact for people who want dense tables) is kept the same way, under
 * `dashapp_density`.
 */
import CssBaseline from '@mui/material/CssBaseline';
import { ThemeProvider } from '@mui/material/styles';
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { WearBrand } from './brand/brand.ts';
import { brandPalette } from './brand/palette.ts';
import { allThemes, makeTheme, palettes, type Density, type Mode } from './theme.ts';
import type { Brand } from './types.ts';

export type ColorChoice = 'system' | Mode;

export const STORAGE_KEY = 'theme';
export const COOKIE = 'dashapp_theme';
export const DENSITY_KEY = 'dashapp_density';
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
export function choiceCookie(choice: ColorChoice | Density, hostname: string, secure: boolean, name = COOKIE): string {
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

/** The density saved in this browser. */
export function storedDensity(): Density {
  return (cookieValue(document.cookie, DENSITY_KEY) ?? stored(DENSITY_KEY)) === 'compact' ? 'compact' : 'comfortable';
}

export function saveDensity(density: Density): void {
  try {
    storage()?.setItem(DENSITY_KEY, density);
  } catch {
    // storage full or blocked: the cookie still carries the choice
  }
  document.cookie = choiceCookie(density, window.location.hostname, window.location.protocol === 'https:', DENSITY_KEY);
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
};

const ColorModeContext = createContext<ColorModeValue>({ choice: 'light', mode: 'light', setChoice: () => {}, density: 'comfortable', setDensity: () => {} });

export function useColorMode(): ColorModeValue {
  return useContext(ColorModeContext);
}

/**
 * The MUI theme of the saved choice (following the device while it is System) and density, with CssBaseline. The open
 * organization's brand (`useBrand`) puts its colours in, and its mode for people who chose none.
 */
export function ColorModeProvider({ children, initial }: Readonly<{ children: ReactNode; initial?: ColorChoice }>) {
  const [saved, setState] = useState<ColorChoice | null>(() => initial ?? savedChoice(document.cookie, stored(STORAGE_KEY)));
  const [brand, wear] = useState<Brand | null>(null);
  const choice = saved ?? brand?.colorMode ?? 'system';
  const [density, setDensityState] = useState<Density>(storedDensity);
  const [dark, setDark] = useState(prefersDark);
  const mode = resolveMode(choice, dark);

  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return undefined;
    const query = window.matchMedia(DARK_QUERY);
    const onChange = (event: MediaQueryListEvent) => setDark(event.matches);
    query.addEventListener?.('change', onChange);
    return () => query.removeEventListener?.('change', onChange);
  }, []);

  const own = useMemo(() => brand && brandPalette(brand, mode), [brand, mode]);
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

  const value = useMemo(() => ({ choice, mode, setChoice, density, setDensity }), [choice, mode, setChoice, density, setDensity]);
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
