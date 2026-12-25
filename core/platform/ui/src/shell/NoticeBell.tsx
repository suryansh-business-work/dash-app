import DoneAll from '@mui/icons-material/DoneAll';
import Notifications from '@mui/icons-material/NotificationsOutlined';
import Alert from '@mui/material/Alert';
import Badge from '@mui/material/Badge';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import List from '@mui/material/List';
import ListItemButton from '@mui/material/ListItemButton';
import Popover from '@mui/material/Popover';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type ComponentType } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { errorMessage, useApi } from '../api.ts';
import { notifyError } from '../feedback/notify.tsx';
import { usePolling } from '../feedback/usePolling.ts';
import { formatDateTime } from '../format.ts';
import { t } from '../i18n/texts.ts';
import { tokens } from '../theme.ts';

/** One line of the bell. `href` is a page of this portal (`/o/acme/posts`) or a whole address (another portal's page). */
export type Notice = { id: string; title: string; detail?: string; at: string; unread: boolean; href: string };
export type NoticeFeed = { items: Notice[]; unread: number };

type Props<T> = Readonly<{
  /** The portal's own route that answers with the person's notices. */
  path: string;
  /** What the bell shows of that answer, the newest first. */
  read: (answer: T) => NoticeFeed;
  /** Marks everything the person was shown as seen; `answer` is what the panel was showing. */
  onSeen: (answer: T) => Promise<unknown>;
  /** Marks one notice as seen when the person opens it. Without it, opening one leaves it as it is. */
  onOpen?: (notice: Notice) => Promise<unknown>;
  /** The page with all of them. */
  page: string;
  /** What this bell tells and its picture, when it stands beside the bell of all portals. */
  name?: string;
  icon?: ComponentType<{ fontSize?: 'small' }>;
}>;

/** Notices the panel shows; the page has the rest. */
const SHOWN = 8;
/** The bell counts no further; above it stands "99+". */
const COUNTED = 99;
const EVERY_MS = 60_000;
const CHANGED = 'dashapp:notices';

/** Tells the bell and the page of notices that some were read, so that both load them again. */
export function noticesChanged(): void {
  window.dispatchEvent(new Event(CHANGED));
}

/** Runs `reload` when notices were read somewhere else on the screen (the bell, or the page). */
export function useNoticesChanged(reload: () => void): void {
  useEffect(() => {
    window.addEventListener(CHANGED, reload);
    return () => window.removeEventListener(CHANGED, reload);
  }, [reload]);
}

/** A page of this portal opens inside the app, an address somewhere else as a link of its own. */
function linkTo(href: string): { component: typeof RouterLink; to: string } | { component: 'a'; href: string } {
  const url = new URL(href, window.location.origin);
  return url.origin === window.location.origin
    ? { component: RouterLink, to: `${url.pathname}${url.search}${url.hash}` }
    : { component: 'a', href: url.href };
}

/**
 * The bell of the header: how many notices are new, and a panel with the latest ones. A portal puts it there with the
 * `header` entry of its `custom` pages. It looks for new ones every minute while the tab is visible.
 */
export function NoticeBell<T>({ path, read, onSeen, onOpen, page, name = t('Notifications'), icon: Icon = Notifications }: Props<T>) {
  const { data, error, reload } = useApi<T>(path);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [busy, setBusy] = useState(false);
  usePolling(reload, { intervalMs: EVERY_MS });
  useNoticesChanged(reload);

  const { items, unread } = data ? read(data) : { items: [], unread: 0 };
  // What is seen on the bell must stand in its name in the same form, for people who speak to the screen.
  const count = unread > COUNTED ? `${COUNTED}+` : String(unread);
  const label = unread === 0 ? name : t('{{name}}, {{count}} new', { name, count });
  const close = () => setAnchor(null);
  const save = async (work: Promise<unknown>) => {
    setBusy(true);
    try {
      await work;
      noticesChanged();
    } catch (err) {
      notifyError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };
  const open = (notice: Notice) => {
    close();
    if (notice.unread && onOpen) void save(onOpen(notice));
  };

  return (
    <>
      <Tooltip title={label}>
        <IconButton aria-label={label} aria-haspopup="dialog" aria-expanded={!!anchor} onClick={(event) => setAnchor(event.currentTarget)}>
          {/* No badge at all without new ones: an empty one keeps its last number in the page, unseen. */}
          {unread === 0 ? <Icon fontSize="small" /> : <Badge badgeContent={count} color="error"><Icon fontSize="small" /></Badge>}
        </IconButton>
      </Tooltip>
      <Popover
        open={!!anchor} anchorEl={anchor} onClose={close}
        slotProps={{ paper: { variant: 'outlined', role: 'dialog', 'aria-label': name, sx: { width: 400, maxWidth: 'calc(100% - 16px)', maxHeight: '70vh', display: 'flex', flexDirection: 'column' } } }}
        anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }} transformOrigin={{ vertical: 'top', horizontal: 'right' }}
      >
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap', px: 2, py: 1, borderBottom: 1, borderColor: 'divider' }}>
          <Typography variant="h2" sx={{ flexGrow: 1, fontSize: '1rem' }}>{name}</Typography>
          {data && unread > 0 && <Button size="small" color="inherit" startIcon={<DoneAll />} disabled={busy} onClick={() => void save(onSeen(data))}>{t('Mark all as seen')}</Button>}
        </Box>
        <Box sx={{ overflowY: 'auto', minHeight: 0 }}>
          {error && <Alert severity="error" sx={{ m: 1 }} action={<Button color="inherit" onClick={reload}>{t('Retry')}</Button>}>{error.message}</Alert>}
          {!error && items.length === 0 && <Typography color="text.secondary" sx={{ px: 2, py: 3, textAlign: 'center' }}>{data ? t('Nothing new. Notifications appear here by themselves.') : t('Loading')}</Typography>}
          <List disablePadding>
            {items.slice(0, SHOWN).map((n) => (
              <li key={n.id}>
                <ListItemButton {...linkTo(n.href)} onClick={() => open(n)} sx={{ gap: 1.25, alignItems: 'flex-start', px: 2, py: 1 }}>
                  <Box aria-hidden sx={{ width: 8, height: 8, mt: 1, flexShrink: 0, borderRadius: '50%', bgcolor: n.unread ? tokens.accent : 'transparent' }} />
                  <Box sx={{ minWidth: 0 }}>
                    <Typography variant="body2" sx={{ fontWeight: n.unread ? 650 : 400, overflowWrap: 'anywhere' }}>{n.unread ? t('{{title}} (new)', { title: n.title }) : n.title}</Typography>
                    <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{[n.detail, formatDateTime(n.at)].filter(Boolean).join(' · ')}</Typography>
                  </Box>
                </ListItemButton>
              </li>
            ))}
          </List>
        </Box>
        <Button component={RouterLink} to={page} onClick={close} color="inherit" sx={{ borderTop: 1, borderColor: 'divider', borderRadius: 0, flexShrink: 0 }}>{t('See all notifications')}</Button>
      </Popover>
    </>
  );
}
