import { formatMoney } from '@dashapp/platform-ui';
import MoreVertIcon from '@mui/icons-material/MoreVert';
import { Box, Button, Chip, CircularProgress, IconButton, Menu, MenuItem, Stack, Switch, Tooltip, Typography } from '@mui/material';
import { useState } from 'react';
import { ProviderIcon } from './ProviderIcon.tsx';
import type { Ability, Connection, Provider } from './types.ts';

/** What a row asks the page to do with its connection. */
export type RowAction =
  | 'test'
  | 'authorize'
  | 'send'
  | 'upload'
  | 'edit'
  | 'remove'
  | 'default'
  | 'on'
  | 'off'
  | 'log'
  | 'download'
  | 'receive'
  | 'diagnostics'
  | 'webhooks'
  | 'calls'
  | 'balance'
  | 'records'
  | 'templates'
  | 'slack'
  | 'number'
  | 'costs'
  | 'status'
  | 'models'
  | 'rates'
  | 'mail'
  | 'social'
  | 'pages'
  | 'revoke';

/** The menu's extra lines, each for providers that can do it. */
const EXTRAS: { action: RowAction; label: string; needs: Ability[] }[] = [
  { action: 'slack', label: 'Channels and permissions', needs: ['slack'] },
  { action: 'models', label: 'Models', needs: ['models'] },
  { action: 'rates', label: 'What a parcel costs', needs: ['rates'] },
  { action: 'number', label: 'Check the number', needs: ['number'] },
  { action: 'costs', label: 'What messages cost', needs: ['costs'] },
  { action: 'templates', label: 'Read templates now', needs: ['templates'] },
  { action: 'balance', label: 'Check credit', needs: ['balance'] },
  { action: 'records', label: 'Call records', needs: ['records'] },
  { action: 'mail', label: 'Read new mail now', needs: ['mail'] },
  { action: 'social', label: 'Read the account now', needs: ['social'] },
  { action: 'pages', label: 'Choose the Page', needs: ['pages'] },
  { action: 'status', label: 'Ask what was delivered', needs: ['status'] },
  { action: 'webhooks', label: 'Webhook log', needs: ['messages', 'reports', 'hooks'] },
];

/** The setting that has to be on before a line of the menu does something. */
const NEEDS_ON: Partial<Record<RowAction, string[]>> = { mail: ['read_mail'], social: ['read_social', 'direct_messages', 'read_mentions'] };
/** A LinkedIn member has no Page to choose. */
const hasPages = (c: Connection) => c.provider !== 'linkedin' || c.config.post_as === 'page';
const switchedOn = (c: Connection, action: RowAction) => (action !== 'pages' || hasPages(c)) && (!NEEDS_ON[action] || NEEDS_ON[action].some((k) => c.config[k]?.startsWith('yes')));

const STATUS: Record<Connection['status'], { label: string; color: 'success' | 'warning' | 'error' }> = {
  connected: { label: 'Connected', color: 'success' },
  'needs-authorization': { label: 'Needs authorization', color: 'warning' },
  error: { label: 'Error', color: 'error' },
};

/** Kinds of connection that only answer a test: nothing is sent through them from here. */
const TEST_ONLY = new Set<Provider['category']>(['maps', 'store', 'code', 'domains', 'analytics', 'search', 'verify', 'shipping', 'login', 'speech', 'stock', 'kyc', 'calendar', 'payments', 'data']);

/** The one thing a connection can do besides a test: send, ask or upload. Maps, stores, code, DNS, analytics, couriers, payment gateways and the services portals ask only test. */
export function primaryAction(provider: Provider): { action: RowAction; label: string } | null {
  if (provider.category === 'storage') return { action: 'upload', label: 'Upload' };
  if (provider.category === 'ai') return { action: 'send', label: 'Try a prompt' };
  return TEST_ONLY.has(provider.category) ? null : { action: 'send', label: 'Send test' };
}

/** The account a connection signed in as (email, page, channel), when the provider told us. */
function accountLabel(c: Connection): string | null {
  const a = c.account ?? {};
  const pick = ['email', 'page_name', 'username', 'name', 'channel_title'].map((k) => a[k]).find((v) => typeof v === 'string' && v);
  return (pick as string | undefined) ?? null;
}

/** "₹120.00", or the plain number for providers that count in credits. */
export const creditText = (b: { amount: number; currency: string }): string => (b.currency ? formatMoney(b.amount, b.currency) : `${b.amount} credits`);

/** What its provider posts to us. */
export function receives(p: Provider): string {
  if (p.category === 'payments') return 'Receive payment news';
  if (p.can?.includes('hooks')) return 'Receive comments and chats';
  return p.can?.includes('messages') ? 'Receive messages and reports' : 'Receive reports';
}

const count = (n: number, what: string) => `${n} ${what}${n === 1 ? '' : 's'}`;

/** Why a default is not what the portals use. */
function notInUse(c: Connection): string {
  if (!c.active) return 'Default, but switched off: nothing in this slot sends.';
  return 'Default, but not working: test it or fix its keys.';
}

export function ConnectionRow({ c, provider, canManage, busy, act }: Readonly<{ c: Connection; provider: Provider; canManage: boolean; busy: boolean; act: (action: RowAction) => void }>) {
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  const status = STATUS[c.status] ?? STATUS.error;
  const account = accountLabel(c);
  const needsAuth = provider.auth === 'oauth' && c.status !== 'connected';
  // Warm-up is switched on, but Google has not given the permission to change mail yet.
  const reauth = !needsAuth && !!c.warmup?.on && !c.warmup.granted;
  const primary = c.status === 'connected' ? primaryAction(provider) : null;
  const detail = c.statusMessage ?? c.lastTest?.message ?? null;
  const pick = (action: RowAction) => () => act(action);
  const can = (...what: Ability[]) => what.some((w) => provider.can?.includes(w));
  // Not the default, but the portals it is kept for send through it all the same.
  const kept = !c.inUse && c.active && c.status === 'connected' ? c.portals.length : 0;
  return (
    <Stack direction="row" sx={{ alignItems: 'center', gap: 1.25, px: 1.5, py: 1, color: c.active ? undefined : 'text.secondary', '& + &': { borderTop: 1, borderColor: 'divider' } }}>
      <ProviderIcon provider={provider} />
      <Box sx={{ flexGrow: 1, minWidth: 0 }}>
        <Stack direction="row" sx={{ alignItems: 'center', gap: 0.75, flexWrap: 'wrap' }}>
          <Typography variant="subtitle2" noWrap>
            {c.name}
          </Typography>
          {c.inUse ? (
            <Chip size="small" label="In use" color="success" />
          ) : (
            c.isDefault && (
              <Tooltip describeChild title={notInUse(c)}>
                <Chip size="small" label="Default" color="warning" variant="outlined" />
              </Tooltip>
            )
          )}
          {kept > 0 && <Chip size="small" label={`In use by ${count(kept, 'portal')}`} color="success" variant="outlined" />}
          {c.balance?.low && <Chip size="small" label="Low credit" color="warning" />}
          {c.status !== 'connected' && <Chip size="small" label={status.label} color={status.color} variant="outlined" />}
          {!c.active && <Chip size="small" label="Off" variant="outlined" />}
          {reauth && (
            <Tooltip describeChild title="Email warm-up is on, but Google has not given the permission to change mail. Press Authorize and agree to it.">
              <Chip size="small" label="Warm-up: authorize again" color="warning" variant="outlined" />
            </Tooltip>
          )}
          {c.warmup?.on && c.warmup.granted && <Chip size="small" label="Warm-up ready" color="success" variant="outlined" />}
        </Stack>
        <Typography variant="body2" color="text.secondary" noWrap title={detail ?? undefined}>
          {provider.name}
          {account && ` · ${account}`}
          {c.portals.length > 0 ? ` · ${count(c.portals.length, 'portal')}` : ' · every portal'}
          {c.templates && ` · ${count(c.templates.count, 'template')}`}
          {c.mail && (c.mail.error ? ' · inbox not read' : ' · inbox read every 2 minutes')}
          {c.social && (c.social.error ? ` · not fully read: ${c.social.error}` : ' · read by itself')}
          {c.balance && ` · ${creditText(c.balance)} left`}
          {detail && c.status !== 'connected' && ` · ${detail}`}
        </Typography>
        {c.notes && (
          <Typography variant="caption" color="text.secondary" noWrap sx={{ display: 'block' }} title={c.notes}>
            {c.notes}
          </Typography>
        )}
      </Box>
      {busy && <CircularProgress size={16} />}
      {canManage && (
        <Stack direction="row" sx={{ gap: 0.5, flexShrink: 0, alignItems: 'center' }}>
          <Tooltip title={c.active ? 'On: it can send. Turn off to stop it without removing it.' : 'Off: nothing sends through it.'}>
            <Switch size="small" checked={c.active} onChange={(e) => act(e.target.checked ? 'on' : 'off')} disabled={busy} slotProps={{ input: { 'aria-label': `${c.name} switched on` } }} />
          </Tooltip>
          {!c.isDefault && (
            <Button size="small" onClick={pick('default')} disabled={busy} sx={{ display: { xs: 'none', md: 'inline-flex' } }}>
              Make default
            </Button>
          )}
          {needsAuth || reauth ? (
            <Button size="small" variant="contained" onClick={pick('authorize')} disabled={busy}>
              Authorize
            </Button>
          ) : (
            <Button size="small" variant="outlined" onClick={pick('test')} disabled={busy}>
              Test
            </Button>
          )}
          {primary && (
            <Button size="small" onClick={pick(primary.action)} disabled={busy} sx={{ display: { xs: 'none', sm: 'inline-flex' } }}>
              {primary.label}
            </Button>
          )}
          <IconButton size="small" aria-label={`More for ${c.name}`} onClick={(e) => setMenu(e.currentTarget)}>
            <MoreVertIcon fontSize="small" />
          </IconButton>
          <Menu anchorEl={menu} open={!!menu} onClose={() => setMenu(null)} onClick={() => setMenu(null)}>
            <MenuItem onClick={pick('edit')}>Edit</MenuItem>
            {!c.isDefault && <MenuItem onClick={pick('default')}>Make default</MenuItem>}
            {primary && <MenuItem onClick={pick(primary.action)}>{primary.label}</MenuItem>}
            {can('messages', 'reports', 'hooks') && <MenuItem onClick={pick('receive')}>{receives(provider)}</MenuItem>}
            {EXTRAS.filter((e) => can(...e.needs) && switchedOn(c, e.action)).map((e) => (
              <MenuItem key={e.action} onClick={pick(e.action)}>
                {e.label}
              </MenuItem>
            ))}
            {provider.auth === 'oauth' && !needsAuth && <MenuItem onClick={pick('authorize')}>Authorize again</MenuItem>}
            {c.warmup?.granted && <MenuItem onClick={pick('revoke')}>Revoke Google access</MenuItem>}
            <MenuItem onClick={pick('diagnostics')}>Diagnostics</MenuItem>
            <MenuItem onClick={pick('log')}>Test log</MenuItem>
            <MenuItem onClick={pick('calls')}>Provider calls</MenuItem>
            <MenuItem onClick={pick('download')}>Download</MenuItem>
            <MenuItem onClick={pick('remove')} sx={{ color: 'error.main' }}>
              Remove
            </MenuItem>
          </Menu>
        </Stack>
      )}
    </Stack>
  );
}
