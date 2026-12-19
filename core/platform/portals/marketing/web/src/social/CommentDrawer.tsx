/** One comment with the post it is under, what was done with it, and hiding or deleting it at the network. */
import { canManage, DetailDrawer, formatValue, PanelSection, useApi, useConfirm, usePolling, usePortal, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { str } from '../api.ts';
import { Loading, networkName, Problem, Status, useRun } from '../common.tsx';
import { commentPath, moderate, when, type CommentInfo } from './api.ts';

const DID: Record<string, string> = { reply: 'Answer', 'private-reply': 'Direct message', hide: 'Hide', unhide: 'Show again', delete: 'Delete' };
const ASK = {
  hide: { title: 'Hide this comment?', message: 'Others no longer see it under your post. You can show it again.', confirmLabel: 'Hide' },
  unhide: { title: 'Show this comment again?', message: 'Everybody sees it under your post.', confirmLabel: 'Show' },
  delete: { title: 'Delete this comment at the network?', message: 'It is gone there for good.', confirmLabel: 'Delete', destructive: true },
};

export function CommentDrawer({ item, onClose, onDone }: Readonly<{ item: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const info = useApi<CommentInfo>(commentPath(org.slug, item.id));
  const d = info.data;
  const reload = () => {
    info.reload();
    onDone();
  };
  usePolling(reload, { intervalMs: 4000, enabled: d?.actions.some((a) => a.state === 'sending') ?? false });
  const act = async (what: keyof typeof ASK) => {
    if (await confirm(ASK[what])) await run(() => moderate(org.slug, item.id, what), 'Sent to the network.').then(reload);
  };
  const v = item.values;
  const hidden = v.visibility === 'hidden';
  const buttons = d?.connected && v.visibility !== 'deleted' && (
    <>
      {d.can?.hide && <Button disabled={busy} onClick={() => act(hidden ? 'unhide' : 'hide')}>{hidden ? 'Show again' : 'Hide at the network'}</Button>}
      {d.can?.remove && canManage(session, org) && <Button color="error" disabled={busy} onClick={() => act('delete')}>Delete at the network</Button>}
    </>
  );
  return (
    <DetailDrawer open onClose={onClose} title={str(v.author) || str(v.authorHandle) || 'Comment'} subtitle={[networkName(v.network), d?.account].filter(Boolean).join(' · ')} footer={buttons}>
      {!d && (info.error ? <Problem error={info.error} retry={info.reload} /> : <Loading />)}
      {d && (
        <Stack spacing={3}>
          {!d.connected && <Alert severity="info">Somebody wrote this down by hand, so nothing goes out to the network for it.</Alert>}
          <PanelSection title="Comment"><Typography sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{d.text || str(v.message)}</Typography></PanelSection>
          {d.post && (
            <PanelSection title="The post">
              {d.post.picture && <Box component="img" src={d.post.picture} alt="" loading="lazy" referrerPolicy="no-referrer" sx={{ display: 'block', maxWidth: '100%', maxHeight: 220, borderRadius: 1, mb: 1 }} />}
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{d.post.text || 'A post without words'}</Typography>
              <Typography variant="caption" color="text.secondary">{[when(d.post.at), d.post.likes !== null && `${formatValue(d.post.likes, 'number')} likes`, d.post.comments !== null && `${formatValue(d.post.comments, 'number')} comments`].filter(Boolean).join(' · ')}</Typography>
              {d.post.url && <Link href={d.post.url} target="_blank" rel="noopener noreferrer" sx={{ display: 'block' }}>Open the post</Link>}
            </PanelSection>
          )}
          {d.decided && d.decided !== 'answer' && <PanelSection title="Automatic replies"><Typography variant="body2">{d.decided}</Typography></PanelSection>}
          <PanelSection title="What was done">
            {d.actions.length === 0 && <Typography variant="body2" color="text.secondary">Nothing yet.</Typography>}
            {d.actions.map((a) => (
              <Stack key={a.id} spacing={0.5} sx={{ mb: 1.5 }}>
                <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                  <Typography variant="body2" sx={{ fontWeight: 600 }}>{DID[a.kind]}</Typography>
                  <Status value={a.state} />
                  <Typography variant="caption" color="text.secondary">{when(a.sent ?? a.due)}</Typography>
                </Stack>
                {a.text && <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{a.text}</Typography>}
                {a.error && <Typography variant="body2" color="error">{a.error}</Typography>}
              </Stack>
            ))}
          </PanelSection>
        </Stack>
      )}
    </DetailDrawer>
  );
}
