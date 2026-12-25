import ChevronLeft from '@mui/icons-material/ChevronLeft';
import ChevronRight from '@mui/icons-material/ChevronRight';
import KeyboardArrowDown from '@mui/icons-material/KeyboardArrowDown';
import KeyboardArrowUp from '@mui/icons-material/KeyboardArrowUp';
import Menu from '@mui/icons-material/Menu';
import Search from '@mui/icons-material/Search';
import Badge from '@mui/material/Badge';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import ButtonBase from '@mui/material/ButtonBase';
import Divider from '@mui/material/Divider';
import Drawer from '@mui/material/Drawer';
import IconButton from '@mui/material/IconButton';
import InputAdornment from '@mui/material/InputAdornment';
import List from '@mui/material/List';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemIcon from '@mui/material/ListItemIcon';
import ListItemText from '@mui/material/ListItemText';
import ListSubheader from '@mui/material/ListSubheader';
import TextField from '@mui/material/TextField';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useTheme } from '@mui/material/styles';
import { Fragment, useCallback, useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { BrandLogo } from '../brand/BrandLogo.tsx';
import { useApi, waitingPath } from '../api.ts';
import { brandName } from '../brand/brand.ts';
import { usePolling } from '../feedback/usePolling.ts';
import { t } from '../i18n/texts.ts';
import { canManage, sectionPath } from '../context.ts';
import { useScrollStop } from '../kit/ScrollBox.tsx';
import { HeaderJobs } from '../jobs/HeaderJobs.tsx';
import { hiddenText, TOUCH, tokens } from '../theme.ts';
import { GlobalSearch } from '../search/GlobalSearch.tsx';
import { Tours } from '../tours/Tours.tsx';
import { toursOf } from '../tours/tours.ts';
import type { PortalDefinition, Section, Session, SessionOrg, Tour } from '../types.ts';
import { AskAssistant } from '../assistant/AskAssistant.tsx';
import { AppLauncher } from './AppLauncher.tsx';
import { ClosedBanner } from './Closed.tsx';
import { Footer } from './Footer.tsx';
import { OrgSwitcher } from './OrgSwitcher.tsx';
import { sectionIcon } from './sectionIcon.tsx';
import { ThemeToggle } from './ThemeToggle.tsx';
import { UserMenu } from './UserMenu.tsx';

/** The first tab stop of a page, shown while it has the focus: jumps over the header and the menu to the page itself. */
function SkipLink() {
  const toPage = (event: MouseEvent) => {
    event.preventDefault();
    document.getElementById(PAGE_ID)!.focus();
  };
  return (
    <Button
      href={`#${PAGE_ID}`} onClick={toPage} variant="contained"
      sx={{ position: 'fixed', top: 8, left: 8, zIndex: 'tooltip', '&:not(:focus)': { clipPath: 'inset(50%)', pointerEvents: 'none' } }}
    >
      {t('Skip to content')}
    </Button>
  );
}

/** Sections this person sees: the members section only for organization owners and admins. */
export function visibleSections(definition: PortalDefinition, session: Session, org: SessionOrg): Section[] {
  return definition.sections.filter((section) => (!['members', 'lists'].includes(section.kind) || canManage(session, org)) && (!section.admin || session.user.admin) && (!org.limits?.pages || org.limits.pages.includes(section.id)));
}

type HeaderProps = Readonly<{
  session: Session; org: SessionOrg | null; portalName: string; section?: string; onMenu?: () => void;
  /** What the portal puts in the header itself (its bell). */
  extra?: ReactNode;
  /** The tours the account menu plays again. */
  tours?: readonly Tour[];
  /** The pages this person opens here: what the search box offers before anything is typed. */
  sections?: readonly Section[];
}>;

/** The header: organization (switcher), portal name, the portal's own part, app launcher and account menu. */
export function Header({ session, org, portalName, section, onMenu, extra, tours, sections }: HeaderProps) {
  return (
    <Box
      component="header"
      sx={{ position: 'sticky', top: 0, zIndex: 'appBar', height: tokens.header, flexShrink: 0, display: 'flex', alignItems: 'center', gap: { xs: 0, sm: 0.5 }, px: { xs: 0.5, sm: 1.5 }, bgcolor: 'background.paper', borderBottom: 1, borderColor: 'divider', minWidth: 0 }}
    >
      {onMenu && <IconButton aria-label={t('Open navigation')} data-tour="menu" onClick={onMenu}><Menu fontSize="small" /></IconButton>}
      {org && <Box sx={{ display: { xs: 'none', sm: 'block' }, mr: 0.5 }}><BrandLogo org={org} /></Box>}
      <Box data-tour="organization" sx={{ display: 'flex', alignItems: 'center', minWidth: 0, flexGrow: { xs: 1, md: 0 } }}>
        <OrgSwitcher orgs={session.orgs} current={org} section={section}>
          <Box component="span" sx={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', maxWidth: { xs: 110, sm: 240 } }}>{org ? brandName(org) : t('Organizations')}</Box>
        </OrgSwitcher>
        <Typography component="span" sx={{ color: 'text.secondary', fontWeight: 500, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis', minWidth: 0 }}>
          <Box component="span" sx={{ color: tokens.borderStrong, mr: 0.75 }} aria-hidden>·</Box>{portalName}
        </Typography>
      </Box>
      {org && <GlobalSearch session={session} org={org} sections={sections} />}
      {org?.limits?.readOnly && <Chip size="small" label={t('Read only')} sx={{ display: { xs: 'none', sm: 'inline-flex' } }} />}
      {org && <AskAssistant key={`assistant-${org.slug}`} session={session} org={org} portalName={portalName} section={sections?.find((s) => s.id === section)?.label} />}
      {org && <HeaderJobs key={org.slug} />}
      {extra}
      {org && <Box data-tour="apps" sx={{ display: 'flex' }}><AppLauncher apps={session.apps} org={org} currentId={session.portal.id} /></Box>}
      <ThemeToggle />
      <Box data-tour="account" sx={{ display: 'flex' }}><UserMenu session={session} org={org} tours={tours} /></Box>
    </Box>
  );
}

const PAGE_ID = 'page';
/** The page itself can be focused (by the skip link) but is no tab stop, so it shows no ring around the whole page. */
const PAGE = { component: 'main', id: PAGE_ID, 'data-tour': 'page' } as const;

/** The scrolling page. A long page with nothing to tab to is a tab stop itself, so the arrow keys scroll it. */
function Page({ sx, children }: Readonly<{ sx: object; children: ReactNode }>) {
  const ref = useRef<HTMLElement>(null);
  const stop = useScrollStop(ref);
  return <Box ref={ref} {...PAGE} tabIndex={stop ? 0 : -1} sx={{ flexGrow: 1, minWidth: 0, overflowY: 'auto', '&:focus, &:focus-visible': { outline: stop ? `2px solid ${tokens.focus}` : 'none', outlineOffset: -2 }, ...sx }}>{children}</Box>;
}

const MODE_KEY = 'dashapp.nav.mode';
const CLOSED_KEY = 'dashapp.nav.closed';

export type NavMode = 'full' | 'icon';

function readStored<T>(key: string, fallback: T, valid: (value: unknown) => value is T): T {
  try {
    const raw = window.localStorage.getItem(key);
    const value: unknown = raw === null ? null : JSON.parse(raw);
    return valid(value) ? value : fallback;
  } catch {
    return fallback;
  }
}

function store(key: string, value: unknown) {
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Private mode or a full quota: the choice lasts for this page only.
  }
}

const isMode = (value: unknown): value is NavMode => value === 'full' || value === 'icon';
const isNames = (value: unknown): value is string[] => Array.isArray(value) && value.every((v) => typeof v === 'string');

/** The navigation's width (full or icons) and closed groups, remembered in this browser across portals. */
function useNavState() {
  const [mode, setModeState] = useState<NavMode>(() => readStored(MODE_KEY, 'full', isMode));
  const [closed, setClosed] = useState<string[]>(() => readStored(CLOSED_KEY, [], isNames));
  const setMode = useCallback((next: NavMode) => {
    setModeState(next);
    store(MODE_KEY, next);
  }, []);
  const toggleGroup = useCallback((group: string) => {
    setClosed((current) => {
      const next = current.includes(group) ? current.filter((g) => g !== group) : [...current, group];
      store(CLOSED_KEY, next);
      return next;
    });
  }, []);
  return { mode, setMode, closed, toggleGroup };
}

const headingSx = { fontSize: '0.8125rem', fontWeight: 600, textTransform: 'uppercase', letterSpacing: '0.04em', color: 'text.secondary' } as const;
const selectedSx = { '&.Mui-selected': { bgcolor: tokens.accentSoft, color: tokens.accentText, '&:hover': { bgcolor: tokens.accentSoft } } } as const;

type NavProps = Readonly<{
  sections: Section[]; org: string; active: string; mode: NavMode; closed: readonly string[];
  /** How much waits on each page, by section id. */
  waiting?: Readonly<Record<string, number>>;
  onToggleGroup: (group: string) => void; onMode?: (mode: NavMode) => void; onNavigate?: () => void;
}>;

/** Section links with a search box and groups that open and close; as icons, each link has a tooltip. */
export function NavList({ sections, org, active, mode, closed, waiting = {}, onToggleGroup, onMode, onNavigate }: NavProps) {
  const [query, setQuery] = useState('');
  const input = useRef<HTMLInputElement>(null);
  const full = mode === 'full';
  const needle = full ? query.trim().toLowerCase() : '';
  const shown = needle ? sections.filter((s) => `${s.label} ${s.group ?? ''}`.toLowerCase().includes(needle)) : sections;

  const openSearch = () => {
    onMode?.('full');
    setTimeout(() => input.current?.focus(), 0);
  };

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', minHeight: 0, flexGrow: 1 }}>
      <Box sx={{ px: 1, pt: 1, display: 'flex', justifyContent: 'center' }}>
        {full ? (
          <TextField
            size="small" fullWidth placeholder={t('Search menu')} value={query} inputRef={input}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => { if (event.key === 'Escape') setQuery(''); }}
            slotProps={{
              htmlInput: { 'aria-label': t('Search menu') },
              input: { startAdornment: <InputAdornment position="start"><Search fontSize="small" /></InputAdornment> },
            }}
          />
        ) : (
          <Tooltip title={t('Search menu')} placement="right">
            <IconButton aria-label={t('Search menu')} onClick={openSearch} sx={{ border: 1, borderColor: 'divider', borderRadius: 1 }}>
              <Search fontSize="small" />
            </IconButton>
          </Tooltip>
        )}
      </Box>
      <List component="nav" aria-label={t('Sections')} sx={{ px: 1, py: 1, overflowY: 'auto', flexGrow: 1 }}>
        {shown.length === 0 && <Typography variant="body2" color="text.secondary" sx={{ px: 1, py: 0.5 }}>{t('Nothing matches “{{search}}”.', { search: query.trim() })}</Typography>}
        {shown.map((section, index) => {
          const selected = section.id === active;
          const group = section.group ?? null;
          const heading = group && group !== shown[index - 1]?.group ? group : null;
          // Searching shows every match; otherwise a closed group hides its links (but never the page you are on).
          const hidden = !needle && full && group !== null && closed.includes(group) && !selected;
          const Icon = sectionIcon(section);
          const count = waiting[section.id] ?? 0;
          const waits = count > 0 ? t('{{count}} waiting', { count }) : '';
          const name = `${section.label} ${waits}`.trim();
          const link = (
            <ListItemButton
              component={RouterLink} to={sectionPath(org, section.id)} selected={selected} onClick={onNavigate}
              aria-current={selected ? 'page' : undefined} aria-label={full ? undefined : name}
              sx={{ borderRadius: 1, mb: 0.25, py: 0.25, justifyContent: full ? 'flex-start' : 'center', ...selectedSx }}
            >
              <ListItemIcon sx={{ minWidth: full ? 34 : 0, color: 'inherit', '& svg': { fontSize: 20 } }}>
                {full ? <Icon /> : <Badge badgeContent={count} max={99} color="primary"><Icon /></Badge>}
              </ListItemIcon>
              {full && <ListItemText primary={section.label} slotProps={{ primary: { noWrap: true, variant: 'body2', sx: { fontWeight: selected ? 600 : 500 } } }} />}
              {full && count > 0 && <Chip size="small" label={count > 999 ? '999+' : count} aria-hidden sx={{ ml: 1, height: 20, fontVariantNumeric: 'tabular-nums' }} />}
              {full && waits && <Box component="span" sx={hiddenText}>{waits}</Box>}
            </ListItemButton>
          );
          return (
            <Fragment key={section.id}>
              {heading && full && (
                <ListSubheader component="div" disableSticky disableGutters sx={{ bgcolor: 'transparent', mt: 1, lineHeight: 1.5 }}>
                  <ButtonBase
                    onClick={() => onToggleGroup(heading)} disabled={!!needle} aria-expanded={needle ? true : !closed.includes(heading)}
                    sx={{ ...headingSx, width: '100%', minHeight: 36, [TOUCH]: { minHeight: 44 }, justifyContent: 'space-between', px: 1, borderRadius: 1, '&:hover': { color: 'text.primary' } }}
                  >
                    {heading}
                    {!needle && (closed.includes(heading) ? <KeyboardArrowDown sx={{ fontSize: 18 }} aria-hidden /> : <KeyboardArrowUp sx={{ fontSize: 18 }} aria-hidden />)}
                  </ButtonBase>
                </ListSubheader>
              )}
              {heading && !full && <Divider sx={{ my: 0.75 }} aria-hidden />}
              {!hidden && (full ? link : <Tooltip title={name} placement="right">{link}</Tooltip>)}
            </Fragment>
          );
        })}
      </List>
      {onMode && (
        <Box sx={{ p: 1, display: 'flex', justifyContent: full ? 'flex-end' : 'center', borderTop: 1, borderColor: 'divider' }}>
          <Tooltip title={full ? t('Collapse to icons') : t('Expand menu')} placement="right">
            <IconButton onClick={() => onMode(full ? 'icon' : 'full')} aria-label={full ? t('Collapse menu to icons') : t('Expand menu')} sx={{ border: 1, borderColor: 'divider', borderRadius: 1 }}>
              {full ? <ChevronLeft fontSize="small" /> : <ChevronRight fontSize="small" />}
            </IconButton>
          </Tooltip>
        </Box>
      )}
    </Box>
  );
}

/**
 * The page is a frame the height of the screen: the header stays at the top and the footer at the bottom, and only
 * the menu and the page between them scroll (each on its own).
 */
const FRAME = { height: '100vh', '@supports (height: 100dvh)': { height: '100dvh' }, display: 'flex', flexDirection: 'column', overflow: 'hidden' } as const;

/** The room between the sections of a page: every page is a stack of them. */
const SECTIONS = { '& > .MuiStack-root > :not(style) ~ :not(style)': { mt: tokens.section } } as const;

type ShellProps = Readonly<{ definition: PortalDefinition; session: Session; org: SessionOrg; section: string; header?: ReactNode; children: ReactNode }>;

const ASK_AGAIN = 60_000;

/** What waits on the pages of the menu; asked again when another page opens and every minute. */
function useWaiting(org: SessionOrg, sections: readonly Section[], section: string) {
  const any = sections.some((s) => s.waiting);
  const { data, reload } = useApi<Record<string, number>>(any ? waitingPath(org.slug) : null);
  usePolling(reload, { intervalMs: ASK_AGAIN, enabled: any });
  const last = useRef(section);
  useEffect(() => {
    if (last.current === section) return;
    last.current = section;
    reload();
  }, [section, reload]);
  return data ?? undefined;
}

/** Header, section navigation (full or icons; a drawer under 900px), main content and footer. */
export function Shell({ definition, session, org, section, header, children }: ShellProps) {
  const theme = useTheme();
  const wide = useMediaQuery(theme.breakpoints.up('md'), { noSsr: true });
  const [open, setOpen] = useState(false);
  const nav = useNavState();
  const sections = visibleSections(definition, session, org);
  const tours = toursOf(definition, sections);
  const waiting = useWaiting(org, sections, section);
  const list = (mode: NavMode, onMode?: (mode: NavMode) => void) => (
    <NavList sections={sections} org={org.slug} active={section} mode={mode} closed={nav.closed} waiting={waiting} onToggleGroup={nav.toggleGroup} onMode={onMode} onNavigate={() => setOpen(false)} />
  );

  return (
    <Box sx={FRAME}>
      <SkipLink />
      <Header session={session} org={org} portalName={definition.name} section={section} onMenu={wide ? undefined : () => setOpen(true)} extra={header} tours={tours} sections={sections} />
      <ClosedBanner session={session} portal={definition.name} />
      <Tours tours={tours} section={section} />
      <Box sx={{ display: 'flex', flexGrow: 1, minWidth: 0, minHeight: 0 }}>
        {wide ? (
          <Box
            component="aside" aria-label={t('Menu')} data-tour="menu"
            sx={{ width: nav.mode === 'full' ? tokens.nav : tokens.navIcons, flexShrink: 0, borderRight: 1, borderColor: 'divider', bgcolor: 'background.paper', transition: 'width 200ms ease', '@media (prefers-reduced-motion: reduce)': { transition: 'none' } }}
          >
            <Box sx={{ height: '100%', display: 'flex', flexDirection: 'column' }}>
              {list(nav.mode, nav.setMode)}
            </Box>
          </Box>
        ) : (
          <Drawer open={open} onClose={() => setOpen(false)} slotProps={{ paper: { sx: { width: 300, maxWidth: '85vw', display: 'flex', flexDirection: 'column' } } }}>
            <Typography variant="subtitle2" sx={{ px: 2, pt: 1.5 }}>{definition.name}</Typography>
            {list('full')}
          </Drawer>
        )}
        <Page sx={{ overflowX: 'hidden', p: { xs: 2, md: tokens.pagePadding }, ...SECTIONS }}>{children}</Page>
      </Box>
      <Footer website={session.website} brand={org.brand} />
    </Box>
  );
}

/** Header and footer around a message, for pages outside an organization. */
export function BareShell({ session, portalName, children }: Readonly<{ session: Session | null; portalName: string; children: ReactNode }>) {
  return (
    <Box sx={FRAME}>
      {session && <SkipLink />}
      {session && <Header session={session} org={null} portalName={portalName} />}
      {session && <ClosedBanner session={session} portal={portalName} />}
      <Page sx={{ p: 2, display: 'grid', placeItems: 'center' }}>{children}</Page>
      <Footer website={session?.website} />
    </Box>
  );
}
