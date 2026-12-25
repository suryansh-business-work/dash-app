import Close from '@mui/icons-material/Close';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Drawer from '@mui/material/Drawer';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useId, useRef, type FormEvent, type ReactNode } from 'react';
import { t } from '../i18n/texts.ts';
import { useScrollStop } from '../kit/ScrollBox.tsx';
import { useDiscardGuard } from './discard.ts';

const WIDTHS = { xs: 480, sm: 560, md: 760, lg: 960 };

export type FormDrawerProps = Readonly<{
  title: ReactNode;
  width?: keyof typeof WIDTHS;
  onClose: () => void;
  onSubmit: (event: FormEvent) => void;
  /** While saving: the drawer stays open. */
  busy?: boolean;
  /** The values differ from the ones the form opened with. */
  changed?: boolean;
  /** `null`: no Cancel button (a record that is only read). */
  cancelLabel?: string | null;
  /** The button that saves, beside Cancel. */
  actions?: ReactNode;
  children: ReactNode;
}>;

/** The part that scrolls; its own component, so it mounts inside the drawer's portal. */
function Body({ titleId, children }: Readonly<{ titleId: string; children: ReactNode }>) {
  const ref = useRef<HTMLDivElement>(null);
  const stop = useScrollStop(ref);
  return (
    <Box
      ref={ref} {...(stop && { role: 'group', tabIndex: 0, 'aria-labelledby': titleId })}
      sx={{ flex: 1, minHeight: 0, overflowY: 'auto', p: { xs: 2, sm: 3 }, '&:focus-visible': { outlineOffset: -2 } }}
    >
      {children}
    </Box>
  );
}

/**
 * The panel every add and edit form opens in: from the right, full width on phones, the title above and the buttons
 * below the part that scrolls. Escape, the backdrop, Close and Cancel ask first when something was filled in.
 */
export function FormDrawer({ title, width = 'sm', onClose, onSubmit, busy, changed, cancelLabel = t('Cancel'), actions, children }: FormDrawerProps) {
  const id = useId();
  const guard = useDiscardGuard(onClose, changed);
  const close = () => { if (!busy) void guard.close(); };
  return (
    <Drawer anchor="right" open onClose={close} sx={{ zIndex: (theme) => theme.zIndex.modal }} slotProps={{ paper: { ref: guard.host, role: 'dialog', 'aria-modal': true, 'aria-labelledby': `${id}-title`, sx: { width: '100%', maxWidth: WIDTHS[width] } } as object }}>
      <Box component="form" noValidate onSubmit={(event: FormEvent) => { event.stopPropagation(); onSubmit(event); }} {...guard.watch} sx={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0 }}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', px: { xs: 2, sm: 3 }, py: 1, borderBottom: 1, borderColor: 'divider', flexShrink: 0 }}>
          <Typography id={`${id}-title`} variant="h2" component="h2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{title}</Typography>
          <IconButton aria-label={t('Close')} onClick={close} disabled={busy}><Close fontSize="small" /></IconButton>
        </Stack>
        <Body titleId={`${id}-title`}>{children}</Body>
        {(cancelLabel !== null || actions) && (
          <Stack direction="row" sx={{ px: { xs: 2, sm: 3 }, py: 1.5, gap: 1, justifyContent: 'flex-end', flexWrap: 'wrap', borderTop: 1, borderColor: 'divider', flexShrink: 0 }}>
            {cancelLabel !== null && <Button color="inherit" onClick={close} disabled={busy}>{cancelLabel}</Button>}
            {actions}
          </Stack>
        )}
      </Box>
    </Drawer>
  );
}
