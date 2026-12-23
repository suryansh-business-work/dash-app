import ChevronLeft from '@mui/icons-material/ChevronLeft';
import ChevronRight from '@mui/icons-material/ChevronRight';
import PhotoLibrary from '@mui/icons-material/PhotoLibraryOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { fileUrl } from '../api.ts';
import { t } from '../i18n/texts.ts';
import type { FileValue } from '../types.ts';

const stop = (event: { stopPropagation: () => void }) => event.stopPropagation();

/** The photos of a record in a large view: one at a time with arrows, and a row of small ones to jump between them. */
export function Gallery({ photos, org }: Readonly<{ photos: readonly FileValue[]; org: string }>) {
  // -1: closed.
  const [at, setAt] = useState(-1);
  const shown = photos[at];
  const go = (step: number) => setAt((now) => (now + step + photos.length) % photos.length);
  return (
    <>
      <Button size="small" startIcon={<PhotoLibrary />} onClick={(event) => { stop(event); setAt(0); }}>
        {t('Photo gallery')} ({photos.length})
      </Button>
      <Dialog open={at >= 0} onClose={() => setAt(-1)} onClick={stop} maxWidth="lg" fullWidth aria-labelledby="gallery-title">
        {shown && (
          <>
            <DialogTitle id="gallery-title">{shown.name} ({at + 1}/{photos.length})</DialogTitle>
            <DialogContent>
              <Stack direction="row" sx={{ alignItems: 'center', justifyContent: 'center', gap: 1 }}>
                <IconButton aria-label={t('Previous photo')} onClick={() => go(-1)}><ChevronLeft /></IconButton>
                <Box component="img" src={fileUrl(org, shown.id)} alt={shown.name} sx={{ maxWidth: '100%', maxHeight: '65vh', objectFit: 'contain', minWidth: 0 }} />
                <IconButton aria-label={t('Next photo')} onClick={() => go(1)}><ChevronRight /></IconButton>
              </Stack>
              <Stack direction="row" sx={{ gap: 1, mt: 2, overflowX: 'auto', justifyContent: 'center' }}>
                {photos.map((photo, i) => (
                  <Box key={photo.id} component="button" type="button" onClick={() => setAt(i)} aria-label={photo.name} aria-current={i === at} sx={{ p: 0, border: 2, borderColor: i === at ? 'primary.main' : 'transparent', borderRadius: 1, bgcolor: 'transparent', cursor: 'pointer' }}>
                    <Box component="img" src={fileUrl(org, photo.id)} alt="" sx={{ display: 'block', width: 56, height: 56, objectFit: 'cover', borderRadius: 0.5 }} />
                  </Box>
                ))}
              </Stack>
            </DialogContent>
            <DialogActions>
              <Button onClick={() => setAt(-1)}>{t('Close')}</Button>
            </DialogActions>
          </>
        )}
      </Dialog>
    </>
  );
}
