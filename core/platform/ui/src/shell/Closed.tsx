/**
 * A portal that platform admins closed for a while (README "Portals that are closed"): everybody else gets a full
 * page with the message instead of the portal, platform admins a line above every page that others cannot come in.
 */
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { onClosed, request } from '../api.ts';
import { usePolling } from '../feedback/usePolling.ts';
import { dateTimeText } from '../i18n/formats.ts';
import { t } from '../i18n/texts.ts';
import type { Closed, Session } from '../types.ts';

/** How often a closed page looks by itself whether the portal is open again. */
const LOOK_MS = 60_000;

const heading = (closed: Closed, portal: string) => (closed.mode === 'coming-soon'
  ? t('{{portal}} is not open yet', { portal })
  : t('{{portal}} is closed for maintenance', { portal }));

/** Closed as soon as any answer of the server says so; `look` asks again, and `onOpen` runs when it is open. */
export function useClosed(onOpen: () => void) {
  const [closed, setClosed] = useState<Closed | null>(null);
  const [looking, setLooking] = useState(false);
  useEffect(() => onClosed(setClosed), []);
  const look = useCallback(async () => {
    setLooking(true);
    try {
      await request('/api/session');
      setClosed(null);
      onOpen();
    } catch {
      // Still closed (then the answer brought the newest message), or not reachable: the page stays.
    } finally {
      setLooking(false);
    }
  }, [onOpen]);
  usePolling(look, { intervalMs: LOOK_MS, enabled: closed !== null });
  return { closed, looking, look };
}

/** The whole screen, over what was open: text that somebody typed is still there when the portal opens again. */
export function ClosedPage({ closed, portal, looking, look }: Readonly<{ closed: Closed; portal: string; looking: boolean; look: () => void }>) {
  return (
    <Dialog open fullScreen aria-labelledby="closed-title" aria-describedby="closed-message">
      <Box sx={{ minHeight: '100%', display: 'grid', placeItems: 'center', p: 2 }}>
        <Stack spacing={1.5} sx={{ maxWidth: 480, width: '100%', alignItems: 'center', textAlign: 'center' }}>
          <Typography id="closed-title" variant="h1" sx={{ overflowWrap: 'anywhere' }}>{heading(closed, portal)}</Typography>
          <Typography id="closed-message" color="text.secondary" sx={{ overflowWrap: 'anywhere', whiteSpace: 'pre-line' }}>
            {closed.message.trim() || t('Please come back later. Nothing you saved is lost.')}
          </Typography>
          {closed.endsAt && <Typography variant="body2">{t('We expect to open again on {{when}}.', { when: dateTimeText(new Date(closed.endsAt)) })}</Typography>}
          <Button variant="contained" onClick={look} loading={looking} sx={{ minHeight: 44 }}>{t('Try again')}</Button>
        </Stack>
      </Box>
    </Dialog>
  );
}

/** Platform admins work on in a closed portal: this tells them that nobody else can. */
export function ClosedBanner({ session, portal }: Readonly<{ session: Session; portal: string }>) {
  const closed = session.portal.closed;
  if (!closed || (closed.endsAt && Date.parse(closed.endsAt) <= Date.now())) return null;
  return (
    <Alert severity="warning" role="status" sx={{ borderRadius: 0, flexShrink: 0 }}>
      {[
        `${heading(closed, portal)}.`,
        t('Only platform admins can open it.'),
        closed.endsAt && t('It opens by itself on {{when}}.', { when: dateTimeText(new Date(closed.endsAt)) }),
      ].filter(Boolean).join(' ')}
    </Alert>
  );
}
