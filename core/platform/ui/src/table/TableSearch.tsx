import AutoAwesome from '@mui/icons-material/AutoAwesome';
import Search from '@mui/icons-material/Search';
import Tune from '@mui/icons-material/Tune';
import FormControlLabel from '@mui/material/FormControlLabel';
import IconButton from '@mui/material/IconButton';
import InputAdornment from '@mui/material/InputAdornment';
import MenuItem from '@mui/material/MenuItem';
import Popover from '@mui/material/Popover';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { t } from '../i18n/texts.ts';
import { SEARCH_WAITS, type SearchMode, type TableSearchSettings } from './search.ts';

type Props = Readonly<{
  value: string;
  placeholder: string;
  settings: TableSearchSettings;
  /** The AI search can be offered (the table is in an organization). */
  aiAvailable: boolean;
  busy: boolean;
  onChange: (value: string) => void;
  onSubmit: () => void;
  onSettings: (settings: TableSearchSettings) => void;
}>;

/** The search box of a table with its settings: wait time, search as you type or on Enter, and AI search. */
export function TableSearch({ value, placeholder, settings, aiAvailable, busy, onChange, onSubmit, onSettings }: Props) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const instant = settings.mode === 'typing' && !settings.ai;
  const Icon = settings.ai ? AutoAwesome : Search;
  const start = instant
    ? <Search fontSize="small" />
    : <IconButton size="small" edge="start" aria-label={settings.ai ? t('Search with AI') : t('Search now')} disabled={busy} onClick={onSubmit}><Icon fontSize="small" /></IconButton>;
  return (
    <Stack direction="row" sx={{ flex: '8 1 220px', maxWidth: 400, alignItems: 'center', gap: 0.5 }}>
      <TextField
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); onSubmit(); } }}
        placeholder={settings.ai ? t('Describe the rows you want') : placeholder}
        slotProps={{ htmlInput: { 'aria-label': placeholder, type: 'search' }, input: { startAdornment: <InputAdornment position="start">{start}</InputAdornment> } }}
        sx={{ flex: 1 }}
      />
      <Tooltip title={t('Search settings')}>
        <IconButton aria-label={t('Search settings')} onClick={(e) => setAnchor(e.currentTarget)}><Tune fontSize="small" /></IconButton>
      </Tooltip>
      <Popover open={anchor !== null} anchorEl={anchor} onClose={() => setAnchor(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'left' }}>
        <Stack spacing={2} sx={{ p: 2, width: 300 }} role="group" aria-label={t('Search settings')}>
          <TextField
            select label={t('Search')} value={settings.mode} disabled={settings.ai}
            onChange={(e) => onSettings({ ...settings, mode: e.target.value as SearchMode })}
          >
            <MenuItem value="typing">{t('As I type')}</MenuItem>
            <MenuItem value="enter">{t('When I press Enter')}</MenuItem>
          </TextField>
          <TextField
            select label={t('Wait after the last key')} value={settings.wait} disabled={!instant}
            onChange={(e) => onSettings({ ...settings, wait: Number(e.target.value) })}
          >
            {SEARCH_WAITS.map((ms) => <MenuItem key={ms} value={ms}>{t('{{seconds}} s', { seconds: ms / 1000 })}</MenuItem>)}
          </TextField>
          {aiAvailable && (
            <Stack spacing={0.5}>
              <FormControlLabel control={<Switch checked={settings.ai} onChange={(e) => onSettings({ ...settings, ai: e.target.checked })} />} label={t('Search with AI')} />
              <Typography variant="caption" color="text.secondary">
                {t('Write what you want, like “won deals over 500 this month”, and press Enter: it becomes the table’s filters.')}
              </Typography>
            </Stack>
          )}
        </Stack>
      </Popover>
    </Stack>
  );
}
