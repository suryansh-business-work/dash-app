import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';

const TAP = { minHeight: 44 };

/** A file that was picked: its key is there once the server has it. */
export type PickedFile = { id: number; name: string; key?: string };

/**
 * A button that picks files, the list of the files picked so far (each with a "Take off" button) and a line of help
 * that becomes the problem when there is one. The page sends the files and keeps the list; this only shows it.
 */
export function PickedFiles({ label, accept, multiple, size, disabled, locked, files, onPick, onTakeOff, hint, problem }: Readonly<{
  label: string;
  accept: string;
  multiple?: boolean;
  size?: 'small';
  /** No more files can be added. */
  disabled?: boolean;
  /** The list cannot be changed at all: the files cannot be taken off either. */
  locked?: boolean;
  files: PickedFile[];
  onPick: (files: File[]) => void;
  onTakeOff: (file: PickedFile) => void;
  hint?: ReactNode;
  problem?: string | null;
}>) {
  return (
    <Box>
      <Button component="label" size={size} color="inherit" variant="outlined" disabled={disabled} sx={TAP}>
        {label}
        <Box
          component="input" type="file" multiple={multiple} accept={accept} disabled={disabled}
          onChange={(e: React.ChangeEvent<HTMLInputElement>) => {
            const picked = [...(e.target.files ?? [])];
            e.target.value = '';
            onPick(picked);
          }}
          sx={{ position: 'absolute', width: 1, height: 1, opacity: 0, overflow: 'hidden' }}
        />
      </Button>
      {files.length > 0 && (
        <Stack component="ul" aria-label="Added files" sx={{ listStyle: 'none', p: 0, m: 0, mt: 0.5 }}>
          {files.map((f) => (
            <Stack key={f.id} component="li" direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{f.name}{f.key ? '' : ' · sending…'}</Typography>
              <Button size="small" color="inherit" aria-label={`Take off ${f.name}`} disabled={locked} onClick={() => onTakeOff(f)} sx={TAP}>Take off</Button>
            </Stack>
          ))}
        </Stack>
      )}
      <FormHelperText error={Boolean(problem)} role={problem ? 'alert' : undefined}>{problem ?? hint}</FormHelperText>
    </Box>
  );
}
