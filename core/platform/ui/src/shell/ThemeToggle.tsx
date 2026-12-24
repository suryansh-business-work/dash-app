import Check from '@mui/icons-material/Check';
import DensitySmall from '@mui/icons-material/DensitySmall';
import DarkMode from '@mui/icons-material/DarkModeOutlined';
import LightMode from '@mui/icons-material/LightModeOutlined';
import SystemMode from '@mui/icons-material/SettingsBrightnessOutlined';
import Box from '@mui/material/Box';
import Divider from '@mui/material/Divider';
import IconButton from '@mui/material/IconButton';
import ListItemIcon from '@mui/material/ListItemIcon';
import ListItemText from '@mui/material/ListItemText';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Tooltip from '@mui/material/Tooltip';
import { useState, type ReactNode } from 'react';
import { COLOR_THEMES, themePalette, type ColorTheme } from '../brand/colorThemes.ts';
import { msg, t } from '../i18n/texts.ts';
import { useColorMode, type ColorChoice } from '../colorMode.tsx';
import { tokens } from '../theme.ts';

const CHOICES: ReadonlyArray<{ value: ColorChoice; label: string; Icon: typeof LightMode }> = [
  { value: 'system', label: msg('System'), Icon: SystemMode },
  { value: 'light', label: msg('Light'), Icon: LightMode },
  { value: 'dark', label: msg('Dark'), Icon: DarkMode },
];

const MODES = { light: msg('light'), dark: msg('dark') } as const;

/** The colour of a theme, beside its name. */
function Swatch({ color }: Readonly<{ color: string }>) {
  return <Box aria-hidden sx={{ width: 20, height: 20, borderRadius: '50%', bgcolor: color, border: `1px solid ${tokens.borderStrong}`, forcedColorAdjust: 'none' }} />;
}

/** Choices of which one is taken. */
function Choices({ label, children }: Readonly<{ label: string; children: ReactNode }>) {
  return <Box component="li" role="group" aria-label={label} sx={{ listStyle: 'none' }}>{children}</Box>;
}

function Choice({ icon, text, checked, onChoose }: Readonly<{ icon: ReactNode; text: string; checked: boolean; onChoose: () => void }>) {
  return (
    <MenuItem component="div" role="menuitemradio" aria-checked={checked} selected={checked} onClick={onChoose}>
      <ListItemIcon>{icon}</ListItemIcon>
      <ListItemText>{text}</ListItemText>
      {checked && <Check fontSize="small" sx={{ ml: 1.5 }} aria-hidden />}
    </MenuItem>
  );
}

/**
 * Header button: System, Light or Dark, the colour theme (with the organization's own colours where it has any), and
 * Compact for smaller spacing. Shows the mode in use.
 */
export function ThemeToggle() {
  const { choice, mode, setChoice, density, setDensity, colorTheme, setColorTheme, brandAccent } = useColorMode();
  const colors = colorTheme ?? (brandAccent ? null : 'dash');
  const chooseColors = (next: ColorTheme | null) => { setColorTheme(next); setAnchor(null); };
  const compact = density === 'compact';
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const current = CHOICES.find((c) => c.value === choice)!;
  const Icon = mode === 'dark' ? DarkMode : LightMode;
  const label = choice === 'system' ? t('Theme: System ({{mode}})', { mode: t(MODES[mode]) }) : t('Theme: {{choice}}', { choice: t(current.label) });
  return (
    <>
      <Tooltip title={label}>
        <IconButton aria-label={label} aria-haspopup="menu" aria-expanded={!!anchor} onClick={(event) => setAnchor(event.currentTarget)}>
          <Icon fontSize="small" />
        </IconButton>
      </Tooltip>
      <Menu anchorEl={anchor} open={!!anchor} onClose={() => setAnchor(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }} transformOrigin={{ vertical: 'top', horizontal: 'right' }}>
        <Choices label={t('Light or dark')}>
          {CHOICES.map(({ value, label: text, Icon: ChoiceIcon }) => (
            <Choice key={value} icon={<ChoiceIcon fontSize="small" />} text={t(text)} checked={choice === value} onChoose={() => { setChoice(value); setAnchor(null); }} />
          ))}
        </Choices>
        <Divider />
        <Choices label={t('Colours')}>
          {brandAccent && <Choice icon={<Swatch color={brandAccent} />} text={t('Brand colours')} checked={!colors} onChoose={() => chooseColors(null)} />}
          {COLOR_THEMES.map(({ value, label: text }) => (
            <Choice key={value} icon={<Swatch color={themePalette(value, mode).accent} />} text={t(text)} checked={colors === value} onChoose={() => chooseColors(value)} />
          ))}
        </Choices>
        <Divider />
        <MenuItem role="menuitemcheckbox" aria-checked={compact} selected={compact} onClick={() => { setDensity(compact ? 'comfortable' : 'compact'); setAnchor(null); }}>
          <ListItemIcon><DensitySmall fontSize="small" /></ListItemIcon>
          <ListItemText>{t('Compact')}</ListItemText>
          {compact && <Check fontSize="small" sx={{ ml: 1.5 }} aria-hidden />}
        </MenuItem>
      </Menu>
    </>
  );
}
