import { Box, Card, CardActionArea, Stack, Typography } from '@mui/material';
import { monoFont } from '../../theme.ts';
import { AppIcon } from './appIcons.tsx';
import type { AppItem } from './orgApps.ts';

export function Host({ host }: Readonly<{ host: string }>) {
  return <Typography variant="caption" color="text.secondary" sx={{ fontFamily: monoFont, fontSize: 13, overflowWrap: 'anywhere' }}>{host}</Typography>;
}

/** One app as a card with its icon, name and description. With a `host` it shows it and opens the portal in a new tab. */
export function AppCard({ item }: Readonly<{ item: AppItem & { host?: string } }>) {
  const open = item.host ? { target: '_blank', rel: 'noopener', 'aria-label': `Open ${item.name} (${item.host})` } : {};
  return (
    <Card variant="outlined" sx={{ height: '100%' }}>
      <CardActionArea href={item.url} {...open} sx={{ height: '100%', p: 1.75, display: 'flex', alignItems: 'flex-start', gap: 1.75 }}>
        <AppIcon icon={item.icon} size={52} />
        <Stack spacing={0.5} sx={{ minWidth: 0, flexGrow: 1, height: '100%' }}>
          <Typography variant="body2" sx={{ fontWeight: 700 }}>{item.name}</Typography>
          <Typography variant="body2" color="text.secondary" sx={{ fontSize: 14, lineHeight: 1.45, display: '-webkit-box', WebkitLineClamp: 3, WebkitBoxOrient: 'vertical', overflow: 'hidden' }}>
            {item.summary}
          </Typography>
          {item.host && <><Box sx={{ flexGrow: 1 }} /><Host host={item.host} /></>}
        </Stack>
      </CardActionArea>
    </Card>
  );
}
