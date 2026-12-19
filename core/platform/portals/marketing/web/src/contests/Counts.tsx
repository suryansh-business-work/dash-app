/** How often each option was picked, or the stars it got: bars with their numbers. */
import { formatValue } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { plural } from '../common.tsx';
import type { Figure } from './api.ts';

/** `stars`: the most stars of a rating; 0 for everything that is picked. `mine`: the person's own pick. */
export function Counts({ figure, stars, mine = '' }: Readonly<{ figure: Figure; stars: number; mine?: string }>) {
  return (
    <Stack spacing={1.25} component="ul" sx={{ listStyle: 'none', p: 0, m: 0 }}>
      {figure.options.map((o) => (
        <Box component="li" key={o.id}>
          <Stack direction="row" spacing={1} sx={{ justifyContent: 'space-between' }}>
            <Typography variant="body2" sx={{ overflowWrap: 'anywhere', fontWeight: o.id === mine ? 650 : undefined }}>{o.text}{o.id === mine && ' (your pick)'}</Typography>
            <Typography variant="body2" sx={{ whiteSpace: 'nowrap' }}>{stars ? `${formatValue(o.stars, 'number')} of ${stars} stars` : `${o.percent}% · ${formatValue(o.count, 'number')}`}</Typography>
          </Stack>
          <LinearProgress variant="determinate" aria-hidden value={stars ? (o.stars / stars) * 100 : o.percent} sx={{ height: 8, borderRadius: 1 }} />
        </Box>
      ))}
      <Typography component="li" variant="caption" color="text.secondary">{plural(stars ? Math.max(0, ...figure.options.map((o) => o.count)) : figure.answers, 'answer', 'answers')}</Typography>
    </Stack>
  );
}
