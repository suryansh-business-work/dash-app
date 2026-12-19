import { Box, Stack, Typography, useTheme } from '@mui/material';
import { useState, type ReactNode } from 'react';
import { PANEL, STANDARD_PANEL, type LoginPanel, type PublicLoginPage } from '../../../server/platform/loginPageRules.ts';
import { Brand, BRAND_BARS, BRAND_DOTS } from '../Brand.tsx';

/** The look of a login page: an organization's own, or null for the standard one. */
export type LoginLook = LoginPanel & Pick<PublicLoginPage, 'name' | 'brandColor' | 'logoUrl'>;

/** Two panes from this width of the frame itself (not the window), so the setup page can preview both layouts. */
const WIDE = '@container (min-width: 860px)';

type Props = Readonly<{
  look: LoginLook | null;
  /** The picture and words of the standard page; null while they load. Not used with an organization's look. */
  standard?: LoginPanel | null | undefined;
  title: string;
  subtitle?: string | undefined;
  /** Top right of the form pane: the theme switch. */
  corner?: ReactNode;
  footer?: ReactNode;
  /** The whole window, or the box it is previewed in. */
  height?: string;
  /** The preview is a picture inside a page that has its own main content and heading. */
  preview?: boolean;
  children: ReactNode;
}>;

/**
 * The frame of every page for people who are not signed in: a picture (or the brand's gradient) with a frosted panel at
 * its bottom, beside the form. On phones the picture is a band above the form.
 */
export function LoginFrame({ look, standard = null, title, subtitle, corner, footer, height = '100dvh', preview = false, children }: Props) {
  const panel = look ?? standard;
  const behind = panel?.imageSide === 'full';
  const right = panel?.imageSide === 'right';
  const picture = <Picture panel={panel} brandColor={look?.brandColor ?? null} />;
  const words = look
    ? { title: look.panelTitle || look.name, text: look.panelText }
    : panel && { title: panel.panelTitle || STANDARD_PANEL.title, text: panel.panelText || (panel.panelTitle ? '' : STANDARD_PANEL.text) };

  return (
    <Box
      component={preview ? 'div' : 'main'}
      sx={{
        containerType: 'inline-size', minHeight: height, bgcolor: 'background.paper', color: 'text.primary',
        // Buttons draw only a faint ripple for the keyboard; these pages need a ring that is easy to see.
        '& .MuiButtonBase-root.Mui-focusVisible': { outline: '2px solid', outlineColor: 'text.primary', outlineOffset: 2 },
        '@media (prefers-reduced-motion: reduce)': { '& *, & *::before, & *::after': { transition: 'none !important', animation: 'none !important' } },
      }}
    >
      <Box
        sx={{
          position: 'relative', minHeight: height, display: 'grid', gridTemplateColumns: 'minmax(0, 1fr)', gridTemplateRows: 'auto 1fr',
          [WIDE]: { gridTemplateRows: 'minmax(0, 1fr)', gridTemplateColumns: right ? 'minmax(440px, 1fr) minmax(0, 1.1fr)' : 'minmax(0, 1.1fr) minmax(440px, 1fr)' },
        }}
      >
        {behind && picture}
        <Box
          sx={{
            position: 'relative', overflow: 'hidden', display: 'flex', flexDirection: 'column', justifyContent: 'flex-end', minWidth: 0, minHeight: 208, p: 1.5,
            [WIDE]: { minHeight: 0, p: 4, order: right ? 2 : 0 },
          }}
        >
          {!behind && picture}
          {words && <GlassPanel title={words.title} text={words.text} />}
        </Box>

        <Box sx={{ position: 'relative', display: 'flex', flexDirection: 'column', minWidth: 0, p: 2.5, pt: 3.5, pb: 4, ...(behind ? { p: 1.5, pt: 1.5, pb: 3 } : {}), [WIDE]: { p: 5 } }}>
          <Box
            sx={{
              position: 'relative', width: '100%', maxWidth: 440, minWidth: 0, m: 'auto',
              ...(behind ? { bgcolor: 'background.paper', border: 1, borderColor: 'divider', borderRadius: 1, p: 2.5, [WIDE]: { maxWidth: 488, p: 4.5 } } : {}),
            }}
          >
            <Stack direction="row" spacing={2} sx={{ alignItems: 'flex-start', justifyContent: 'space-between', mb: 4, minHeight: 44 }}>
              {look ? <OrganizationMark look={look} /> : <Box sx={{ py: 0.5 }}><Brand /></Box>}
              {corner && <Box sx={{ flexShrink: 0 }}>{corner}</Box>}
            </Stack>
            <Typography variant="h4" component={preview ? 'p' : 'h1'} sx={{ fontSize: 28, lineHeight: 1.2, overflowWrap: 'anywhere', [WIDE]: { fontSize: 32 } }}>{title}</Typography>
            {subtitle && <Typography sx={{ color: 'text.secondary', mt: 1.25, fontSize: 16, lineHeight: 1.6, whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{subtitle}</Typography>}
            <Box sx={{ mt: 4 }}>{children}</Box>
            {footer && <Box sx={{ mt: 4, pt: 2, borderTop: 1, borderColor: 'divider' }}>{footer}</Box>}
            {look && <Typography sx={{ mt: footer ? 1 : 4, fontSize: 14, color: 'text.secondary' }}>Sign-in by dashapp.cloud</Typography>}
          </Box>
        </Box>
      </Box>
    </Box>
  );
}

const fill = { position: 'absolute', inset: 0, width: '100%', height: '100%' } as const;

/** The picture for the current theme (a dark one falls back to the light one), or a gradient in the brand's colours. */
function Picture({ panel, brandColor }: Readonly<{ panel: LoginPanel | null; brandColor: string | null }>) {
  const dark = useTheme().palette.mode === 'dark';
  const [broken, setBroken] = useState<readonly string[]>([]);
  const url = [...(dark ? [panel?.imageDarkUrl] : []), panel?.imageUrl].find((candidate) => candidate && !broken.includes(candidate));
  return (
    <Box sx={{ ...fill, overflow: 'hidden', color: '#ffffff', backgroundColor: brandColor ?? '#2a1266', backgroundImage: gradient(brandColor, dark) }}>
      {url && <Box component="img" key={url} src={url} alt={panel?.imageAlt ?? ''} onError={() => setBroken([...broken, url])} sx={{ ...fill, objectFit: 'cover', display: 'block' }} />}
      {!url && panel && !brandColor && <BrandPattern />}
    </Box>
  );
}

function gradient(brandColor: string | null, dark: boolean): string {
  if (!brandColor) {
    return dark
      ? 'radial-gradient(90% 70% at 10% 0%, #6a3fe0 0%, transparent 62%), radial-gradient(80% 80% at 100% 30%, #8a0f3a 0%, transparent 60%), linear-gradient(160deg, #221052, #14070d)'
      : 'radial-gradient(90% 70% at 10% 0%, #a78bff 0%, transparent 62%), radial-gradient(80% 80% at 100% 25%, #ff7d9f 0%, transparent 60%), linear-gradient(160deg, #5a2fd0, #b80c3f)';
  }
  const mix = (other: string, percent: number) => `color-mix(in oklab, ${brandColor}, ${other} ${percent}%)`;
  return dark
    ? `radial-gradient(90% 70% at 10% 0%, ${mix('white', 12)} 0%, transparent 62%), linear-gradient(160deg, ${mix('black', 28)}, ${mix('black', 72)})`
    : `radial-gradient(90% 70% at 10% 0%, ${mix('white', 45)} 0%, transparent 62%), linear-gradient(160deg, ${mix('white', 8)}, ${mix('black', 38)})`;
}

const rgba = (hex: string, opacity: number) => `rgba(${[1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16)).join(', ')}, ${opacity})`;

/** Frosted glass over the bottom of the picture. Solid where glass cannot be drawn, or where people asked for less of it. */
function GlassPanel({ title, text }: Readonly<{ title: string; text: string }>) {
  const glass = PANEL[useTheme().palette.mode];
  const solid = { backgroundColor: glass.color, backdropFilter: 'none', WebkitBackdropFilter: 'none' };
  return (
    <Box
      sx={{
        position: 'relative', p: 2, borderRadius: '14px', border: `1px solid ${glass.border}`, color: glass.title, backgroundColor: rgba(glass.color, glass.opacity),
        backdropFilter: 'blur(18px) saturate(1.4)', WebkitBackdropFilter: 'blur(18px) saturate(1.4)', boxShadow: '0 10px 36px rgba(10, 6, 20, 0.22)',
        '@supports not ((backdrop-filter: blur(1px)) or (-webkit-backdrop-filter: blur(1px)))': solid,
        '@media (prefers-reduced-transparency: reduce)': solid,
        '@media (prefers-contrast: more)': solid,
        [WIDE]: { p: 3.5 },
      }}
    >
      <Typography component="p" sx={{ fontSize: 19, lineHeight: 1.3, fontWeight: 700, letterSpacing: '-0.01em', overflowWrap: 'anywhere', [WIDE]: { fontSize: 28, lineHeight: 1.2 } }}>{title}</Typography>
      {text && <Typography component="p" sx={{ mt: 0.5, fontSize: 15, lineHeight: 1.5, color: glass.text, overflowWrap: 'anywhere', [WIDE]: { mt: 1.25, fontSize: 17, lineHeight: 1.55 } }}>{text}</Typography>}
    </Box>
  );
}

/** The organization's logo on white (logos are drawn for it, also in the dark theme), or its name. */
function OrganizationMark({ look }: Readonly<{ look: LoginLook }>) {
  const [broken, setBroken] = useState<string | null>(null);
  if (!look.logoUrl || look.logoUrl === broken) return <Typography component="p" sx={{ py: 1, fontWeight: 700, fontSize: 20, lineHeight: 1.4, minWidth: 0, overflowWrap: 'anywhere' }}>{look.name}</Typography>;
  return (
    <Box
      component="img" src={look.logoUrl} alt={look.name} onError={() => setBroken(look.logoUrl)}
      sx={{ display: 'block', height: 60, minWidth: 0, maxWidth: 230, objectFit: 'contain', bgcolor: '#ffffff', borderRadius: 1, p: 0.75, border: 1, borderColor: 'divider' }}
    />
  );
}

/** The dashapp.cloud mark, large and quiet, on the standard page's gradient. */
function BrandPattern() {
  return (
    <Box component="svg" viewBox="0 0 48 20" aria-hidden="true" sx={{ display: 'none', position: 'absolute', top: '10%', left: '8%', width: '84%', [WIDE]: { display: 'block' } }}>
      <path fill="currentColor" fillOpacity={0.2} d={BRAND_DOTS} shapeRendering="crispEdges" />
      <path fill="currentColor" fillOpacity={0.5} d={BRAND_BARS} shapeRendering="crispEdges" />
    </Box>
  );
}
