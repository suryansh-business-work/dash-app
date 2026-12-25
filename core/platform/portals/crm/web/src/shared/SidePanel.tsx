import { t, useDiscardGuard } from '@dashapp/platform-ui';
import Close from '@mui/icons-material/Close';
import Box from '@mui/material/Box';
import Drawer from '@mui/material/Drawer';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useId, type ReactNode } from 'react';

/**
 * A drawer for work that has forms of its own inside, which `FormDrawer` (itself a form) cannot hold. Closing asks first
 * when something was typed; `saved` says that what was typed is kept now.
 */
export function SidePanel({ title, onClose, children }: Readonly<{ title: ReactNode; onClose: () => void; children: (saved: () => void) => ReactNode }>) {
  const id = useId();
  const guard = useDiscardGuard(onClose);
  return (
    <Drawer anchor="right" open onClose={() => void guard.close()} sx={{ zIndex: (theme) => theme.zIndex.modal }} slotProps={{ paper: { role: 'dialog', 'aria-modal': true, 'aria-labelledby': id, sx: { width: '100%', maxWidth: 760 } } as object }}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', px: { xs: 2, sm: 3 }, py: 1, borderBottom: 1, borderColor: 'divider', flexShrink: 0 }}>
        <Typography id={id} variant="h2" component="h2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{title}</Typography>
        <IconButton aria-label={t('Close')} onClick={() => void guard.close()}><Close fontSize="small" /></IconButton>
      </Stack>
      <Box {...guard.watch} sx={{ flex: 1, minHeight: 0, overflowY: 'auto', p: { xs: 2, sm: 3 } }}>{children(guard.saved)}</Box>
    </Drawer>
  );
}
