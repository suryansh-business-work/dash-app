import Box from '@mui/material/Box';
import { useTheme } from '@mui/material/styles';
import { useState } from 'react';
import { t } from '../i18n/texts.ts';
import { OrgAvatar } from '../shell/OrgAvatar.tsx';
import type { SessionOrg } from '../types.ts';
import { brandName } from './brand.ts';

/**
 * The logo of an organization's brand in the header: the one for the mode, as wide as it is. In dark mode a logo that
 * was only given for light pages gets a white plate. Without one, or when it does not load: the square avatar.
 */
export function BrandLogo({ org }: Readonly<{ org: Pick<SessionOrg, 'name' | 'logo' | 'brand'> }>) {
  const dark = useTheme().palette.mode === 'dark';
  const [broken, setBroken] = useState<string | null>(null);
  const { logo = null, logoDark = null } = org.brand ?? {};
  const src = (dark && logoDark) || logo || logoDark;
  if (!src || src === broken) return <OrgAvatar org={org} size={32} />;
  const plate = src === logo ? dark : !dark;
  return (
    <Box
      component="img" src={src} alt={t('{{name}} logo', { name: brandName(org) })} onError={() => setBroken(src)}
      sx={{ display: 'block', height: 32, maxWidth: 140, objectFit: 'contain', ...(plate && { bgcolor: dark ? '#ffffff' : '#16141a', borderRadius: 1, p: 0.5 }) }}
    />
  );
}
