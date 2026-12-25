/** Going from one partner to another, and between the partners' side and the portal, with one sign-in. */
import { t, useApi } from '@dashapp/platform-ui';
import HandshakeOutlined from '@mui/icons-material/HandshakeOutlined';
import SwapHorizOutlined from '@mui/icons-material/SwapHorizOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import ListSubheader from '@mui/material/ListSubheader';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Tooltip from '@mui/material/Tooltip';
import { useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import type { Seat, Seats } from './api.ts';

export const sideOf = (s: Pick<Seat, 'org' | 'partner'>) => `/partner/${encodeURIComponent(s.org)}/${encodeURIComponent(s.partner)}`;

/** Every place this person has, on each page of a partner. Nothing when this is the only one. */
export function Switcher({ here }: Readonly<{ here: string }>) {
  const { data } = useApi<Seats>('/api/partner');
  const [at, setAt] = useState<HTMLElement | null>(null);
  const tab = useSearchParams()[0].get('selectedtab');
  const { partners = [], member = [] } = data ?? {};
  if (partners.length + member.length < 2) return null;
  const close = () => setAt(null);
  return (
    <Box>
      <Button variant="outlined" color="inherit" startIcon={<SwapHorizOutlined />} aria-haspopup="menu" aria-expanded={Boolean(at)} onClick={(e) => setAt(e.currentTarget)}>{t('Switch')}</Button>
      <Menu anchorEl={at} open={Boolean(at)} onClose={close} slotProps={{ list: { 'aria-label': t('Switch') } }}>
        <ListSubheader role="presentation">{t('You work with')}</ListSubheader>
        {partners.map((s) => {
          const to = sideOf(s);
          return (
            <MenuItem key={to} component={Link} to={tab ? `${to}?selectedtab=${encodeURIComponent(tab)}` : to} selected={to === here} aria-current={to === here ? 'page' : undefined} onClick={close} sx={{ minHeight: 44, whiteSpace: 'normal' }}>
              {s.orgName} · {s.name}
            </MenuItem>
          );
        })}
        {member.length > 0 && <ListSubheader role="presentation">{t('You are a member of')}</ListSubheader>}
        {member.map((o) => <MenuItem key={o.slug} component="a" href={`/o/${encodeURIComponent(o.slug)}/dashboard`} sx={{ minHeight: 44, whiteSpace: 'normal' }}>{o.name}</MenuItem>)}
      </Menu>
    </Box>
  );
}

/** In the portal's header: the way to the partners' side, for a member who works for a partner too. */
export function ToPartners() {
  const { data } = useApi<Seats>('/api/partner');
  if (!data?.partners.length) return null;
  return <Tooltip title={t('Your partner pages')}><IconButton href="/partner" color="inherit" aria-label={t('Your partner pages')}><HandshakeOutlined /></IconButton></Tooltip>;
}
