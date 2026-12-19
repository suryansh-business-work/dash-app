import { usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useState } from 'react';
import { analyticsApi, type BehindAnswer, type Metric, type Tile } from './api.ts';
import { Explain } from './Explain.tsx';
import { FigureBody, PartsTable } from './Figure.tsx';
import { WithImage } from './PageChart.tsx';
import { usePosted } from './posted.ts';
import { Loaded, useModule } from './Shared.tsx';
import { WatchDialog, type Watched } from './Watch.tsx';

type Props = Readonly<{ title: string; metric: Metric; query: string; watched?: Watched; onClose: () => void }>;

/** What is behind a figure: it taken apart every way the server can, what moved the most first. */
export function Behind({ title, metric, query, watched, onClose }: Props) {
  const { org } = usePortal();
  const small = useMediaQuery('(max-width:599.95px)', { noSsr: true });
  const [watching, setWatching] = useState(false);
  const state = usePosted<BehindAnswer>(`${analyticsApi(org.slug, 'metrics/behind')}?${query}`, metric);
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" fullScreen={small} aria-labelledby="behind-title">
      <DialogTitle id="behind-title">{`What is behind ${title}`}</DialogTitle>
      <DialogContent dividers>
        <Loaded state={state}>
          {(d) => (
            <Stack spacing={3}>
              <WithImage name={title}><FigureBody title={title} reading={d.reading} chart={d.reading.series.length > 1 ? 'line' : 'number'} window={d.window} /></WithImage>
              <Explain path={`${analyticsApi(org.slug, 'metrics/explain')}?${query}`} body={metric} label="Explain the change" />
              {d.splits.length === 0 && <Typography variant="body2" color="text.secondary">This figure is not kept in parts, so there is nothing to take apart.</Typography>}
              {d.splits.map((s) => (
                <Stack key={s.key} component="section" spacing={1} aria-label={`By ${s.label}`}>
                  <Typography variant="subtitle2" component="h3">{`By ${s.label}`}</Typography>
                  <PartsTable title={`By ${s.label}`} parts={s.parts} format={s.format} />
                </Stack>
              ))}
            </Stack>
          )}
        </Loaded>
      </DialogContent>
      <DialogActions>
        {watched && <Button color="inherit" onClick={() => setWatching(true)}>Watch it</Button>}
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
      {watched && watching && <WatchDialog title={title} watched={watched} onClose={() => setWatching(false)} />}
    </Dialog>
  );
}

/** The button that opens it, for a figure with a title. */
export function BehindButton({ title, ...rest }: Omit<Props, 'onClose'>) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="small" color="inherit" aria-label={`Behind it: ${title}`} onClick={() => setOpen(true)} sx={{ whiteSpace: 'nowrap' }}>Behind it</Button>
      {open && <Behind title={title} {...rest} onClose={() => setOpen(false)} />}
    </>
  );
}

/** The same for a tile of a ready dashboard, when it is one that can be picked and watched. */
export function TileBehind({ tile, query }: Readonly<{ tile: Tile; query: string }>) {
  const known = useModule('alerts')!.fields.find((f) => f.key === 'tile')!.options!;
  if (tile.key.startsWith('testing-') || !known.some((o) => o.value === tile.key)) return null;
  return <BehindButton title={tile.label} metric={{ source: 'figures', figure: tile.key }} query={query} watched={{ tile: tile.key }} />;
}
