import Apps from '@mui/icons-material/Apps';
import Search from '@mui/icons-material/Search';
import Box from '@mui/material/Box';
import IconButton from '@mui/material/IconButton';
import InputAdornment from '@mui/material/InputAdornment';
import Link from '@mui/material/Link';
import Popover from '@mui/material/Popover';
import TextField from '@mui/material/TextField';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { appTexts } from '../i18n/definition.ts';
import { t } from '../i18n/texts.ts';
import { titleCase } from '../format.ts';
import { tokens } from '../theme.ts';
import type { SessionApp, SessionOrg } from '../types.ts';
import { AppIcon } from './appIcon.tsx';

export type AppGroup = { group: string; apps: SessionApp[] };

/** Portals the user may open in this organization, grouped in the order the groups first appear. */
export function launcherGroups(apps: readonly SessionApp[], org: SessionOrg): AppGroup[] {
  const groups: AppGroup[] = [];
  for (const app of apps) {
    if (!org.portals.includes(app.id)) continue;
    const group = groups.find((g) => g.group === app.group);
    if (group) group.apps.push(app);
    else groups.push({ group: app.group, apps: [app] });
  }
  return groups;
}

export function appUrl(app: SessionApp, org: SessionOrg): string {
  return `${app.url.replace(/\/+$/, '')}/o/${encodeURIComponent(org.slug)}`;
}

/** From this many portals on, the launcher has a search box. */
const SEARCH_FROM = 9;

type Props = Readonly<{ apps: readonly SessionApp[]; org: SessionOrg; currentId: string }>;

/** Grid of the organization's portals as tiles with their icons; the current one is marked, and many can be searched. */
export function AppLauncher({ apps, org, currentId }: Props) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [query, setQuery] = useState('');
  const all = launcherGroups(apps, org);
  const count = all.reduce((n, g) => n + g.apps.length, 0);
  const needle = query.trim().toLowerCase();
  const groups = all
    .map((g) => ({ key: g.group, group: t(titleCase(g.group)), apps: g.apps.map(appTexts) }))
    .map((g) => ({ ...g, apps: g.apps.filter((a) => !needle || `${a.name} ${a.summary}`.toLowerCase().includes(needle)) }))
    .filter((g) => g.apps.length > 0);
  const close = () => {
    setAnchor(null);
    setQuery('');
  };
  return (
    <>
      <Tooltip title={t('Apps')}>
        <IconButton aria-label={t('Open apps')} aria-haspopup="dialog" onClick={(event) => setAnchor(event.currentTarget)}><Apps /></IconButton>
      </Tooltip>
      <Popover open={!!anchor} anchorEl={anchor} onClose={close} slotProps={{ paper: { variant: 'outlined', role: 'dialog', 'aria-label': t('Apps') } }} anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }} transformOrigin={{ vertical: 'top', horizontal: 'right' }}>
        <Box sx={{ width: 448, maxWidth: 'calc(100vw - 32px)', maxHeight: '75vh', display: 'flex', flexDirection: 'column' }}>
          {count >= SEARCH_FROM && (
            <Box sx={{ p: 2, pb: 1 }}>
              <TextField
                autoFocus fullWidth size="small" placeholder={t('Find an app')} value={query} onChange={(event) => setQuery(event.target.value)}
                slotProps={{ htmlInput: { 'aria-label': t('Find an app') }, input: { startAdornment: <InputAdornment position="start"><Search fontSize="small" /></InputAdornment> } }}
              />
            </Box>
          )}
          <Box component="nav" aria-label={t('Apps')} sx={{ overflowY: 'auto', p: 2, pt: count >= SEARCH_FROM ? 1 : 2 }}>
            {count === 0 && <Typography variant="body2" color="text.secondary">{t('No other apps in {{org}}.', { org: org.name })}</Typography>}
            {count > 0 && groups.length === 0 && <Typography variant="body2" color="text.secondary">{t('No app matches “{{query}}”.', { query: query.trim() })}</Typography>}
            {groups.map(({ key, group, apps: items }) => (
              <Box key={key} sx={{ '& + &': { mt: 2 } }}>
                <Typography variant="overline" component="h2" sx={{ color: 'text.secondary', lineHeight: 2, fontWeight: 600 }}>{group}</Typography>
                <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(96px, 1fr))', gap: 1 }}>
                  {items.map((app) => {
                    const current = app.id === currentId;
                    return (
                      <Link
                        key={app.id} href={appUrl(app, org)} underline="none" color="inherit" title={app.summary} aria-current={current ? 'page' : undefined}
                        sx={{
                          display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 1, px: 1, py: 1.5, minWidth: 0, minHeight: 96, borderRadius: '12px',
                          border: 1, borderColor: current ? 'primary.main' : 'transparent', bgcolor: current ? tokens.accentSoft : 'transparent',
                          color: current ? tokens.accentText : 'text.primary', transition: 'background-color 120ms, border-color 120ms',
                          '&:hover': { bgcolor: current ? tokens.accentSoft : 'action.hover', borderColor: current ? 'primary.main' : 'divider' },
                          '&:focus-visible': { outline: 2, outlineColor: 'primary.main', outlineOffset: 1 },
                        }}
                      >
                        <AppIcon id={app.id} size={40} />
                        <Box component="span" sx={{ fontSize: '0.8125rem', lineHeight: 1.3, fontWeight: 600, textAlign: 'center', maxWidth: '100%', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                          {app.name}
                        </Box>
                      </Link>
                    );
                  })}
                </Box>
              </Box>
            ))}
          </Box>
        </Box>
      </Popover>
    </>
  );
}
