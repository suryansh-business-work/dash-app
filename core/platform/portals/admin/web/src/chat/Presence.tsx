/** How people show to each other: a coloured dot with its word for who reads the screen by ear, and choosing one's own. */
import { errorMessage, hiddenText, msg, notifyError, request, t, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import type { ReactNode } from 'react';
import { chatApi, type Presence } from './api.ts';

const SAID: Record<Presence, string> = { available: msg('Available'), busy: msg('Busy'), away: msg('Away'), offline: msg('Not here') };
const COLOR: Record<Presence, string> = { available: 'success.main', busy: 'error.main', away: 'warning.main', offline: 'transparent' };

export function PresenceDot({ status }: Readonly<{ status: Presence }>) {
  return (
    <>
      <Box component="span" aria-hidden sx={{ display: 'inline-block', width: 10, height: 10, flexShrink: 0, borderRadius: '50%', bgcolor: COLOR[status], border: 2, borderColor: status === 'offline' ? 'text.disabled' : COLOR[status] }} />
      <Box component="span" sx={hiddenText}>{t(SAID[status])}</Box>
    </>
  );
}

/** A name with its dot. */
export function WithDot({ status, children }: Readonly<{ status: Presence; children: ReactNode }>) {
  return <Stack component="span" direction="row" sx={{ alignItems: 'center', gap: 0.75 }}><PresenceDot status={status} /> <span>{children}</span></Stack>;
}

/** One's own status. */
export function StatusMenu({ status, onChanged }: Readonly<{ status: Presence; onChanged: () => void }>) {
  const { org } = usePortal();
  const choose = async (next: string) => {
    await request(chatApi(org.slug, '/status'), { method: 'PUT', body: { status: next } }).catch((e: unknown) => notifyError(errorMessage(e)));
    onChanged();
  };
  return (
    <TextField select size="small" label={t('My status')} value={status} onChange={(e) => void choose(e.target.value)}>
      {(Object.keys(SAID) as Presence[]).map((s) => (
        <MenuItem key={s} value={s}><WithDot status={s}>{s === 'offline' ? t('Appear offline') : t(SAID[s])}</WithDot></MenuItem>
      ))}
    </TextField>
  );
}
