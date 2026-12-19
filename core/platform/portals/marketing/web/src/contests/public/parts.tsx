/** Pieces of the public contest pages. */
import { formatDateTime, formatValue } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import type { Reward } from '../api.ts';
import type { PublicPlace, PublicResult } from './api.ts';

export function Block({ title, children }: Readonly<{ title?: string; children: ReactNode }>) {
  return (
    <Paper variant="outlined" component="section" aria-label={title} sx={{ p: { xs: 2, sm: 3 } }}>
      {title && <Typography variant="h6" component="h2" sx={{ mb: 1.5 }}>{title}</Typography>}
      <Stack spacing={1.5}>{children}</Stack>
    </Paper>
  );
}

export function Places({ rows, votes = false }: Readonly<{ rows: PublicPlace[]; votes?: boolean }>) {
  return (
    <Box component="ol" sx={{ listStyle: 'none', p: 0, m: 0 }}>
      {rows.map((p, n) => (
        // Two people can look the same from outside: their place in the list tells them apart.
        <Box component="li" key={n} sx={{ display: 'flex', flexWrap: 'wrap', gap: 1.5, py: 1, borderTop: n ? 1 : 0, borderColor: 'divider' }}>
          <Typography sx={{ fontWeight: 650, minWidth: 28 }}>{p.rank}.</Typography>
          <Typography sx={{ flexGrow: 1, overflowWrap: 'anywhere' }}>{p.shown}</Typography>
          {p.reward && <Typography>{p.reward}</Typography>}
          {!votes && p.score > 0 && <Typography color="text.secondary">{formatValue(p.score, 'number')} points</Typography>}
        </Box>
      ))}
    </Box>
  );
}

export function Result({ result, votes }: Readonly<{ result: PublicResult; votes?: boolean }>) {
  return (
    <Block title="Winners">
      <Places rows={result.rows} votes={votes} />
      <Typography variant="body2" color="text.secondary">Published {formatDateTime(result.at)}{result.version > 1 && ', corrected'}</Typography>
    </Block>
  );
}

export function Rewards({ rewards }: Readonly<{ rewards: Reward[] }>) {
  if (rewards.length === 0) return null;
  return (
    <Block title="What you can win">
      {rewards.map((r) => (
        <Box key={`${r.from}-${r.title}`}>
          <Typography><strong>{r.from === r.to ? `Place ${r.from}` : `Places ${r.from} to ${r.to}`}:</strong> {r.title}</Typography>
          {r.about && <Typography variant="body2" color="text.secondary">{r.about}</Typography>}
        </Box>
      ))}
    </Block>
  );
}
