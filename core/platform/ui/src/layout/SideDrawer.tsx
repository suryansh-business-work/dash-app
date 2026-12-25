import Close from '@mui/icons-material/Close';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Divider from '@mui/material/Divider';
import Drawer from '@mui/material/Drawer';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useTheme } from '@mui/material/styles';
import { Component, useEffect, useId, useRef, type ErrorInfo, type KeyboardEvent, type ReactNode } from 'react';
import { failedComponent, reportError } from '../feedback/errorReports.ts';
import { t } from '../i18n/texts.ts';
import { useScrollStop } from '../kit/ScrollBox.tsx';
import { useDiscardGuard } from './discard.ts';

/** Catches a render error inside a panel so one broken drawer never blanks the page. */
export class PanelBoundary extends Component<{ children: ReactNode; onReset?: () => void }, { error: Error | null }> {
  override state: { error: Error | null } = { error: null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  override componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('Panel failed to render', error, info.componentStack);
    reportError(error, failedComponent(info.componentStack));
  }
  override render() {
    if (!this.state.error) return this.props.children;
    return (
      <Alert severity="error" action={<Button color="inherit" size="small" onClick={() => { this.setState({ error: null }); this.props.onReset?.(); }}>{t('Try again')}</Button>}>
        {t('This panel could not be shown: {{message}}', { message: this.state.error.message })}
      </Alert>
    );
  }
}

type HeaderProps = Readonly<{ title: ReactNode; titleId: string; subtitle?: ReactNode; actions?: ReactNode; onClose: () => void }>;

function DrawerHeader({ title, titleId, subtitle, actions, onClose }: HeaderProps) {
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', px: { xs: 2, sm: 3 }, py: 1, borderBottom: 1, borderColor: 'divider', flexShrink: 0 }}>
      <Box sx={{ flexGrow: 1, minWidth: 0 }}>
        <Typography id={titleId} variant="h2" component="h2" noWrap>{title}</Typography>
        {subtitle && <Typography variant="caption" color="text.secondary" component="div" noWrap>{subtitle}</Typography>}
      </Box>
      {actions}
      <IconButton aria-label={t('Close')} onClick={onClose}><Close fontSize="small" /></IconButton>
    </Stack>
  );
}

export type ShiftingDrawerProps = Readonly<{
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  subtitle?: ReactNode;
  /** Buttons beside Close ("New conversation"). */
  actions?: ReactNode;
  /** Width on wide screens (default 420). */
  width?: number;
  /** What the drawer shows. */
  panel: ReactNode;
  /** The page, which moves aside while the drawer is open. */
  children: ReactNode;
}>;

/**
 * A right-hand drawer that stays open beside the page (Ask AI): on wide screens the page shifts left by the drawer's
 * width so both stay usable; on phones it covers the page like a dialog. Escape closes it; focus moves into it when
 * it opens and back to what opened it when it closes.
 */
export function ShiftingDrawer({ open, onClose, title, subtitle, actions, width = 420, panel, children }: ShiftingDrawerProps) {
  const theme = useTheme();
  const wide = useMediaQuery(theme.breakpoints.up('md'), { noSsr: true });
  const titleId = useId();
  const paper = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open || !wide) return undefined;
    const opener = document.activeElement as HTMLElement;
    const frame = requestAnimationFrame(() => paper.current!.focus());
    return () => {
      cancelAnimationFrame(frame);
      if (opener.isConnected) opener.focus();
    };
  }, [open, wide]);

  const body = (
    <Box sx={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0 }}>
      <DrawerHeader title={title} titleId={titleId} subtitle={subtitle} actions={actions} onClose={onClose} />
      <Box sx={{ flex: 1, minHeight: 0, overflowY: 'auto' }}><PanelBoundary>{panel}</PanelBoundary></Box>
    </Box>
  );

  return (
    <Box sx={{ position: 'relative', minWidth: 0 }}>
      <Box sx={{ mr: open && wide ? `${width}px` : 0, transition: theme.transitions.create('margin', { duration: theme.transitions.duration.shorter }), minWidth: 0 }}>
        {children}
      </Box>
      {wide ? (
        <Drawer
          variant="persistent"
          anchor="right"
          open={open}
          slotProps={{
            paper: {
              ref: paper,
              tabIndex: -1,
              role: 'complementary',
              'aria-labelledby': titleId,
              onKeyDown: (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); },
              sx: { width, top: 48, height: 'calc(100% - 48px)', borderLeft: 1, borderColor: 'divider', outline: 'none' },
            } as object,
          }}
        >
          {body}
        </Drawer>
      ) : (
        <Drawer anchor="right" open={open} onClose={onClose} slotProps={{ paper: { sx: { width: '100%', maxWidth: width }, 'aria-labelledby': titleId } as object }}>
          {body}
        </Drawer>
      )}
    </Box>
  );
}

export type DetailDrawerProps = Readonly<{
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  subtitle?: ReactNode;
  /** Beside Close. */
  actions?: ReactNode;
  /** The buttons at the bottom ("Reject", "Add to CRM"). */
  footer?: ReactNode;
  /** `sm` (600 px, default), `md` (900 px) or a number of pixels. */
  width?: 'sm' | 'md' | number;
  children: ReactNode;
}>;

/** The part of a drawer that scrolls: a tab stop named after the drawer while there is nothing inside to tab to. */
function DrawerBody({ titleId, children }: Readonly<{ titleId: string; children: ReactNode }>) {
  const ref = useRef<HTMLDivElement>(null);
  const stop = useScrollStop(ref);
  return (
    <Box
      ref={ref} {...(stop && { role: 'group', tabIndex: 0, 'aria-labelledby': titleId })}
      sx={{ flex: 1, minHeight: 0, overflowY: 'auto', p: { xs: 2, sm: 3 }, '&:focus-visible': { outlineOffset: -2 } }}
    >
      <PanelBoundary>{children}</PanelBoundary>
    </Box>
  );
}

/** A record's details over the page from the right (a research candidate, a job): header, body, footer actions. */
export function DetailDrawer({ open, onClose, title, subtitle, actions, footer, width = 'sm', children }: DetailDrawerProps) {
  const titleId = useId();
  const px = typeof width === 'number' ? width : width === 'md' ? 900 : 600;
  // Forms inside a panel keep what was typed too.
  const guard = useDiscardGuard(onClose);
  return (
    <Drawer
      anchor="right" open={open} onClose={() => void guard.close()}
      onChange={(event) => { const target = event.target as Element; if (target.closest('form') && event.currentTarget.contains(target)) guard.touch(); }}
      onSubmit={guard.saved} slotProps={{ paper: { ref: guard.host, sx: { width: '100%', maxWidth: px, display: 'flex', flexDirection: 'column' }, role: 'dialog', 'aria-labelledby': titleId } as object }}>
      <DrawerHeader title={title} titleId={titleId} subtitle={subtitle} actions={actions} onClose={() => void guard.close()} />
      <DrawerBody titleId={titleId}>{children}</DrawerBody>
      {footer && (
        <>
          <Divider />
          <Stack direction="row" spacing={1} sx={{ px: { xs: 2, sm: 3 }, py: 1.5, justifyContent: 'flex-end', flexShrink: 0, flexWrap: 'wrap', gap: 1 }}>{footer}</Stack>
        </>
      )}
    </Drawer>
  );
}

/** A titled block inside a drawer or a tab. */
export function PanelSection({ title, action, children }: Readonly<{ title: string; action?: ReactNode; children: ReactNode }>) {
  return (
    <Box component="section" sx={{ '& + &': { mt: 2 } }}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', mb: 0.75 }}>
        <Typography variant="subtitle2" component="h3" sx={{ flexGrow: 1 }}>{title}</Typography>
        {action}
      </Stack>
      {children}
    </Box>
  );
}
