import { t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useId, type ReactNode } from 'react';

/** Something that is only looked at or picked from, with nothing to save: a dialog with one way out. */
export function Viewer({ title, maxWidth = 'sm', onClose, children }: Readonly<{ title: string; maxWidth?: 'sm' | 'md'; onClose: () => void; children: ReactNode }>) {
  const small = useMediaQuery('(max-width:600px)');
  const id = useId();
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth={maxWidth} fullScreen={small} aria-labelledby={id}>
      <DialogTitle id={id} sx={{ overflowWrap: 'anywhere' }}>{title}</DialogTitle>
      <DialogContent dividers><Stack spacing={2.5}>{children}</Stack></DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>{t('Close')}</Button></DialogActions>
    </Dialog>
  );
}
