/** A free photo for an event, through the stock service Integrations has connected. The picked photo is stored with the organization's own files. */
import { Form, FormSubmit, FormText, rules, useSchemaForm, y, type FileValue } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Photo } from '../api.ts';
import { act, send, useDesk } from '../common.tsx';

export type Taken = { file: FileValue; credit: string };

export function StockPhotos({ words, onClose, onTaken }: Readonly<{ words: string; onClose: () => void; onTaken: (taken: Taken) => void }>) {
  const { api } = useDesk('events');
  const [found, setFound] = useState<Photo[] | null>(null);
  const [busy, setBusy] = useState(false);
  const form = useSchemaForm(y.object({ words: rules.text(100).required('Write what the photo should show.') }), {
    defaultValues: { words },
    onSubmit: async (asked) => setFound((await send<{ photos: Photo[] }>('POST', api('photos'), asked)).photos),
  });
  const take = async ({ thumb: _, ...photo }: Photo) => {
    setBusy(true);
    if (await act(async () => onTaken(await send<Taken>('POST', api('photos/take'), photo)), 'The photo is in the form.')) onClose();
    else setBusy(false);
  };
  return (
    <Dialog open onClose={onClose} maxWidth="md" fullWidth aria-labelledby="photos-title">
      <DialogTitle id="photos-title">Free photos</DialogTitle>
      <DialogContent>
        <Stack spacing={2} sx={{ pt: 1 }}>
          <Form form={form} label="Look for a photo">
            <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
              <FormText name="words" label="What it shows" autoFocus />
              <FormSubmit busyLabel="Looking…">Search</FormSubmit>
            </Stack>
          </Form>
          {found?.length === 0 && <Typography role="status">Nothing was found. Try other words.</Typography>}
          {found && found.length > 0 && (
            <Box component="ul" aria-label="Photos" sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 180px), 1fr))' }}>
              {found.map((p) => {
                const name = p.title || 'Photo without a title';
                return (
                  <Stack key={p.url} component="li" spacing={0.5} sx={{ minWidth: 0 }}>
                    <Box component="img" src={p.thumb} alt={name} loading="lazy" sx={{ width: '100%', aspectRatio: '16 / 9', objectFit: 'cover', borderRadius: 1 }} />
                    <Typography variant="caption" color="text.secondary" noWrap>{[p.author, p.source].filter(Boolean).join(', ')}</Typography>
                    <Button size="small" color="inherit" variant="outlined" disabled={busy} aria-label={`Use ${name}`} onClick={() => void take(p)}>Use</Button>
                  </Stack>
                );
              })}
            </Box>
          )}
        </Stack>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
