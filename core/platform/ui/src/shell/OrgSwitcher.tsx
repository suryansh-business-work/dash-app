import Check from '@mui/icons-material/Check';
import ExpandMore from '@mui/icons-material/ExpandMore';
import Search from '@mui/icons-material/Search';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import InputAdornment from '@mui/material/InputAdornment';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemIcon from '@mui/material/ListItemIcon';
import ListItemText from '@mui/material/ListItemText';
import Popover from '@mui/material/Popover';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useId, useState, type ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { msg, t } from '../i18n/texts.ts';
import { sectionPath } from '../context.ts';
import type { SessionOrg } from '../types.ts';
import { OrgAvatar } from './OrgAvatar.tsx';

const ROLE: Readonly<Record<SessionOrg['role'], string>> = { owner: msg('owner'), admin: msg('admin'), manager: msg('manager'), member: msg('member') };

/** Organizations whose name or slug contains the search text. */
export function filterOrgs(orgs: readonly SessionOrg[], search: string): SessionOrg[] {
  const needle = search.trim().toLowerCase();
  if (!needle) return [...orgs];
  return orgs.filter((org) => org.name.toLowerCase().includes(needle) || org.slug.toLowerCase().includes(needle));
}

type PickerProps = Readonly<{ orgs: readonly SessionOrg[]; current: string | null; onPick: (org: SessionOrg) => void }>;

/** Search box and list of organizations. */
export function OrgPicker({ orgs, current, onPick }: PickerProps) {
  const [search, setSearch] = useState('');
  const shown = filterOrgs(orgs, search);
  return (
    <Box sx={{ width: 280, maxWidth: 'calc(100vw - 32px)' }}>
      <Box sx={{ p: 1, borderBottom: 1, borderColor: 'divider' }}>
        <TextField
          autoFocus fullWidth placeholder={t('Search organizations')} value={search} onChange={(event) => setSearch(event.target.value)}
          slotProps={{ htmlInput: { 'aria-label': t('Search organizations') }, input: { startAdornment: <InputAdornment position="start"><Search fontSize="small" /></InputAdornment> } }}
        />
      </Box>
      <List sx={{ maxHeight: 320, overflowY: 'auto' }} aria-label={t('Organizations')}>
        {shown.map((org) => (
          <ListItem key={org.slug} disablePadding>
            <ListItemButton selected={org.slug === current} onClick={() => onPick(org)}>
              <ListItemIcon sx={{ minWidth: 36 }}><OrgAvatar org={org} size={24} /></ListItemIcon>
              <ListItemText primary={org.name} secondary={t(ROLE[org.role])} slotProps={{ primary: { noWrap: true } }} />
              {org.slug === current && <Check fontSize="small" color="primary" />}
            </ListItemButton>
          </ListItem>
        ))}
        {shown.length === 0 && <Typography variant="body2" color="text.secondary" sx={{ px: 2, py: 1 }}>{t('No organization matches.')}</Typography>}
      </List>
    </Box>
  );
}

type SwitcherProps = Readonly<{
  orgs: readonly SessionOrg[];
  current: SessionOrg | null;
  /** The section open now; the new organization opens on the same one. */
  section?: string;
  /** Trigger content; defaults to "Choose an organization". */
  children?: ReactNode;
}>;

/** A button that opens the organization picker; picking one opens the same section there. */
export function OrgSwitcher({ orgs, current, section, children }: SwitcherProps) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const navigate = useNavigate();
  const hint = useId();
  const pick = (org: SessionOrg) => {
    setAnchor(null);
    if (org.slug !== current?.slug) navigate(sectionPath(org.slug, section));
  };
  return (
    <>
      <Button
        color="inherit" onClick={(event) => setAnchor(event.currentTarget)} aria-describedby={children ? hint : undefined} aria-haspopup="dialog" aria-expanded={!!anchor}
        endIcon={<ExpandMore fontSize="small" />} sx={{ minWidth: 0, px: 0.75, fontWeight: 600, '& .MuiButton-endIcon': { ml: 0.25 } }}
      >
        {children ?? t('Choose an organization')}
      </Button>
      {children && <span id={hint} hidden>{t('Switch organization')}</span>}
      <Popover open={!!anchor} anchorEl={anchor} onClose={() => setAnchor(null)} slotProps={{ paper: { variant: 'outlined', role: 'dialog', 'aria-label': t('Switch organization') } }} anchorOrigin={{ vertical: 'bottom', horizontal: 'left' }}>
        <OrgPicker orgs={orgs} current={current?.slug ?? null} onPick={pick} />
      </Popover>
    </>
  );
}
