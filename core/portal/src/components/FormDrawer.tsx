import Close from '@mui/icons-material/Close';
import { Box, Button, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, Drawer, IconButton, Stack, Typography } from '@mui/material';
import { useEffect, useId, useRef, useState, type FormEvent, type MouseEvent, type ReactNode } from 'react';

const WIDTHS = { sm: 560, md: 760 };

type Props = Readonly<{
  title: ReactNode;
  open?: boolean;
  width?: keyof typeof WIDTHS;
  onClose: () => void;
  /** Left out when what is inside has its own form. */
  onSubmit?: (event: FormEvent) => void;
  /** The browser checks the fields before it sends them. */
  validate?: boolean;
  /** While saving: the drawer stays open. */
  busy?: boolean;
  /** The values differ from the ones the form opened with. */
  changed?: boolean;
  /** Also ask before closing once anything was typed or picked; off where `changed` alone knows. */
  trackInput?: boolean;
  cancelLabel?: string;
  /** The button that saves, beside Cancel. */
  actions?: ReactNode;
  children: ReactNode;
}>;

/**
 * The panel every add and edit form opens in: from the right, full width on phones, the title above and the buttons
 * below the part that scrolls. Escape, the backdrop, Close and Cancel ask first when something was filled in.
 */
export function FormDrawer({ title, open = true, width = 'sm', onClose, onSubmit, validate, busy, changed = false, trackInput = true, cancelLabel = 'Cancel', actions, children }: Props) {
  const id = useId();
  const touched = useRef(false);
  const [asking, setAsking] = useState(false);
  const dirty = open && (changed || touched.current);
  const unsaved = useRef(changed);
  unsaved.current = changed;

  useEffect(() => {
    if (!open) {
      touched.current = false;
      return;
    }
    const warn = (event: BeforeUnloadEvent) => { if (unsaved.current || touched.current) event.preventDefault(); };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [open]);

  const close = () => {
    if (busy) return;
    if (changed || touched.current) setAsking(true);
    else onClose();
  };
  const watch = trackInput ? {
    // Only what is inside: a panel opened above this one bubbles here too (React follows the tree, not the page).
    onChange: (event: FormEvent) => { if (event.currentTarget.contains(event.target as Node)) touched.current = true; },
    // A choice from a list: lists and menus are pop-ups outside.
    onClick: (event: MouseEvent) => { if ((event.target as Element).closest('[role="option"]')) touched.current = true; },
  } : {};
  const form = onSubmit
    ? { component: 'form' as const, noValidate: !validate, onSubmit: (event: FormEvent) => { event.stopPropagation(); onSubmit(event); } }
    : {};

  return (
    <>
      <Drawer anchor="right" open={open} onClose={close} sx={{ zIndex: (theme) => theme.zIndex.modal }} slotProps={{ paper: { role: 'dialog', 'aria-modal': true, 'aria-labelledby': `${id}-title`, sx: { width: '100%', maxWidth: WIDTHS[width] } } as object }}>
        <Box {...form} {...watch} sx={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0 }}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', px: { xs: 2, sm: 3 }, py: 1, borderBottom: 1, borderColor: 'divider', flexShrink: 0 }}>
            <Typography id={`${id}-title`} variant="h6" component="h2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{title}</Typography>
            <IconButton aria-label="Close" onClick={close} disabled={busy}><Close fontSize="small" /></IconButton>
          </Stack>
          <Box sx={{ flex: 1, minHeight: 0, overflowY: 'auto', p: { xs: 2, sm: 3 } }}>{children}</Box>
          <Stack direction="row" sx={{ px: { xs: 2, sm: 3 }, py: 1.5, gap: 1, justifyContent: 'flex-end', flexWrap: 'wrap', borderTop: 1, borderColor: 'divider', flexShrink: 0 }}>
            <Button color="inherit" onClick={close} disabled={busy}>{cancelLabel}</Button>
            {actions}
          </Stack>
        </Box>
      </Drawer>
      <Dialog open={asking && dirty} onClose={() => setAsking(false)} maxWidth="xs" fullWidth aria-labelledby={`${id}-discard`}>
        <DialogTitle id={`${id}-discard`}>Close without saving?</DialogTitle>
        <DialogContent><DialogContentText>What you filled in will be lost. Are you sure you want to close?</DialogContentText></DialogContent>
        <DialogActions>
          <Button onClick={() => setAsking(false)} autoFocus>No, keep editing</Button>
          <Button variant="contained" color="error" onClick={() => { setAsking(false); touched.current = false; onClose(); }}>Yes, close</Button>
        </DialogActions>
      </Dialog>
    </>
  );
}
