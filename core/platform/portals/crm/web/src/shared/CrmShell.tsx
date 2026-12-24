/**
 * What the CRM adds around every page, inside the shared shell:
 *
 * - Named colour themes: DashApp's own accent, or one of nine more (Violet, Red,
 *   Coral, Saffron, Emerald, Teal, Ocean, Indigo, Berry). Each person picks one in My profile; it is kept on their
 *   account (layout board `crm-appearance`) with a copy in the browser (`crm_color_theme`) so pages paint right at
 *   once, and the accent follows it in light and dark mode, in the menu and on every page.
 * - The call window for the whole portal: a call stays on screen on every page.
 * - "Page not found" for an address under a section that has no such page.
 * - My profile: who you are, your role, the colour theme, light or dark, and Sign out.
 */
import { createTheme, ThemeProvider, useTheme } from '@mui/material/styles';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { loadLayout, notifyError, saveLayout, sectionPath, SectionHeader, ThemeToggle, usePortal } from '@dashapp/platform-ui';
import { useEffect, useMemo, useSyncExternalStore, type ComponentType, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { CallProvider } from '../leads/detail/CallWindow.tsx';

export type ColorTheme = { id: string; label: string; light: string | null; dark: string | null };

/** DashApp's accent first (the default), then nine themes with their light and dark accents. */
export const COLOR_THEMES: readonly ColorTheme[] = [
  { id: 'dashapp', label: 'DashApp', light: null, dark: null },
  { id: 'violet', label: 'Violet', light: '#693bba', dark: '#8860cd' },
  { id: 'red', label: 'Red', light: '#d32222', dark: '#de3535' },
  { id: 'coral', label: 'Coral', light: '#d04725', dark: '#d04725' },
  { id: 'saffron', label: 'Saffron', light: '#af640e', dark: '#af640e' },
  { id: 'emerald', label: 'Emerald', light: '#27865a', dark: '#27865a' },
  { id: 'teal', label: 'Teal', light: '#218383', dark: '#218383' },
  { id: 'ocean', label: 'Ocean', light: '#2478cc', dark: '#2478cc' },
  { id: 'indigo', label: 'Indigo', light: '#3140c4', dark: '#5c68d6' },
  { id: 'berry', label: 'Berry', light: '#be378c', dark: '#c84197' },
];
export const THEME_KEY = 'crm_color_theme';
export const DEFAULT_THEME = 'dashapp';
/** The engine's per-person store (`/layouts/:board`) the pick is kept in: `{ theme }`. */
export const THEME_BOARD = 'crm-appearance';
/** Names earlier releases kept in the browser. */
const RENAMED: Record<string, string> = { duncitRed: 'red' };

const listeners = new Set<() => void>();

export function readColorTheme(): string {
  try {
    const kept = window.localStorage.getItem(THEME_KEY) ?? DEFAULT_THEME;
    const id = RENAMED[kept] ?? kept;
    return COLOR_THEMES.some((t) => t.id === id) ? id : DEFAULT_THEME;
  } catch {
    return DEFAULT_THEME;
  }
}

export function saveColorTheme(id: string): void {
  try {
    if (id === DEFAULT_THEME) window.localStorage.removeItem(THEME_KEY);
    else window.localStorage.setItem(THEME_KEY, id);
  } catch {
    // storage blocked: the choice lasts for this page
  }
  listeners.forEach((l) => l());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  const onStorage = (e: StorageEvent) => e.key === THEME_KEY && listener();
  window.addEventListener('storage', onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener('storage', onStorage);
  };
}

/** Whose theme this page load already read, and how often a theme was picked here (a late answer never undoes a pick). */
const loaded = new Set<string>();
let picks = 0;

/** Picks a theme for this person: shown at once, then kept on their account. */
export async function pickColorTheme(org: string, id: string): Promise<void> {
  picks += 1;
  saveColorTheme(id);
  try {
    await saveLayout(org, THEME_BOARD, { theme: id });
  } catch {
    notifyError('The colour theme could not be saved to your account. It stays in this browser.');
  }
}

/** Reads the theme kept on the person's account, once per page load and organization. */
function useAccountTheme(org: string, email: string) {
  useEffect(() => {
    const who = `${org} ${email}`;
    if (loaded.has(who)) return;
    loaded.add(who);
    const before = picks;
    loadLayout<{ theme?: string }>(org, THEME_BOARD)
      .then((kept) => {
        if (picks === before && COLOR_THEMES.some((t) => t.id === kept?.theme)) saveColorTheme(kept!.theme!);
      })
      .catch(() => { loaded.delete(who); }); // the browser's copy stands; the next page asks again
  }, [org, email]);
}

/** The colour theme this person picked, live across tabs. */
export function useColorTheme(): string {
  return useSyncExternalStore(subscribe, readColorTheme, () => DEFAULT_THEME);
}

/** The accent of a theme in a mode; null for DashApp's own. */
export function accentFor(id: string, mode: 'light' | 'dark'): string | null {
  const t = COLOR_THEMES.find((x) => x.id === id);
  return t ? t[mode] : null;
}

const rgb = (hex: string) => {
  const n = Number.parseInt(hex.slice(1), 16);
  return `${(n >> 16) & 255} ${(n >> 8) & 255} ${n & 255}`;
};

/** The CSS variables a theme sets (the shell and every `tokens.accent…` follow them). */
export function accentVariables(accent: string, mode: 'light' | 'dark'): Record<string, string> {
  return {
    '--dash-accent': accent,
    '--dash-accent-text': accent,
    '--dash-accent-soft': `rgb(${rgb(accent)} / ${mode === 'dark' ? 0.14 : 0.08})`,
    '--dash-on-accent': '#ffffff',
  };
}

const VARS = ['--dash-accent', '--dash-accent-text', '--dash-accent-soft', '--dash-on-accent'];

/** Puts the picked accent on the page (menu included) and on MUI's primary colour inside. */
export function CrmTheme({ children }: Readonly<{ children: ReactNode }>) {
  const outer = useTheme();
  const id = useColorTheme();
  const mode = outer.palette.mode === 'dark' ? 'dark' : 'light';
  const accent = accentFor(id, mode);
  useEffect(() => {
    const root = document.documentElement;
    if (accent) for (const [k, v] of Object.entries(accentVariables(accent, mode))) root.style.setProperty(k, v);
    else for (const k of VARS) root.style.removeProperty(k);
  }, [accent, mode]);
  const theme = useMemo(
    () => (accent ? createTheme(outer, { palette: { primary: { main: accent, dark: accent, contrastText: '#ffffff' } } }) : outer),
    [outer, accent],
  );
  return accent ? <ThemeProvider theme={theme}>{children}</ThemeProvider> : <>{children}</>;
}

/** Sections whose pages own the addresses under them (a lead at `/leads/:id`, a contact at `/audience/:id`). */
export const OWNS_SUBPATHS = new Set(['leads', 'companies', 'contacts', 'deals', 'audience', 'email-templates', 'survey-results']);

export function PageNotFound({ backTo, backLabel }: Readonly<{ backTo: string; backLabel: string }>) {
  const navigate = useNavigate();
  return (
    <Stack spacing={2} sx={{ alignItems: 'flex-start', py: 4 }}>
      <Typography variant="h5" component="h1">Page not found</Typography>
      <Typography color="text.secondary">There is nothing at this address. The link may be wrong, or what it pointed at was deleted.</Typography>
      <Button variant="contained" onClick={() => navigate(backTo)}>{backLabel}</Button>
    </Stack>
  );
}

/** True when the address goes past the section (`/o/acme/reminders/x`). */
export function hasSubpath(pathname: string, base: string): boolean {
  return pathname.startsWith(`${base}/`) && pathname.slice(base.length).split('/').some(Boolean);
}

function Frame({ id, title, Page }: Readonly<{ id: string; title: string; Page: ComponentType<{ title: string }> }>) {
  const { org, session } = usePortal();
  const { pathname } = useLocation();
  useAccountTheme(org.slug, session.user.email);
  const base = sectionPath(org.slug, id);
  const missing = !OWNS_SUBPATHS.has(id) && hasSubpath(pathname, base);
  return (
    <CrmTheme>
      <CallProvider>
        {missing ? <PageNotFound backTo={base} backLabel={`Back to ${title}`} /> : <Page title={title} />}
      </CallProvider>
    </CrmTheme>
  );
}

/** Wraps a page in the CRM shell: its colour theme, the portal-wide call window and "Page not found". */
export function withCrmShell(id: string, Page: ComponentType<{ title: string }>): ComponentType<{ title: string }> {
  function CrmPage({ title }: Readonly<{ title: string }>) {
    return <Frame id={id} title={title} Page={Page} />;
  }
  CrmPage.displayName = `CrmPage(${id})`;
  return CrmPage;
}

const ROLE: Record<string, string> = { owner: 'Owner', admin: 'Admin', member: 'Member' };

function Swatch({ t, picked, onPick }: Readonly<{ t: ColorTheme; picked: boolean; onPick: () => void }>) {
  const outer = useTheme();
  const colour = t[outer.palette.mode === 'dark' ? 'dark' : 'light'] ?? outer.palette.primary.main;
  return (
    <Chip
      label={t.label}
      onClick={onPick}
      variant={picked ? 'filled' : 'outlined'}
      aria-pressed={picked}
      icon={<Box component="span" aria-hidden sx={{ width: 14, height: 14, borderRadius: '50%', bgcolor: colour, ml: 0.5 }} />}
      sx={picked ? { borderColor: colour } : undefined}
    />
  );
}

/** My profile: who you are in this organization, your colour theme, light or dark, and Sign out. */
export function ProfilePage({ title }: Readonly<{ title: string }>) {
  const { session, org } = usePortal();
  const picked = useColorTheme();
  const signOut = () => {
    try {
      window.sessionStorage.removeItem('crm.callTarget');
      window.localStorage.removeItem(THEME_KEY); // the next person here starts from their own
    } catch {
      // nothing to clear
    }
    window.location.assign(session.logout);
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Your account in this CRM and how the portal looks for you." />
      <Paper variant="outlined" sx={{ p: 2 }}>
        <Stack spacing={0.5}>
          <Typography variant="h6" component="h2">{session.user.name || session.user.email}</Typography>
          <Typography color="text.secondary">{session.user.email}</Typography>
          <Stack direction="row" spacing={1} sx={{ pt: 1 }}>
            <Chip size="small" label={`${ROLE[org.role] ?? org.role} of ${org.name}`} />
            {session.user.admin && <Chip size="small" color="secondary" label="DashApp team" />}
          </Stack>
        </Stack>
      </Paper>
      <Paper variant="outlined" sx={{ p: 2 }}>
        <Stack spacing={1.5}>
          <Typography variant="subtitle1" component="h2">Appearance</Typography>
          <Typography variant="body2" color="text.secondary">The colour theme sets the accent of the menu, buttons and highlights. It is kept on your account and follows you to every device.</Typography>
          <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }} role="group" aria-label="Colour theme">
            {COLOR_THEMES.map((t) => <Swatch key={t.id} t={t} picked={t.id === picked} onPick={() => void pickColorTheme(org.slug, t.id)} />)}
          </Stack>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            <Typography variant="body2">Light or dark</Typography>
            <ThemeToggle />
          </Stack>
        </Stack>
      </Paper>
      <Button variant="outlined" color="error" sx={{ alignSelf: 'flex-start' }} onClick={signOut}>Sign out</Button>
    </Stack>
  );
}
