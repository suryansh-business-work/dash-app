/** The labels the couriers make for many orders: those that are there to open, the others as soon as they come. */
import { errorMessage, Loading, notifyError } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import type { SentOrder } from '../api.ts';
import { useShop } from '../common.tsx';
import { labelsOf } from './many.ts';

type Label = { url?: string; courier?: string; awb?: string };

function State({ order }: Readonly<{ order: SentOrder }>) {
  const { url, courier, awb } = (order.done ?? {}) as Label;
  if (!order.ok) return <Typography variant="body2" color="error">{order.error}</Typography>;
  if (!url) return <Typography variant="body2" color="text.secondary">The courier is asked. Look again in a moment.</Typography>;
  return <Link href={url} target="_blank" rel="noopener noreferrer" aria-label={`Open the label of ${order.number}`}>Open the label ({courier} {awb})</Link>;
}

export function CourierLabels({ ids, onClose }: Readonly<{ ids: string[]; onClose: () => void }>) {
  const { api } = useShop();
  const [found, setFound] = useState<SentOrder[] | null>(null);
  const [busy, setBusy] = useState(false);
  const look = useCallback(async () => {
    setBusy(true);
    await labelsOf(api, ids).then(setFound, (error: unknown) => notifyError(errorMessage(error)));
    setBusy(false);
  }, [api, ids]);
  useEffect(() => void look(), [look]);
  return (
    <Dialog open onClose={onClose} maxWidth="sm" fullWidth aria-labelledby="courier-labels">
      <DialogTitle id="courier-labels">Courier labels</DialogTitle>
      <DialogContent>
        {busy && !found && <Loading />}
        <Stack component="ul" spacing={1} sx={{ listStyle: 'none', m: 0, p: 0 }}>
          {found?.map((o) => (
            <Stack component="li" key={`${o.id}-${o.n}`}>
              <Typography variant="body2" sx={{ fontWeight: 600 }}>{o.number || 'An order'}</Typography>
              <State order={o} />
            </Stack>
          ))}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" onClick={onClose}>Close</Button>
        <Button variant="contained" color="inherit" disabled={busy} onClick={() => void look()}>Look again</Button>
      </DialogActions>
    </Dialog>
  );
}
