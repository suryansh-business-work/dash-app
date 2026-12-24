/** Small pieces the MCP portal's pages share. */
import { Empty, formatDateTime, Loading, msg, Problem, StatusChip, t, type Tone } from '@dashapp/platform-ui';
import ContentCopy from '@mui/icons-material/ContentCopyOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormGroup from '@mui/material/FormGroup';
import FormHelperText from '@mui/material/FormHelperText';
import FormLabel from '@mui/material/FormLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Connection, Share, Tool } from './api.ts';

/** A text to copy: an address, a command or a file, with a Copy button that says whether it worked. */
export function CopyText({ label, text }: Readonly<{ label: string; text: string }>) {
  const [state, setState] = useState<'' | 'copied' | 'failed'>('');
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setState('copied');
    } catch {
      setState('failed');
    }
  };
  return (
    <Box sx={{ minWidth: 0 }}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
        <Box component="pre" aria-label={label} tabIndex={0} sx={{ m: 0, px: 1.25, py: 0.75, borderRadius: 1, bgcolor: 'action.hover', fontSize: 13, flexGrow: 1, minWidth: 0, overflowX: 'auto', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>
          {text}
        </Box>
        <Button size="small" color="inherit" startIcon={<ContentCopy fontSize="small" />} aria-label={t('Copy {{what}}', { what: label })} onClick={() => void copy()}>{t('Copy')}</Button>
      </Stack>
      {state === 'copied' && <Typography role="status" variant="caption" color="success.main" sx={{ fontWeight: 700 }}>{t('Copied.')}</Typography>}
      {state === 'failed' && <Typography role="status" variant="caption" color="error">{t('Could not copy. Select the text and copy it yourself.')}</Typography>}
    </Box>
  );
}

/** Ticks for the portals a person, token or rule may use. */
export function PortalTicks({ legend, portals, value, onChange, error, disabled }: Readonly<{
  legend: string; portals: ReadonlyArray<{ id: string; name: string; problem?: string | null }>; value: readonly string[]; onChange: (next: string[]) => void; error?: string; disabled?: boolean;
}>) {
  return (
    <Box component="fieldset" sx={{ border: 0, p: 0, m: 0 }}>
      <FormLabel component="legend">{legend}</FormLabel>
      <FormGroup row>
        {portals.map((p) => (
          <FormControlLabel
            key={p.id} label={p.name} disabled={disabled || Boolean(p.problem)}
            control={<Checkbox size="small" checked={value.includes(p.id)} onChange={(_, on) => onChange(on ? [...value, p.id] : value.filter((id) => id !== p.id))} />}
          />
        ))}
      </FormGroup>
      {error && <FormHelperText error>{error}</FormHelperText>}
    </Box>
  );
}

const STATUS: Record<Connection['status'], [string, Tone]> = { active: [msg('Active'), 'good'], expired: [msg('Expired'), 'warn'], revoked: [msg('Removed'), 'neutral'] };
export function ConnectionStatus({ status }: Readonly<{ status: Connection['status'] }>) {
  const [label, tone] = STATUS[status];
  return <StatusChip label={t(label)} tone={tone} />;
}

const SHARE_STATUS: Record<Share['status'], [string, Tone]> = {
  waiting: [msg('Waiting for an answer'), 'info'], active: [msg('Working'), 'good'], declined: [msg('Not allowed'), 'neutral'], expired: [msg('Over'), 'warn'], revoked: [msg('Stopped'), 'neutral'],
};
export function ShareStatus({ status }: Readonly<{ status: Share['status'] }>) {
  const [label, tone] = SHARE_STATUS[status];
  return <StatusChip label={t(label)} tone={tone} />;
}

export function AccessChip({ access }: Readonly<{ access: Connection['access'] }>) {
  return access === 'write' ? <StatusChip label={t('Read and change')} tone="warn" /> : <StatusChip label={t('Read only')} tone="info" />;
}

const KIND: Record<Tool['kind'], [string, Tone]> = { read: [msg('Reads'), 'info'], write: [msg('Changes data'), 'warn'], confirm: [msg('Asks you first'), 'bad'] };
export function KindChip({ kind }: Readonly<{ kind: string | null }>) {
  const known = KIND[kind as Tool['kind']];
  return known ? <StatusChip label={t(known[0])} tone={known[1]} /> : null;
}

export const when = (at: string | null) => (at ? formatDateTime(at) : t('Never'));
/** "840 ms", "2.4 s". */
export const took = (ms: number) => (ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)} s`);

type Filters = Readonly<{
  q: string; onQ: (next: string) => void; status: string; onStatus: (next: string) => void; statuses: ReadonlyArray<readonly [string, string]>; width: number;
  /** Owners and admins may also look at the ones of everybody. */
  all: boolean; mine: boolean; onMine: (next: boolean) => void;
}>;

/** The search, the status and "only mine" over a list. */
export function ListFilters({ q, onQ, status, onStatus, statuses, width, all, mine, onMine }: Filters) {
  return (
    <Stack direction="row" sx={{ gap: 1.5, flexWrap: 'wrap', alignItems: 'center' }}>
      <TextField size="small" label={t('Search')} value={q} onChange={(e) => onQ(e.target.value)} placeholder={t('Name or person')} />
      <TextField select size="small" label={t('Status')} value={status} onChange={(e) => onStatus(e.target.value)} sx={{ minWidth: width }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
        {statuses.map(([value, label]) => <MenuItem key={value} value={value}>{t(label)}</MenuItem>)}
      </TextField>
      {all && <FormControlLabel control={<Switch checked={mine} onChange={(_, on) => onMine(on)} />} label={t('Only mine')} />}
    </Stack>
  );
}

/** What a list says while it loads, when it failed and when nothing is in it. */
export function ListState({ loading, loaded, error, reload, count, empty }: Readonly<{ loading: boolean; loaded: boolean; error: Error | null; reload: () => void; count: number; empty: string }>) {
  return (
    <>
      {loading && !loaded && <Loading />}
      {error && <Problem error={error} retry={reload} />}
      {loaded && count === 0 && <Empty>{empty}</Empty>}
    </>
  );
}
