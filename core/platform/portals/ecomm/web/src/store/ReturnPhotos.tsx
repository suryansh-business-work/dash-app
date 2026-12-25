/** Photos of what somebody sends back. Each is made smaller here and uploaded as soon as it is chosen. */
import { errorMessage, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { post, useStore, type Proof } from './api.ts';

const MOST = 5;
/** A request takes 256 KB; base64 and the proof must fit in it. */
const ROOM = 240_000;

export type SentPhoto = { id: string; name: string; src: string };

/** A photo as a JPEG in a data address, as large as a request allows. Fails when the file is not a picture. */
export async function smaller(file: File): Promise<string> {
  const picture = await createImageBitmap(file);
  const canvas = document.createElement('canvas');
  let out = '';
  for (const side of [1400, 1000, 700, 400]) {
    const scale = Math.min(1, side / Math.max(picture.width, picture.height));
    canvas.width = Math.max(1, Math.round(picture.width * scale));
    canvas.height = Math.max(1, Math.round(picture.height * scale));
    canvas.getContext('2d')!.drawImage(picture, 0, 0, canvas.width, canvas.height);
    out = canvas.toDataURL('image/jpeg', 0.75);
    if (out.length <= ROOM) break;
  }
  return out;
}

export function ReturnPhotos({ proof, photos, onChange, error }: Readonly<{ proof: Proof; photos: readonly SentPhoto[]; onChange: (photos: SentPhoto[]) => void; error?: string }>) {
  const { api } = useStore();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const add = async (files: readonly File[]) => {
    setProblem(files.length > MOST - photos.length ? t('Only {{MOST}} photos fit.', { MOST }) : '');
    setBusy(true);
    const now = [...photos];
    for (const file of files.slice(0, MOST - photos.length)) {
      const src = await smaller(file).catch(() => null);
      if (!src) {
        setProblem(t('{{name}} is not a picture this browser can read.', { name: file.name }));
        continue;
      }
      try {
        const { id } = await post<{ id: string }>(`${api}/orders/photo`, { proof, photo: src.slice(src.indexOf(',') + 1) });
        now.push({ id, name: file.name, src });
        onChange([...now]);
      } catch (failed) {
        setProblem(errorMessage(failed));
        break;
      }
    }
    setBusy(false);
  };
  const wrong = problem || error;
  return (
    <Stack spacing={1} role="group" aria-label={t('Photos')}>
      <Typography variant="body2">{t('Photos')}</Typography>
      {photos.length > 0 && (
        <Box component="ul" aria-label={t('Photos you send')} sx={{ listStyle: 'none', m: 0, p: 0, display: 'flex', gap: 1, flexWrap: 'wrap' }}>
          {photos.map((p) => (
            <Stack key={p.id} component="li" sx={{ alignItems: 'center', width: 96 }}>
              <Box component="img" src={p.src} alt={p.name} sx={{ width: 96, height: 96, objectFit: 'cover', borderRadius: 1 }} />
              <Button color="inherit" sx={{ minHeight: 44 }} aria-label={t('Remove {{name}}', { name: p.name })} onClick={() => onChange(photos.filter((x) => x !== p))}>{t('Remove')}</Button>
            </Stack>
          ))}
        </Box>
      )}
      {photos.length < MOST && (
        <Box>
          <Button component="label" variant="outlined" color="inherit" disabled={busy} sx={{ minHeight: 44, '&:focus-within': { outline: 2, outlineColor: 'primary.main' } }}>
            {busy ? t('Uploading...') : t('Add photos')}
            <Box component="input" type="file" accept="image/*" multiple aria-label={t('Add photos')} onChange={(e: React.ChangeEvent<HTMLInputElement>) => { void add(Array.from(e.target.files!)); e.target.value = ''; }}
              sx={{ position: 'absolute', width: 1, height: 1, opacity: 0, overflow: 'hidden' }} />
          </Button>
        </Box>
      )}
      <FormHelperText error={!!wrong} role={wrong ? 'alert' : undefined}>{wrong || t('They help the shop to decide, above all when something is broken.')}</FormHelperText>
    </Stack>
  );
}
