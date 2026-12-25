/**
 * One bell in every portal: what a person should know from all of them, and a page with the whole list. The Employee
 * portal keeps the notices; this portal's server passes them on (`engine/src/bell.rs`).
 */
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import LinearProgress from '@mui/material/LinearProgress';
import Alert from '@mui/material/Alert';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { errorMessage, orgApi, request, useApi } from '../api.ts';
import { sectionPath, usePortal } from '../context.ts';
import { notifyError } from '../feedback/notify.tsx';
import { formatDateTime } from '../format.ts';
import { t } from '../i18n/texts.ts';
import { SectionHeader } from '../sections/SectionHeader.tsx';
import { NoticeBell, noticesChanged, useNoticesChanged, type Notice, type NoticeFeed } from './NoticeBell.tsx';

/** The page of every portal with all notices; no section of a portal has this name. */
export const BELL_SECTION = 'my-notifications';

const bellPath = (org: string) => `${orgApi(org)}/bell`;
const readBell = (org: string, id?: string) => request<NoticeFeed>(`${bellPath(org)}/read`, { method: 'POST', body: id ? { id } : {} });

export function Bell() {
  const { org } = usePortal();
  return (
    <NoticeBell<NoticeFeed>
      path={bellPath(org.slug)}
      read={(feed) => feed}
      onSeen={() => readBell(org.slug)}
      onOpen={(n) => readBell(org.slug, n.id)}
      page={sectionPath(org.slug, BELL_SECTION)}
    />
  );
}

export function BellPage() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<NoticeFeed>(bellPath(org.slug));
  const [busy, setBusy] = useState(false);
  useNoticesChanged(reload);
  const read = async (notice?: Notice) => {
    setBusy(true);
    try {
      await readBell(org.slug, notice?.id);
      noticesChanged();
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  const unread = data?.unread ?? 0;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={t('Notifications')} level={1}
        description={t('What all portals of the organization have to tell you, the newest first.')}
        actions={unread > 0 && <Button size="small" disabled={busy} onClick={() => void read()}>{t('Mark all as seen')}</Button>}
      />
      {error && <Alert severity="error" action={<Button color="inherit" onClick={reload}>{t('Retry')}</Button>}>{error.message}</Alert>}
      {!data && !error && <LinearProgress aria-label={t('Loading')} />}
      {data?.items.length === 0 && <Typography color="text.secondary">{t('Nothing new. Notifications appear here by themselves.')}</Typography>}
      {!!data?.items.length && (
        <Card variant="outlined" component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {data.items.map((n) => (
            <Stack key={n.id} component="li" direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center', px: 2, py: 1.25, '& + &': { borderTop: 1, borderColor: 'divider' } }}>
              <Stack sx={{ flexGrow: 1, minWidth: 220 }}>
                <Link href={n.href} underline="hover" onClick={() => n.unread && void read(n)} sx={{ fontWeight: n.unread ? 650 : 400, overflowWrap: 'anywhere' }}>{n.unread ? t('{{title}} (new)', { title: n.title }) : n.title}</Link>
                <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{[n.detail, formatDateTime(n.at)].filter(Boolean).join(' · ')}</Typography>
              </Stack>
              {n.unread && <Button size="small" color="inherit" disabled={busy} onClick={() => void read(n)}>{t('Mark as seen')}</Button>}
            </Stack>
          ))}
        </Card>
      )}
    </Stack>
  );
}
