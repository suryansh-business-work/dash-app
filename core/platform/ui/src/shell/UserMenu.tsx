import AdminPanelSettings from '@mui/icons-material/AdminPanelSettingsOutlined';
import AccountCircle from '@mui/icons-material/AccountCircleOutlined';
import Logout from '@mui/icons-material/Logout';
import ManageAccounts from '@mui/icons-material/ManageAccountsOutlined';
import Settings from '@mui/icons-material/SettingsOutlined';
import Tour from '@mui/icons-material/TourOutlined';
import Translate from '@mui/icons-material/Translate';
import Avatar from '@mui/material/Avatar';
import Box from '@mui/material/Box';
import Divider from '@mui/material/Divider';
import IconButton from '@mui/material/IconButton';
import ListItemIcon from '@mui/material/ListItemIcon';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { t } from '../i18n/texts.ts';
import { canManage } from '../context.ts';
import { initials } from '../format.ts';
import { tokens } from '../theme.ts';
import { playTour } from '../tours/tours.ts';
import type { Session, SessionOrg, Tour as GuidedTour } from '../types.ts';
import { AccessDrawer } from './AccessDrawer.tsx';
import { LanguageMenu } from './LanguageMenu.tsx';
import { SettingsDrawer } from './SettingsDrawer.tsx';

type Props = Readonly<{ session: Session; org?: SessionOrg | null; tours?: readonly GuidedTour[] }>;

/**
 * Who is signed in, their profile (name, photo, password and devices, kept by DashApp itself), their settings (theme and spacing), the language of the screens (where `org` offers more than one), who may do what for the owners and
 * admins of `org`, the tours to take again, a link to the super-admin for platform admins, and sign out.
 */
export function UserMenu({ session, org = null, tours = [] }: Props) {
  const [access, setAccess] = useState(false);
  const [settings, setSettings] = useState(false);
  const [languagesAt, setLanguagesAt] = useState<HTMLElement | null>(null);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const { user } = session;
  const name = user.name || user.email;
  const languages = org?.i18n && org.i18n.languages.length > 1 ? org.i18n : null;
  const language = languages?.languages.find((l) => l.code === languages.locale)?.nativeName;
  return (
    <>
      <IconButton aria-label={`${initials(name)}, ${t('Account: {{name}}', { name })}`} aria-haspopup="menu" onClick={(event) => setAnchor(event.currentTarget)}>
        <Avatar sx={{ width: 32, height: 32, fontSize: 13, fontWeight: 700, bgcolor: tokens.button, color: tokens.onButton }}>{initials(name)}</Avatar>
      </IconButton>
      <Menu anchorEl={anchor} open={!!anchor} onClose={() => setAnchor(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }} transformOrigin={{ vertical: 'top', horizontal: 'right' }}>
        <Box sx={{ px: 2, py: 0.75, maxWidth: 260 }}>
          <Typography variant="body2" sx={{ fontWeight: 600 }} noWrap>{name}</Typography>
          <Typography variant="caption" component="p" noWrap>{user.email}</Typography>
        </Box>
        <Divider />
        <MenuItem component="a" href={`${session.superadmin.url.replace(/\/$/, '')}/profile`}>
          <ListItemIcon><AccountCircle fontSize="small" /></ListItemIcon>
          {t('Your profile')}
        </MenuItem>
        <MenuItem onClick={() => { setAnchor(null); setSettings(true); }}>
          <ListItemIcon><Settings fontSize="small" /></ListItemIcon>
          {t('Settings')}
        </MenuItem>
        {user.admin && (
          <MenuItem component="a" href={session.superadmin.url}>
            <ListItemIcon><AdminPanelSettings fontSize="small" /></ListItemIcon>
            {session.superadmin.name || t('Super-admin')}
          </MenuItem>
        )}
        {languages && (
          <MenuItem aria-haspopup="menu" onClick={() => { setLanguagesAt(anchor); setAnchor(null); }}>
            <ListItemIcon><Translate fontSize="small" /></ListItemIcon>
            {t('Language: {{name}}', { name: language ?? languages.locale })}
          </MenuItem>
        )}
        {org && canManage(session, org) && (
          <MenuItem onClick={() => { setAnchor(null); setAccess(true); }}>
            <ListItemIcon><ManageAccounts fontSize="small" /></ListItemIcon>
            {t('Who may do what')}
          </MenuItem>
        )}
        {tours.map((tour) => (
          <MenuItem key={tour.id} onClick={() => { setAnchor(null); playTour(tour.id); }}>
            <ListItemIcon><Tour fontSize="small" /></ListItemIcon>
            {t('Tour: {{name}}', { name: tour.title })}
          </MenuItem>
        ))}
        <MenuItem component="a" href={session.logout}>
          <ListItemIcon><Logout fontSize="small" /></ListItemIcon>
          {t('Sign out')}
        </MenuItem>
      </Menu>
      <SettingsDrawer open={settings} onClose={() => setSettings(false)} brand={org?.brand} />
      {access && <AccessDrawer onClose={() => setAccess(false)} />}
      {languages && <LanguageMenu org={org!} anchorEl={languagesAt} onClose={() => setLanguagesAt(null)} />}
    </>
  );
}
