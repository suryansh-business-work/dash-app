import AddCircleOutline from '@mui/icons-material/AddCircleOutlineOutlined';
import ArrowDropDown from '@mui/icons-material/ArrowDropDown';
import DarkMode from '@mui/icons-material/DarkModeOutlined';
import Description from '@mui/icons-material/DescriptionOutlined';
import HomeOutlined from '@mui/icons-material/HomeOutlined';
import LightMode from '@mui/icons-material/LightModeOutlined';
import Logout from '@mui/icons-material/Logout';
import Menu from '@mui/icons-material/Menu';
import MenuOpen from '@mui/icons-material/MenuOpen';
import NotificationsNone from '@mui/icons-material/NotificationsNone';
import Person from '@mui/icons-material/PersonOutlined';
import Settings from '@mui/icons-material/SettingsOutlined';
import ViewSidebar from '@mui/icons-material/ViewSidebarOutlined';
import { Badge, Box, Button, ButtonBase, Divider, IconButton, ListItemIcon, ListItemText, Menu as MuiMenu, MenuItem, Stack, Tooltip, Typography } from '@mui/material';
import { useEffect, useState, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { api, type JobDetail, type PublicUser } from '../api.ts';
import { useAuth, useIsAdmin, useIsOnlyPartner } from '../auth.tsx';
import type { ThemeMode } from '../theme.ts';
import { isActive, navFor, type SidebarMode } from './Sidebar.tsx';
import { UserAvatar } from './UserAvatar.tsx';

const NEXT_MODE: Record<SidebarMode, { next: SidebarMode; label: string; icon: ReactNode }> = {
  full: { next: 'icon', label: 'Collapse sidebar to icons (Ctrl+B)', icon: <MenuOpen fontSize="small" /> },
  icon: { next: 'closed', label: 'Close sidebar (Ctrl+B)', icon: <ViewSidebar fontSize="small" /> },
  closed: { next: 'full', label: 'Open sidebar (Ctrl+B)', icon: <Menu fontSize="small" /> },
};

const CREATE_ITEMS = [
  { to: '/create', label: 'New app', hint: 'Run the create-app skill', icon: <AddCircleOutline fontSize="small" /> },
  { to: '/standards?new=1', label: 'New standard', hint: 'Add a file to standards/', icon: <Description fontSize="small" /> },
  { to: '/config?file=skills%2Fcreate-app%2FSKILL.md', label: 'Edit create-app skill', hint: 'Change what new apps contain', icon: <Settings fontSize="small" /> },
];

const iconButtonSx = { border: 1, borderColor: 'divider', borderRadius: 1 };

function useRunningJobs(enabled: boolean): number {
  const [running, setRunning] = useState(0);
  useEffect(() => {
    if (!enabled) return;
    const load = () => void api<JobDetail[]>('/jobs').then((jobs) => setRunning(jobs.filter((job) => job.status === 'running').length)).catch(() => undefined);
    load();
    const timer = setInterval(load, 10_000);
    return () => clearInterval(timer);
  }, [enabled]);
  return running;
}

type Props = Readonly<{ user: PublicUser; mode: ThemeMode; onToggleMode: () => void; sidebarMode: SidebarMode; onCycleSidebar: () => void }>;

export function TopBar({ user, mode, onToggleMode, sidebarMode, onCycleSidebar }: Props) {
  const location = useLocation();
  const navigate = useNavigate();
  const { signOut } = useAuth();
  const admin = useIsAdmin();
  const running = useRunningJobs(admin);
  const [createAnchor, setCreateAnchor] = useState<HTMLElement | null>(null);
  const [userAnchor, setUserAnchor] = useState<HTMLElement | null>(null);
  const page = navFor(admin, useIsOnlyPartner()).find((item) => isActive(location.pathname, item.to))?.label ?? 'Super-admin';
  const sidebarToggle = NEXT_MODE[sidebarMode];

  const go = (to: string) => {
    setCreateAnchor(null);
    setUserAnchor(null);
    void navigate(to);
  };

  return (
    <Box component="header" sx={{ display: 'flex', alignItems: 'center', gap: { xs: 1, sm: 1.5 }, position: 'sticky', top: 0, zIndex: 1, bgcolor: 'background.default', px: { xs: 2, sm: 3, md: 4 }, height: 64, borderBottom: 1, borderColor: 'divider' }}>
      <Tooltip title={sidebarToggle.label}>
        <IconButton onClick={onCycleSidebar} aria-label={sidebarToggle.label} sx={iconButtonSx}>{sidebarToggle.icon}</IconButton>
      </Tooltip>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexGrow: 1, minWidth: 0 }} aria-label="Breadcrumb">
        <HomeOutlined fontSize="small" color="action" />
        <Typography variant="body2" color="text.secondary" sx={{ display: { xs: 'none', sm: 'block' } }}>Super-admin /</Typography>
        <Typography variant="body2" sx={{ fontWeight: 600 }} noWrap>{page}</Typography>
      </Stack>

      {admin && (
        <Button
          variant="contained" endIcon={<ArrowDropDown />} onClick={(event) => setCreateAnchor(event.currentTarget)} aria-haspopup="menu" aria-expanded={createAnchor !== null} aria-label="Create"
          sx={{ minWidth: 0, flexShrink: 0, '& .MuiButton-endIcon': { ml: { xs: 0, sm: 0.5 } } }}
        >
          <AddCircleOutline fontSize="small" sx={{ mr: { xs: 0, sm: 0.75 } }} />
          <Box component="span" sx={{ display: { xs: 'none', sm: 'inline' } }}>Create</Box>
        </Button>
      )}
      <MuiMenu anchorEl={createAnchor} open={createAnchor !== null} onClose={() => setCreateAnchor(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }} transformOrigin={{ vertical: 'top', horizontal: 'right' }}>
        {CREATE_ITEMS.map((item) => (
          <MenuItem key={item.to} onClick={() => go(item.to)}>
            <ListItemIcon>{item.icon}</ListItemIcon>
            <ListItemText primary={item.label} secondary={item.hint} />
          </MenuItem>
        ))}
      </MuiMenu>

      <Tooltip title={mode === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}>
        <IconButton onClick={onToggleMode} aria-label="Toggle theme" sx={iconButtonSx}>{mode === 'dark' ? <LightMode fontSize="small" /> : <DarkMode fontSize="small" />}</IconButton>
      </Tooltip>
      {admin && <Tooltip title={running ? `${running} create-app run(s) in progress` : 'No runs in progress'}>
        <IconButton onClick={() => go('/projects')} aria-label="Runs in progress" sx={{ ...iconButtonSx, display: { xs: 'none', sm: 'inline-flex' } }}>
          <Badge color="primary" variant="dot" invisible={running === 0}><NotificationsNone fontSize="small" /></Badge>
        </IconButton>
      </Tooltip>}
      <ButtonBase
        onClick={(event) => setUserAnchor(event.currentTarget)} aria-label="Account menu" aria-haspopup="menu" aria-expanded={userAnchor !== null}
        sx={{ border: 1, borderColor: 'divider', borderRadius: 1, px: 0.75, py: 0.5, minHeight: 44, gap: 1.25, textAlign: 'left', flexShrink: 0 }}
      >
        <UserAvatar user={user} size={30} />
        <Box sx={{ pr: 0.5, display: { xs: 'none', md: 'block' } }}>
          <Typography variant="body2" sx={{ fontWeight: 600, lineHeight: 1.25, fontSize: 14 }}>{user.name}</Typography>
          <Typography variant="caption" color="text.secondary" sx={{ lineHeight: 1.25, display: 'block', fontSize: 13 }}>{user.email}</Typography>
        </Box>
      </ButtonBase>
      <MuiMenu anchorEl={userAnchor} open={userAnchor !== null} onClose={() => setUserAnchor(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }} transformOrigin={{ vertical: 'top', horizontal: 'right' }}>
        <MenuItem onClick={() => go('/profile')}><ListItemIcon><Person fontSize="small" /></ListItemIcon>Profile</MenuItem>
        {admin && <MenuItem onClick={() => go('/config?tab=settings')}><ListItemIcon><Settings fontSize="small" /></ListItemIcon>Portal settings</MenuItem>}
        <Divider />
        <MenuItem onClick={() => { setUserAnchor(null); void signOut(); }}><ListItemIcon><Logout fontSize="small" /></ListItemIcon>Sign out</MenuItem>
      </MuiMenu>
    </Box>
  );
}
