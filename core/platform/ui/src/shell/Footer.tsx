import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Typography from '@mui/material/Typography';
import { t } from '../i18n/texts.ts';
import type { Brand } from '../types.ts';
import { DashAppLogo } from './DashAppLogo.tsx';

export const DEFAULT_WEBSITE = 'https://dashapp.cloud/';

const line = { display: 'inline-flex', alignItems: 'center', minHeight: 24 } as const;

/** "Powered by dashapp.cloud" line, after the terms and the privacy policy of the open organization's brand. */
export function Footer({ website = DEFAULT_WEBSITE, brand }: Readonly<{ website?: string; brand?: Brand | null }>) {
  const links = [[t('Terms'), brand?.termsUrl], [t('Privacy'), brand?.privacyUrl]].filter(([, href]) => href);
  return (
    <Box component="footer" sx={{ flexShrink: 0, display: 'flex', alignItems: 'center', justifyContent: 'center', flexWrap: 'wrap', columnGap: 0.75, py: 0.5, px: 2, borderTop: 1, borderColor: 'divider', bgcolor: 'background.paper' }}>
      {links.map(([label, href]) => (
        <Link key={label} href={href} target="_blank" rel="noreferrer" variant="caption" sx={{ ...line, color: 'text.secondary', mr: 1 }}>{label}</Link>
      ))}
      <Typography variant="caption">{t('Powered by')}</Typography>
      <Link href={website} aria-label={t('dashapp.cloud website')} sx={line}>
        <DashAppLogo height={14} />
      </Link>
    </Box>
  );
}
