/** Pictures and PDFs of an identity document: picking them, and opening one (the server writes down who did). */
import { downloadBlob, errorMessage, notifyError, useFormField, useFormScope, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { filePath, sendFile, type Paper } from './api.ts';

const TAP = { minHeight: 44 };
const MOST = 5;
const MAX_MB = 10;
/** A picked file; its key is there once it arrived. */
export type Picked = { id: number; name: string; key?: string };

/** The files of a form (its field `files`), sent as soon as they are picked. */
export function FormPapers() {
  const { org } = usePortal();
  const { value, error } = useFormField<Picked[]>('files');
  const form = useFormScope();
  const [problem, setProblem] = useState<string | null>(null);
  const count = useRef(0);
  // Files arrive while others are picked or taken off: always start from what the form holds now.
  const change = (by: (files: Picked[]) => Picked[]) => {
    form.setValue('files', by(form.getValues('files') as Picked[]), { shouldDirty: true });
    form.clearErrors('files');
  };
  const add = async (files: File[]) => {
    setProblem(files.length > MOST - value.length ? `Add at most ${MOST} files.` : null);
    for (const file of files.slice(0, MOST - value.length)) {
      if (file.size > MAX_MB * 1024 * 1024) {
        setProblem(`${file.name} is too big: use a file of at most ${MAX_MB} MB.`);
        continue;
      }
      count.current += 1;
      const id = count.current;
      change((all) => [...all, { id, name: file.name }]);
      try {
        const key = await sendFile(org.slug, file);
        change((all) => all.map((f) => (f.id === id ? { ...f, key } : f)));
      } catch (failure) {
        change((all) => all.filter((f) => f.id !== id));
        setProblem(`${file.name}: ${errorMessage(failure)}`);
      }
    }
  };
  const wrong = problem ?? error;
  return (
    <Box>
      <Button component="label" color="inherit" variant="outlined" disabled={value.length >= MOST} sx={TAP}>
        Add pictures or a PDF
        <Box
          component="input" type="file" multiple accept="image/png,image/jpeg,image/webp,application/pdf" disabled={value.length >= MOST}
          onChange={(e: React.ChangeEvent<HTMLInputElement>) => {
            const files = [...e.target.files!];
            e.target.value = '';
            void add(files);
          }}
          sx={{ position: 'absolute', width: 1, height: 1, opacity: 0, overflow: 'hidden' }}
        />
      </Button>
      {value.length > 0 && (
        <Stack component="ul" aria-label="Added files" sx={{ listStyle: 'none', p: 0, m: 0, mt: 0.5 }}>
          {value.map((f) => (
            <Stack key={f.id} component="li" direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{f.name}{f.key ? '' : ' · sending…'}</Typography>
              <Button size="small" color="inherit" aria-label={`Take off ${f.name}`} onClick={() => change((all) => all.filter((x) => x.id !== f.id))} sx={TAP}>Take off</Button>
            </Stack>
          ))}
        </Stack>
      )}
      <FormHelperText error={Boolean(wrong)} role={wrong ? 'alert' : undefined}>{wrong ?? `Up to ${MOST} files of ${MAX_MB} MB. All four corners have to be in the picture.`}</FormHelperText>
    </Box>
  );
}

const asData = (blob: Blob) => new Promise<string>((done) => {
  const reader = new FileReader();
  reader.onload = () => done(String(reader.result));
  reader.readAsDataURL(blob);
});

/** Opens the files of a document: a picture here, a PDF as a download. */
export function PaperFiles({ paper, onOpened }: Readonly<{ paper: Paper; onOpened?: () => void }>) {
  const { org } = usePortal();
  const [picture, setPicture] = useState<{ src: string; name: string } | null>(null);
  const open = async (f: Paper['files'][number]) => {
    try {
      const answer = await fetch(filePath(org.slug, f.id), { credentials: 'same-origin' });
      if (!answer.ok) throw new Error('This file could not be opened.');
      const blob = await answer.blob();
      if (f.mime.startsWith('image/')) setPicture({ src: await asData(blob), name: f.name });
      else downloadBlob(blob, f.name);
      onOpened?.();
    } catch (failure) {
      notifyError(errorMessage(failure));
    }
  };
  return (
    <>
      {paper.files.map((f) => <Button key={f.id} variant="outlined" color="inherit" onClick={() => void open(f)} sx={{ ...TAP, textTransform: 'none', overflowWrap: 'anywhere' }}>Open {f.name}</Button>)}
      {picture && (
        <Dialog open onClose={() => setPicture(null)} maxWidth="lg" aria-labelledby="paper-picture">
          <DialogTitle id="paper-picture" sx={{ overflowWrap: 'anywhere' }}>{picture.name}</DialogTitle>
          <DialogContent><Box component="img" src={picture.src} alt={picture.name} sx={{ display: 'block', maxWidth: 1 }} /></DialogContent>
          <DialogActions><Button color="inherit" onClick={() => setPicture(null)}>Close picture</Button></DialogActions>
        </Dialog>
      )}
    </>
  );
}
