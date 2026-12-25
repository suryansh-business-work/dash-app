import AdminPanelSettings from '@mui/icons-material/AdminPanelSettingsOutlined';
import AddCircleOutline from '@mui/icons-material/AddCircleOutlineOutlined';
import ChevronLeft from '@mui/icons-material/ChevronLeft';
import ChevronRight from '@mui/icons-material/ChevronRight';
import Dashboard from '@mui/icons-material/DashboardOutlined';
import AccountTree from '@mui/icons-material/AccountTreeOutlined';
import Apartment from '@mui/icons-material/ApartmentOutlined';
import Folder from '@mui/icons-material/FolderOutlined';
import Launch from '@mui/icons-material/RocketLaunchOutlined';
import MenuBook from '@mui/icons-material/MenuBookOutlined';
import Hub from '@mui/icons-material/HubOutlined';
import Person from '@mui/icons-material/PersonOutlined';
import PostAdd from '@mui/icons-material/PostAddOutlined';
import Sell from '@mui/icons-material/SellOutlined';
import ArrowBack from '@mui/icons-material/ArrowBack';
import Search from '@mui/icons-material/Search';
import Settings from '@mui/icons-material/SettingsOutlined';
import TrendingUp from '@mui/icons-material/TrendingUp';
import Widgets from '@mui/icons-material/WidgetsOutlined';
import { Badge, Box, IconButton, InputAdornment, Link as MuiLink, List, ListItemButton, ListItemIcon, ListItemText, Stack, TextField, Tooltip, Typography, type SxProps, type Theme } from '@mui/material';
import { useEffect, useRef, useState, type ReactNode, type SyntheticEvent } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { useApi } from '../api.ts';
import { useIsAdmin, useIsOnlyPartner } from '../auth.tsx';
import { Brand, BrandMark } from './Brand.tsx';
import { useAppNav } from './portal/AppNav.tsx';

export type SidebarMode = 'full' | 'icon' | 'closed';
export const SIDEBAR_WIDTH: Record<SidebarMode, number> = { full: 264, icon: 76, closed: 0 };

export type NavItem = { to: string; label: string; icon: ReactNode; admin?: boolean; members?: boolean; badge?: 'requests'; group?: NavGroupId };
export type NavGroupId = 'dynamic-app';

/** Parents in the menu: their items open as a menu level of their own, with Back to the main menu. */
export const NAV_GROUPS: Record<NavGroupId, { label: string; icon: ReactNode }> = {
  'dynamic-app': { label: 'Dynamic App', icon: <Widgets /> },
};

/**
 * `admin`: platform administrators only. Invited members see My organizations, Apps and Profile; someone who is only a
 * partner of an organization does not see what is for its members (`members`).
 */
export const NAV: NavItem[] = [
  { to: '/', label: 'Dashboard', icon: <Dashboard />, admin: true },
  { to: '/my-organizations', label: 'My organizations', icon: <Launch /> },
  { to: '/organizations', label: 'Organizations', icon: <Apartment />, admin: true },
  { to: '/plans', label: 'Plans', icon: <Sell />, admin: true },
  { to: '/growth', label: 'Growth', icon: <TrendingUp />, admin: true },
  { to: '/apps', label: 'Apps', icon: <AccountTree />, members: true },
  { to: '/standards', label: 'Standards', icon: <MenuBook />, admin: true },
  { to: '/create', label: 'Create app', icon: <AddCircleOutline />, admin: true, group: 'dynamic-app' },
  { to: '/projects', label: 'Projects', icon: <Folder />, admin: true, group: 'dynamic-app' },
  { to: '/config', label: 'Configuration', icon: <Settings />, admin: true, group: 'dynamic-app' },
  { to: '/integrations', label: 'Integrations', icon: <Hub />, admin: true },
  { to: '/integration-requests', label: 'Integration requests', icon: <PostAdd />, admin: true, badge: 'requests' },
  { to: '/super-admins', label: 'Super-admins', icon: <AdminPanelSettings />, admin: true },
  { to: '/profile', label: 'Profile', icon: <Person /> },
];

export function navFor(admin: boolean, onlyPartner = false): NavItem[] {
  if (!onlyPartner) return NAV.filter((item) => admin || !item.admin);
  return NAV.filter((item) => !item.admin && !item.members).map((item) => (item.to === '/my-organizations' ? { ...item, label: 'My partner page' } : item));
}

const HELP_LINKS = [
  { to: '/standards?file=agent.md', label: 'Project standards' },
  { to: '/config?file=skills%2Fcreate-app%2FSKILL.md', label: 'Create-app skill' },
  { to: '/config?tab=settings', label: 'Portal settings' },
];

/** Fired by the Integration requests page after a change, so the menu badge refreshes. */
export const REQUESTS_CHANGED_EVENT = 'portal:integration-requests-changed';

/** Number of integration requests still waiting for an answer (platform admins only). */
function useOpenRequests(admin: boolean, pathname: string): number {
  const { data, reload } = useApi<{ requested: number }>(admin ? '/platform/integration-requests/summary' : null);
  useEffect(() => {
    void reload();
  }, [pathname, reload]);
  useEffect(() => {
    const refresh = () => void reload();
    window.addEventListener(REQUESTS_CHANGED_EVENT, refresh);
    return () => window.removeEventListener(REQUESTS_CHANGED_EVENT, refresh);
  }, [reload]);
  return data?.requested ?? 0;
}

export function isActive(pathname: string, to: string): boolean {
  return to === '/' ? pathname === '/' : pathname === to || pathname.startsWith(`${to}/`);
}

type Props = Readonly<{ mode: SidebarMode; onModeChange: (mode: SidebarMode) => void; onNavigate?: () => void }>;

export function Sidebar({ mode, onModeChange, onNavigate }: Props) {
  const location = useLocation();
  const navigate = useNavigate();
  const [query, setQuery] = useState('');
  const searchInput = useRef<HTMLInputElement>(null);
  const admin = useIsAdmin();
  const full = mode === 'full';
  const openRequests = useOpenRequests(admin, location.pathname);
  const app = useAppNav();
  const items = navFor(admin, useIsOnlyPartner());
  const routeLevel = levelOf(location.pathname, items, app.projectId);
  // Back and drilling in change the level shown without leaving the page; opening another page shows its own level.
  const [browsed, setBrowsed] = useState<{ path: string; level: Level } | null>(null);
  const level = browsed?.path === location.pathname ? browsed.level : routeLevel;
  const show = (next: Level) => setBrowsed({ path: location.pathname, level: next });

  const search = (event: SyntheticEvent) => {
    event.preventDefault();
    if (!query.trim()) return;
    void navigate(`/standards?q=${encodeURIComponent(query.trim())}`);
    onNavigate?.();
  };

  const openSearch = () => {
    onModeChange('full');
    setTimeout(() => searchInput.current?.focus(), 220);
  };

  return (
    <Box
      component="aside"
      aria-label="Sidebar"
      sx={{
        width: SIDEBAR_WIDTH[mode], height: '100%', display: 'flex', flexDirection: 'column', overflowX: 'hidden',
        bgcolor: 'background.paper', borderRight: 1, borderColor: 'divider',
        overflowY: 'auto', p: full ? 2 : 1.25, transition: 'width 200ms ease, padding 200ms ease', '@media (prefers-reduced-motion: reduce)': { transition: 'none' },
      }}
    >
      <Box sx={{ mb: 2.5, display: 'flex', flexDirection: 'column', gap: 0.25, alignItems: full ? 'flex-start' : 'center', justifyContent: 'center', minHeight: 44, flexShrink: 0, px: full ? 1 : 0 }}>
        {full ? <Brand compact /> : <BrandMark size={36} />}
        {full && <Typography variant="caption" color="text.secondary" sx={{ lineHeight: 1.4 }}>Super-admin</Typography>}
      </Box>

      {!admin ? null : full ? (
        <form onSubmit={search} role="search">
          <TextField
            fullWidth placeholder="Search standards…" value={query} onChange={(event) => setQuery(event.target.value)} inputRef={searchInput}
            slotProps={{ htmlInput: { 'aria-label': 'Search standards' }, input: { endAdornment: <InputAdornment position="end"><Search fontSize="small" /></InputAdornment> } }}
          />
        </form>
      ) : (
        <Tooltip title="Search standards" placement="right">
          <IconButton onClick={openSearch} aria-label="Search standards" sx={{ alignSelf: 'center', border: 1, borderColor: 'divider', borderRadius: 1 }}>
            <Search fontSize="small" />
          </IconButton>
        </Tooltip>
      )}

      {level !== 'main' && (
        <NavRow
          full={full} label="Back" hint={level === 'project' ? 'Back to Dynamic App' : 'Back to the menu'} icon={<ArrowBack />} sx={{ mt: 2 }}
          onClick={() => show(level === 'project' ? 'dynamic-app' : 'main')}
        />
      )}
      {full && (
        <Typography variant="overline" color="text.secondary" noWrap title={level === 'project' ? app.name : undefined} sx={{ mt: level === 'main' ? 3 : 1.5, mb: 0.5, px: 1.5, lineHeight: 2, flexShrink: 0 }}>
          {level === 'main' ? 'Menu' : level === 'project' ? app.name : NAV_GROUPS[level].label}
        </Typography>
      )}
      <List
        component="nav" aria-label={level === 'main' ? 'Main navigation' : level === 'project' ? 'App portals' : `${NAV_GROUPS[level].label} navigation`}
        sx={{ display: 'flex', flexDirection: 'column', gap: 0.5, mt: full ? 0 : 2 }}
      >
        {level === 'project' && app.items.map((item) => (
          <NavRow key={item.to} full={full} to={item.to} label={item.label} icon={item.icon} active={item.active} onClick={onNavigate} />
        ))}
        {level !== 'project' && items.map((item, index) => {
          if (level === 'main' && item.group) {
            // The group shows once, where its first item would be, and opens its own level.
            if (items[index - 1]?.group === item.group) return null;
            const group = item.group;
            const holdsPage = items.some((other) => other.group === group && isActive(location.pathname, other.to)) || (group === 'dynamic-app' && !!app.projectId);
            return (
              <NavRow key={`group-${group}`} full={full} label={NAV_GROUPS[group].label} icon={NAV_GROUPS[group].icon} active={holdsPage} drill onClick={() => show(group)} />
            );
          }
          if (level !== 'main' && item.group !== level) return null;
          const count = item.badge === 'requests' ? openRequests : 0;
          const icon = count ? <Badge badgeContent={count} color="primary" max={99} sx={{ '& .MuiBadge-badge': { fontSize: 10, height: 16, minWidth: 16 } }}>{item.icon}</Badge> : item.icon;
          return (
            <NavRow
              key={item.to} full={full} to={item.to} label={item.label} hint={count ? `${item.label}, ${count} waiting` : undefined} icon={icon}
              active={isActive(location.pathname, item.to)} onClick={onNavigate}
            />
          );
        })}
      </List>

      <Box sx={{ flexGrow: 1 }} />
      {full && admin && (
        <Stack spacing={1} sx={{ px: 1.5, mt: 3, mb: 2 }}>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>Need help?</Typography>
          {HELP_LINKS.map((link) => (
            <MuiLink key={link.to} component={Link} to={link.to} onClick={onNavigate} variant="body2" color="text.secondary" underline="hover">{link.label}</MuiLink>
          ))}
        </Stack>
      )}
      <Tooltip title={full ? 'Collapse to icons' : 'Expand sidebar'} placement="right">
        <IconButton
          onClick={() => onModeChange(full ? 'icon' : 'full')} aria-label={full ? 'Collapse sidebar to icons' : 'Expand sidebar'}
          sx={{ alignSelf: full ? 'flex-end' : 'center', flexShrink: 0, mt: 1, border: 1, borderColor: 'divider', borderRadius: 1 }}
        >
          {full ? <ChevronLeft fontSize="small" /> : <ChevronRight fontSize="small" />}
        </IconButton>
      </Tooltip>
    </Box>
  );
}

type Level = 'main' | NavGroupId | 'project';

/** The menu level a page belongs to: inside a project, inside a group, or the main menu. */
export function levelOf(pathname: string, items: readonly NavItem[], projectId: string | null): Level {
  if (projectId) return 'project';
  return items.find((item) => item.group && isActive(pathname, item.to))?.group ?? 'main';
}

type RowProps = Readonly<{
  full: boolean; label: string; icon: ReactNode; hint?: string; to?: string; active?: boolean; drill?: boolean;
  onClick?: () => void; sx?: SxProps<Theme>;
}>;

/** One menu row: a page link, a group that opens its level (`drill`), or Back. Icons only: a tooltip names it. */
function NavRow({ full, label, icon, hint, to, active = false, drill = false, onClick, sx }: RowProps) {
  const name = hint ?? label;
  const button = (
    <ListItemButton
      {...(to ? { component: Link, to } : {})} onClick={onClick} aria-current={to && active ? 'page' : undefined}
      aria-label={full && !hint ? undefined : name}
      sx={[{
        borderRadius: 1, justifyContent: full ? 'flex-start' : 'center', px: 1.5, py: 0.75, minHeight: 44, flexGrow: 0,
        bgcolor: active ? 'action.selected' : 'transparent', boxShadow: active ? (t: Theme) => `inset 2px 0 0 ${t.palette.primary.main}` : 'none',
      }, ...(Array.isArray(sx) ? sx : [sx])]}
    >
      <ListItemIcon sx={{ minWidth: full ? 36 : 0, '& svg': { fontSize: 21 }, color: active ? 'text.primary' : 'text.secondary' }}>{icon}</ListItemIcon>
      {full && <ListItemText primary={label} slotProps={{ primary: { sx: { fontWeight: active ? 600 : 500, fontSize: '0.9375rem' } } }} />}
      {full && drill && <ChevronRight fontSize="small" sx={{ color: 'text.secondary' }} />}
    </ListItemButton>
  );
  return full ? button : <Tooltip title={name} placement="right">{button}</Tooltip>;
}
