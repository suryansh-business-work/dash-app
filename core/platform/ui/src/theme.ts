import { createTheme, type Theme } from '@mui/material/styles';
import { DialogArea } from './kit/ScrollBox.tsx';

export type Mode = 'light' | 'dark';
/** How much room controls, tables and cards get: comfortable unless the person chose Compact. */
export type Density = 'comfortable' | 'compact';

/** Concrete colours of one mode, from the dashapp.cloud website (core/dashapp/website/src/styles/base/_tokens.scss). */
export type Palette = {
  page: string; card: string; raised: string; sunken: string;
  text: string; textSecondary: string; textMuted: string;
  border: string; borderStrong: string;
  accent: string; accentText: string; accentSoft: string; onAccent: string;
  violet: string; violetSoft: string;
  button: string; buttonHover: string; onButton: string;
  error: string; success: string; warning: string; focus: string;
  hover: string; logoInk: string; logoMuted: string;
};

export const palettes: Readonly<Record<Mode, Palette>> = {
  light: {
    page: '#f6f5f8', card: '#ffffff', raised: '#efedf2', sunken: '#e8e6ec',
    text: '#121016', textSecondary: '#4f4a58', textMuted: '#6a6573',
    border: '#e1dee6', borderStrong: '#cbc7d2',
    accent: '#d10f49', accentText: '#b80c3f', accentSoft: 'rgb(209 15 73 / 0.08)', onAccent: '#ffffff',
    violet: '#4a1fb8', violetSoft: 'rgb(74 31 184 / 0.08)',
    button: '#121016', buttonHover: '#2a2630', onButton: '#ffffff',
    error: '#b42318', success: '#067647', warning: '#8a5a00', focus: '#4a1fb8',
    hover: 'rgb(18 16 22 / 0.04)', logoInk: '#141218', logoMuted: '#5d5866',
  },
  dark: {
    page: '#0d0c10', card: '#16141a', raised: '#1d1b22', sunken: '#09080b',
    text: '#f3f1f6', textSecondary: '#aaa5b3', textMuted: '#8a8594',
    border: '#28252e', borderStrong: '#3a3642',
    accent: '#ff4d7d', accentText: '#ff7d9f', accentSoft: 'rgb(255 77 125 / 0.14)', onAccent: '#16040b',
    violet: '#b49cff', violetSoft: 'rgb(180 156 255 / 0.14)',
    button: '#f3f1f6', buttonHover: '#d9d6de', onButton: '#0d0c10',
    error: '#ff8a80', success: '#6ce9a6', warning: '#ffcc66', focus: '#d9ccff',
    hover: 'rgb(255 255 255 / 0.05)', logoInk: '#f3f1f6', logoMuted: '#aaa5b3',
  },
};

// The palette a theme was made with, so `paletteOf` also answers for an organization's own colours.
declare module '@mui/material/styles' {
  interface Theme { dash?: Palette }
}

const kebab = (key: string) => key.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);

/** Phones, and tablets that are used with a finger. */
export const TOUCH = '@media (max-width: 599.95px), (pointer: coarse)';
/** The least height and width of what people tap most (buttons, menus), on touch screens. */
const TAP = 44;

/**
 * Spacing of the comfortable density: `spacing(1)` stays 8px, and the steps above it grow with the screen, so a card's
 * `p: 2` is 16px on a phone and 24px on a desktop.
 */
export function roomySpacing(factor: number | string): string {
  if (typeof factor === 'string') return factor;
  const size = Math.abs(factor);
  const small = size * 8;
  const large = size <= 1 ? small : small + Math.min(size - 1, 1) * 8;
  const value = small === large ? `${small}px` : `clamp(${small}px, calc(${small}px + (100vw - 600px) * ${((large - small) / 600).toFixed(4)}), ${large}px)`;
  return factor < 0 ? `calc(-1 * ${value})` : value;
}

/** What differs between the densities. */
const SIZES = {
  comfortable: {
    spacing: roomySpacing, size: 'medium', dense: false, fontSize: 14,
    button: 44, buttonSmall: 36, buttonPadding: '8px 18px', buttonPaddingSmall: '5px 12px', icon: 40, iconSmall: 36, toggle: 40, togglePadding: '3px 12px',
    menuItem: 40, navItem: 44, tab: 48, chip: 28,
    row: 52, cellPadding: '8px 16px', headSize: '0.8125rem', card: roomySpacing(2),
    body1: '1rem', body2: '0.9375rem', caption: '0.8125rem', label: '0.9375rem',
    h1: 'clamp(1.5rem, calc(1.25rem + 1vw), 1.75rem)', h2: '1.25rem', h3: '1.0625rem',
    dialogTitle: `${roomySpacing(2)} ${roomySpacing(2)} 12px`, dialogContent: `20px ${roomySpacing(2)}`, dialogActions: `16px ${roomySpacing(2)}`, dialogTitleSize: '1.25rem',
    header: '64px', headerPhone: '56px', nav: '264px', navIcons: '72px', section: roomySpacing(2.5), page: roomySpacing(2.5), alert: '6px 16px',
  },
  compact: {
    spacing: 8, size: 'small', dense: true, fontSize: 13,
    button: 30, buttonSmall: 28, buttonPadding: '4px 10px', buttonPaddingSmall: '3px 8px', icon: 30, iconSmall: 28, toggle: 28, togglePadding: '3px 7px',
    menuItem: 32, navItem: 32, tab: 40, chip: 24,
    row: 'auto', cellPadding: '6px 16px', headSize: '0.75rem', card: '12px',
    body1: '0.9375rem', body2: '0.8125rem', caption: '0.75rem', label: '0.8125rem',
    h1: '1.25rem', h2: '1.125rem', h3: '0.9375rem',
    dialogTitle: '12px 16px', dialogContent: '12px 16px', dialogActions: '8px 16px', dialogTitleSize: '1rem',
    header: '48px', headerPhone: '48px', nav: '220px', navIcons: '60px', section: '12px', page: '16px', alert: '0 16px',
  },
} as const;

/** `--dash-<token>` for every colour of a mode and the frame's sizes: CssBaseline puts the active set on `:root`. */
export function cssVariables(mode: Mode, density: Density = 'comfortable', palette: Palette = palettes[mode]): Record<string, string> {
  const { header, nav, navIcons, section, page } = SIZES[density];
  return {
    ...Object.fromEntries(Object.entries(palette).map(([k, v]) => [`--dash-${kebab(k)}`, v])),
    '--dash-header': header, '--dash-nav': nav, '--dash-nav-icons': navIcons, '--dash-section': section, '--dash-page-padding': page,
  };
}

type ColorTokens = { readonly [K in keyof Palette]: string };
type FrameTokens = { readonly header: string; readonly nav: string; readonly navIcons: string; readonly section: string; readonly pagePadding: string };

/**
 * Semantic tokens for `sx` and styles. Colours are CSS variables (`var(--dash-card)`), so one value follows the
 * active light or dark mode; never pass them to code that needs a concrete colour (Chart.js, canvas, MUI's
 * `alpha()`): use `paletteOf(theme)` there. The frame's sizes follow the density the same way: the header's
 * height, the menu's widths, the room between a page's sections and around the page.
 */
export const tokens: ColorTokens & FrameTokens & { radius: number; font: string; mono: string } = {
  ...(Object.fromEntries(Object.keys(palettes.light).map((k) => [k, `var(--dash-${kebab(k)})`])) as ColorTokens),
  header: 'var(--dash-header)', nav: 'var(--dash-nav)', navIcons: 'var(--dash-nav-icons)', section: 'var(--dash-section)', pagePadding: 'var(--dash-page-padding)',
  radius: 4,
  font: "'Inter Variable', 'Inter', system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif",
  mono: "ui-monospace, 'SFMono-Regular', 'Cascadia Mono', 'Segoe UI Mono', Menlo, Consolas, monospace",
};

/** `sx` of text that only screen readers get. */
export const hiddenText = { position: 'absolute', width: '1px', height: '1px', overflow: 'hidden', clip: 'rect(0 0 0 0)', whiteSpace: 'nowrap' } as const;

/** The concrete colours of the theme: the mode's, or the open organization's own. */
export function paletteOf(theme: Theme): Palette {
  return theme.dash ?? palettes[theme.palette.mode === 'dark' ? 'dark' : 'light'];
}

/**
 * The theme of one mode and density, with thin borders, 4px corners and no shadows. Components leave sizes to it:
 * a `size="small"` button is the smaller button of the density, and on touch screens every button, menu item and input
 * is at least 44px high in both densities. `p`: the colours, for an organization with its own (`brandPalette`).
 */
export function makeTheme(mode: Mode, density: Density = 'comfortable', p: Palette = palettes[mode]): Theme {
  const d = SIZES[density];
  const comfortable = density === 'comfortable';
  const dense = { defaultProps: { dense: d.dense } };
  const square = (size: number) => ({ minWidth: size, minHeight: size });
  const made = createTheme({
    palette: {
      mode, contrastThreshold: 4.5,
      primary: { main: p.accent, dark: p.accentText, contrastText: p.onAccent },
      secondary: { main: p.violet, contrastText: mode === 'dark' ? p.page : '#ffffff' },
      error: { main: p.error },
      success: { main: p.success },
      warning: { main: p.warning },
      text: { primary: p.text, secondary: p.textSecondary, disabled: p.textMuted },
      background: { default: p.page, paper: p.card },
      divider: p.border,
      action: { hover: p.hover, selected: p.accentSoft },
    },
    shape: { borderRadius: tokens.radius },
    spacing: d.spacing,
    typography: {
      fontFamily: tokens.font,
      fontSize: d.fontSize,
      h1: { fontSize: d.h1, fontWeight: 700, letterSpacing: '-0.01em', lineHeight: 1.25 },
      // Page titles of the portals that were written with these two.
      h4: { fontSize: d.h1, fontWeight: 700, letterSpacing: '-0.01em', lineHeight: 1.25 },
      h5: { fontSize: d.h1, fontWeight: 700, letterSpacing: '-0.01em', lineHeight: 1.25 },
      h2: { fontSize: d.h2, fontWeight: 700, letterSpacing: '-0.01em', lineHeight: 1.35 },
      h3: { fontSize: d.h3, fontWeight: 600, lineHeight: 1.4 },
      h6: { fontSize: d.h3, fontWeight: 600, lineHeight: 1.4 },
      body1: { fontSize: d.body1, lineHeight: 1.5 },
      body2: { fontSize: d.body2, lineHeight: 1.5 },
      subtitle2: { fontSize: d.body2, fontWeight: 600, lineHeight: 1.5 },
      button: { textTransform: 'none', fontWeight: 600, fontSize: d.label, lineHeight: 1.5 },
      caption: { color: p.textMuted, fontSize: d.caption, lineHeight: 1.5 },
      overline: { fontSize: d.caption, lineHeight: 1.6 },
    },
    components: {
      MuiCssBaseline: {
        styleOverrides: {
          ':root': { ...cssVariables(mode, density, p), '@media (max-width: 599.95px)': { '--dash-header': d.headerPhone } },
          html: { colorScheme: mode },
          body: { backgroundColor: p.page },
          '*': { scrollbarWidth: 'thin', scrollbarColor: `${p.borderStrong} transparent` },
          ':focus-visible': { outline: `2px solid ${p.focus}`, outlineOffset: 1 },
        },
      },
      MuiPaper: { defaultProps: { elevation: 0 }, styleOverrides: { root: { backgroundImage: 'none' } } },
      MuiCard: { defaultProps: { variant: 'outlined' }, styleOverrides: { root: { borderColor: p.border } } },
      MuiCardContent: { styleOverrides: { root: { padding: d.card, '&:last-child': { paddingBottom: d.card } } } },
      MuiPopover: { defaultProps: { slotProps: { paper: { variant: 'outlined' } } } },
      MuiMenu: { defaultProps: { slotProps: { paper: { variant: 'outlined' } } } },
      // MUI only pulses a focused button; a ring says where the keyboard is on every background.
      MuiButtonBase: { styleOverrides: { root: { '&:focus-visible, &.Mui-focusVisible': { outline: `2px solid ${p.focus}`, outlineOffset: 1 } } } },
      MuiButton: {
        defaultProps: { size: d.size, disableElevation: true },
        styleOverrides: {
          root: {
            minHeight: d.button, padding: d.buttonPadding, fontSize: d.label,
            variants: [
              { props: { size: 'small' }, style: { minHeight: d.buttonSmall, padding: d.buttonPaddingSmall, fontSize: comfortable ? '0.875rem' : d.label } },
              // Main actions are the website's near-black button; the accent stays for links and highlights.
              ...(['inherit', 'primary'] as const).flatMap((color) => [
                { props: { variant: 'contained' as const, color }, style: { backgroundColor: p.button, color: p.onButton, '&:hover': { backgroundColor: p.buttonHover } } },
                { props: { variant: 'outlined' as const, color }, style: { borderColor: p.borderStrong, color: p.text, '&:hover': { borderColor: p.text, backgroundColor: p.hover } } },
              ]),
              { props: { variant: 'text', color: 'primary' }, style: { color: p.accentText } },
              { props: () => true, style: { [TOUCH]: { minHeight: TAP } } },
            ],
          },
        },
      },
      MuiIconButton: {
        defaultProps: { size: d.size },
        styleOverrides: {
          root: {
            ...square(d.icon),
            variants: [
              { props: { size: 'small' }, style: square(d.iconSmall) },
              { props: () => true, style: { [TOUCH]: square(TAP) } },
            ],
          },
        },
      },
      MuiToggleButton: {
        defaultProps: { size: 'small' },
        styleOverrides: { root: { textTransform: 'none', padding: d.togglePadding, fontSize: d.label, color: p.textSecondary, ...square(d.toggle), [TOUCH]: square(TAP) } },
      },
      MuiTextField: { defaultProps: { size: 'small' } },
      MuiSelect: { defaultProps: { size: 'small' } },
      MuiFormControl: { defaultProps: { size: 'small' } },
      MuiFormHelperText: { styleOverrides: { root: { fontSize: d.caption, lineHeight: 1.5 } } },
      MuiOutlinedInput: {
        styleOverrides: {
          root: {
            backgroundColor: p.card, minHeight: comfortable ? TAP : undefined, [TOUCH]: { minHeight: TAP },
            // The accent is red, which reads as an error around a field.
            '&.Mui-focused:not(.Mui-error) .MuiOutlinedInput-notchedOutline': { borderColor: p.focus },
          },
          input: comfortable ? { variants: [{ props: ({ ownerState }) => !ownerState.multiline, style: { paddingTop: 10.5, paddingBottom: 10.5 } }] } : {},
          notchedOutline: { borderColor: p.borderStrong, ...(comfortable && { '& legend': { fontSize: '0.8125em' } }) },
        },
      },
      MuiFormLabel: { styleOverrides: { root: { '&.Mui-focused:not(.Mui-error)': { color: p.focus } } } },
      MuiInputLabel: {
        styleOverrides: {
          outlined: comfortable ? {
            transform: 'translate(14px, 10.5px) scale(1)',
            '&.MuiInputLabel-shrink': { transform: 'translate(14px, -9px) scale(0.8125)', maxWidth: 'calc(123% - 32px)' },
          } : { [TOUCH]: { '&:not(.MuiInputLabel-shrink)': { transform: 'translate(14px, 11px) scale(1)' } } },
        },
      },
      MuiAutocomplete: {
        styleOverrides: {
          root: {
            [TOUCH]: {
              '& .MuiAutocomplete-endAdornment': { top: '50%', transform: 'translateY(-50%)' },
              '&.MuiAutocomplete-hasPopupIcon .MuiOutlinedInput-root, &.MuiAutocomplete-hasClearIcon .MuiOutlinedInput-root': { paddingRight: 50 },
              '&.MuiAutocomplete-hasPopupIcon.MuiAutocomplete-hasClearIcon .MuiOutlinedInput-root': { paddingRight: 94 },
            },
          },
        },
      },
      MuiTable: { defaultProps: { size: 'small' } },
      MuiTableCell: {
        styleOverrides: {
          root: {
            borderColor: p.border, padding: d.cellPadding, height: d.row, fontSize: d.body2, lineHeight: 1.5,
            variants: [{ props: { padding: 'checkbox' }, style: { padding: '0 0 0 4px' } }],
          },
          head: { color: p.textSecondary, fontWeight: 600, fontSize: d.headSize, backgroundColor: p.card, whiteSpace: 'nowrap' },
        },
      },
      MuiTableSortLabel: { styleOverrides: { root: { minHeight: 24, [TOUCH]: square(TAP) } } },
      MuiTablePagination: { styleOverrides: { toolbar: { minHeight: comfortable ? 52 : 40, paddingLeft: 8, flexWrap: 'wrap' }, spacer: { flexBasis: 0 } } },
      MuiPaginationItem: { styleOverrides: { root: { [TOUCH]: square(TAP) } } },
      MuiList: dense,
      MuiMenuItem: { ...dense, styleOverrides: { root: { minHeight: d.menuItem, fontSize: d.body2, '&:focus-visible': { outlineOffset: -2 }, [TOUCH]: { minHeight: TAP } } } },
      MuiListItemButton: { ...dense, styleOverrides: { root: { minHeight: d.navItem, '&:focus-visible': { outlineOffset: -2 }, [TOUCH]: { minHeight: TAP } } } },
      MuiTabs: { styleOverrides: { root: { minHeight: d.tab }, scrollButtons: { [TOUCH]: { width: TAP } } } },
      MuiTab: { styleOverrides: { root: { minHeight: d.tab, fontSize: d.label, '&.Mui-selected': { color: p.text }, '&:focus-visible': { outlineOffset: -2 }, [TOUCH]: { minHeight: TAP } } } },
      MuiCheckbox: { styleOverrides: { root: { [TOUCH]: square(TAP) } } },
      MuiSlider: { styleOverrides: { thumb: { [TOUCH]: { width: 24, height: 24 } } } },
      MuiRadio: { styleOverrides: { root: { [TOUCH]: square(TAP) } } },
      // A link inside a sentence stays text. One that stands alone (a cell, a value, or with its own text style) is at least 24px to tap.
      MuiLink: {
        styleOverrides: {
          root: {
            '&.MuiLink-button': { minHeight: 24 },
            'td &, th &, dd &, &:not(.MuiTypography-inherit)': { display: 'inline-block', minHeight: 24, minWidth: 24, lineHeight: '24px' },
            variants: [{ props: { color: 'primary' }, style: { color: p.accentText } }],
          },
        },
      },
      MuiChip: {
        defaultProps: { size: 'small' },
        styleOverrides: { root: { borderRadius: tokens.radius, fontWeight: 500, height: d.chip, '&.MuiChip-clickable': { [TOUCH]: square(TAP) } } },
      },
      MuiAvatar: { styleOverrides: { rounded: { borderRadius: tokens.radius } } },
      MuiAlert: { styleOverrides: { root: { padding: d.alert, alignItems: 'center', fontSize: d.body2 } } },
      MuiTooltip: { styleOverrides: { tooltip: { backgroundColor: p.button, color: p.onButton, fontSize: d.caption } } },
      MuiDialogTitle: { styleOverrides: { root: { overflowWrap: 'anywhere', fontSize: d.dialogTitleSize, fontWeight: 700, lineHeight: 1.35, padding: d.dialogTitle } } },
      MuiDialogContent: {
        defaultProps: { as: DialogArea } as object,
        styleOverrides: { root: { padding: d.dialogContent, '&:focus-visible': { outlineOffset: -2 } } },
      },
      MuiDialogActions: { styleOverrides: { root: { padding: d.dialogActions } } },
    },
  });
  return Object.assign(made, { dash: p });
}

/** The ready themes, by density and mode. */
export const allThemes: Readonly<Record<Density, Readonly<Record<Mode, Theme>>>> = {
  comfortable: { light: makeTheme('light'), dark: makeTheme('dark') },
  compact: { light: makeTheme('light', 'compact'), dark: makeTheme('dark', 'compact') },
};
export const themes: Readonly<Record<Mode, Theme>> = allThemes.comfortable;

/** The light theme (kept for code that imports `theme`). */
export const theme = themes.light;
