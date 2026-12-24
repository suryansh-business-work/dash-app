import Box from '@mui/material/Box';
import FormControl from '@mui/material/FormControl';
import FormControlLabel from '@mui/material/FormControlLabel';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Typography from '@mui/material/Typography';
import { useId, type ReactNode } from 'react';
import { COLOR_THEMES, parseColorTheme, themePalette } from '../brand/colorThemes.ts';
import { brandPalette } from '../brand/palette.ts';
import { useColorMode, type ColorChoice } from '../colorMode.tsx';
import { msg, t } from '../i18n/texts.ts';
import { DetailDrawer } from '../layout/SideDrawer.tsx';
import { tokens, type Palette } from '../theme.ts';
import type { Brand } from '../types.ts';

const MODES: ReadonlyArray<{ value: ColorChoice; label: string }> = [
  { value: 'system', label: msg('Same as the device') },
  { value: 'light', label: msg('Light') },
  { value: 'dark', label: msg('Dark') },
];

/** The choice that leaves the colours to the organization. */
const BRAND = 'brand';

/** A small page in the colours of a look: its menu, a title, two lines and a button. */
function Preview({ colours: p }: Readonly<{ colours: Palette }>) {
  const bar = (color: string, width: string, height = 5) => <Box sx={{ bgcolor: color, width, height, borderRadius: 0.5 }} />;
  return (
    <Box aria-hidden sx={{ display: 'flex', height: 72, width: '100%', bgcolor: p.page, border: `1px solid ${p.border}`, borderRadius: 1, overflow: 'hidden' }}>
      <Stack sx={{ width: '26%', gap: '6px', p: '8px 6px', bgcolor: p.card, borderRight: `1px solid ${p.border}` }}>
        {bar(p.accent, '100%')}{bar(p.borderStrong, '80%')}{bar(p.borderStrong, '90%')}
      </Stack>
      <Stack sx={{ flexGrow: 1, gap: '6px', m: '8px', p: '8px', bgcolor: p.card, border: `1px solid ${p.border}`, borderRadius: 0.5 }}>
        {bar(p.text, '60%')}{bar(p.textMuted, '90%', 4)}
        <Stack direction="row" sx={{ gap: '4px', mt: 'auto' }}>{bar(p.button, '34%', 10)}{bar(p.accent, '18%', 10)}{bar(p.violet, '18%', 10)}</Stack>
      </Stack>
    </Box>
  );
}

function Group({ label, children }: Readonly<{ label: string; children: (labelId: string) => ReactNode }>) {
  const id = useId();
  return (
    <FormControl fullWidth>
      <Typography id={id} component="h3" variant="subtitle2" sx={{ mb: 1 }}>{label}</Typography>
      {children(id)}
    </FormControl>
  );
}

type Props = Readonly<{ open: boolean; onClose: () => void; brand?: Brand | null }>;

/** What a person sets for themselves, in every portal at once: the theme, light or dark, and the spacing. */
export function SettingsDrawer({ open, onClose, brand = null }: Props) {
  const { choice, mode, setChoice, density, setDensity, colorTheme, setColorTheme, brandAccent } = useColorMode();
  const themes = [
    // A brand with colours for the other mode only looks like DashApp in this one.
    ...(brandAccent ? [{ value: BRAND, label: msg('Brand colours'), colours: (brand && brandPalette(brand, mode)) ?? themePalette('dash', mode) }] : []),
    ...COLOR_THEMES.map(({ value, label }) => ({ value, label, colours: themePalette(value, mode) })),
  ];
  const chosen = colorTheme ?? (brandAccent ? BRAND : 'dash');
  return (
    <DetailDrawer open={open} onClose={onClose} title={t('Settings')} subtitle={t('Only for you, in every portal')}>
      <Stack spacing={3}>
        <Group label={t('Theme')}>
          {(labelId) => (
            <RadioGroup aria-labelledby={labelId} value={chosen} onChange={(_, next) => setColorTheme(parseColorTheme(next))} sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(140px, 1fr))', gap: 1.5 }}>
              {themes.map(({ value, label, colours }) => (
                <Box
                  key={value} component="label"
                  sx={{
                    display: 'block', p: 1, cursor: 'pointer', borderRadius: 1, border: 1, bgcolor: 'background.paper',
                    borderColor: chosen === value ? tokens.accent : 'divider', boxShadow: chosen === value ? `0 0 0 1px ${tokens.accent}` : 'none',
                    '&:hover': { borderColor: chosen === value ? tokens.accent : tokens.borderStrong },
                    '&:focus-within': { outline: `2px solid ${tokens.focus}`, outlineOffset: 2 },
                  }}
                >
                  <Preview colours={colours} />
                  <Box sx={{ display: 'flex', alignItems: 'center', mt: 0.5 }}>
                    <Radio value={value} size="small" sx={{ ml: -1 }} />
                    <Typography component="span" variant="body2" sx={{ fontWeight: chosen === value ? 600 : 500 }}>{t(label)}</Typography>
                  </Box>
                </Box>
              ))}
            </RadioGroup>
          )}
        </Group>
        <Group label={t('Light or dark')}>
          {(labelId) => (
            <RadioGroup row aria-labelledby={labelId} value={choice} onChange={(_, next) => setChoice(next as ColorChoice)}>
              {MODES.map(({ value, label }) => <FormControlLabel key={value} value={value} control={<Radio size="small" />} label={t(label)} />)}
            </RadioGroup>
          )}
        </Group>
        <Box>
          <FormControlLabel control={<Switch checked={density === 'compact'} onChange={(_, on) => setDensity(on ? 'compact' : 'comfortable')} />} label={t('Compact')} />
          <Typography variant="body2" color="text.secondary">{t('Less space between things, so more fits on the screen.')}</Typography>
        </Box>
      </Stack>
    </DetailDrawer>
  );
}
