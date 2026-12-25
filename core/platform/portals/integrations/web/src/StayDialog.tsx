/** The drawers with a form that stay open to show what came of it: a test, an upload, a request. */
import { FormProblem, FormScope, t, useDiscardGuard, type AnyForm } from '@dashapp/platform-ui';
import { Alert, Box, Button, Drawer, Link, Stack, Typography } from '@mui/material';
import { useId, type FormEvent, type ReactNode } from 'react';

const WIDTHS = { xs: 480, sm: 560 };

type Props = Readonly<{
  form: AnyForm;
  title: ReactNode;
  submitLabel: string;
  busyLabel: string;
  /** The button that leaves. */
  closeLabel?: string;
  /** Nothing is left to send. */
  done?: boolean;
  /** Something else than the form is at work. */
  busy?: boolean;
  /** Other buttons, before the one that sends. */
  actions?: ReactNode;
  maxWidth?: 'xs' | 'sm';
  onClose: () => void;
  children: ReactNode;
}>;

export function StayDialog({ form, title, submitLabel, busyLabel, closeLabel = t('Close'), done, busy, actions, maxWidth = 'xs', onClose, children }: Props) {
  const id = useId();
  const guard = useDiscardGuard(onClose);
  const waiting = form.busy || Boolean(busy);
  const close = () => { if (!waiting) void guard.close(); };
  // Sent: what was typed is with the server, so leaving loses nothing.
  const send = async (event: FormEvent) => { if (await form.submit(event) === null) guard.saved(); };
  return (
    <FormScope value={form}>
      <Drawer anchor="right" open onClose={close} sx={{ zIndex: (theme) => theme.zIndex.modal }} slotProps={{ paper: { role: 'dialog', 'aria-modal': true, 'aria-labelledby': id, sx: { width: '100%', maxWidth: WIDTHS[maxWidth] } } as object }}>
        <Box component="form" noValidate onSubmit={(event: FormEvent) => void send(event)} {...guard.watch} sx={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0 }}>
          <Box id={id} sx={{ px: { xs: 2, sm: 3 }, py: 1.5, borderBottom: 1, borderColor: 'divider', flexShrink: 0, overflowWrap: 'anywhere' }}>
            {typeof title === 'string' ? <Typography variant="h2" component="h2">{title}</Typography> : title}
          </Box>
          <Stack spacing={2} sx={{ flex: 1, minHeight: 0, overflowY: 'auto', p: { xs: 2, sm: 3 }, '& > *': { flexShrink: 0 } }}>
            {children}
            <FormProblem problem={form.problem} />
          </Stack>
          <Stack direction="row" sx={{ px: { xs: 2, sm: 3 }, py: 1.5, gap: 1, justifyContent: 'flex-end', flexWrap: 'wrap', borderTop: 1, borderColor: 'divider', flexShrink: 0 }}>
            <Button color="inherit" onClick={close} disabled={waiting}>{closeLabel}</Button>
            {actions}
            {!done && <Button type="submit" variant="contained" disabled={waiting}>{form.busy ? busyLabel : submitLabel}</Button>}
          </Stack>
        </Box>
      </Drawer>
    </FormScope>
  );
}

/** What the provider said, with where to see it. */
export function Said({ ok, message, href, link }: Readonly<{ ok: boolean; message: string; href?: string | null; link?: string }>) {
  return (
    <Alert severity={ok ? 'success' : 'error'} sx={{ overflowWrap: 'anywhere' }}>
      {message} {href && <Link href={href} target="_blank" rel="noopener noreferrer">{link ?? href}</Link>}
    </Alert>
  );
}
