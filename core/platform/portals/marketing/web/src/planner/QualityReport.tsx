/** How good the posts are that are not out yet: the average, the weak spots, and which ones to improve first. */
import { Card, DetailDrawer, formatDateTime, notifySuccess, notifyWarning, ScoreRing, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Loading, networkName, plural, Problem, useRun } from '../common.tsx';
import { checkPosts, qualityPath, type Average, type QualityFigures } from './api.ts';
import { bulkText } from './rules.ts';

const Averages = ({ title, rows, of }: Readonly<{ title: string; rows: Average[]; of: number }>) => (
  <Card title={title}>
    <Stack component="ul" spacing={0.5} sx={{ m: 0, pl: 2.5 }}>
      {rows.map((r) => <Typography key={r.name} component="li" variant="body2">{r.name}: {r.average} of {of}, {plural(r.posts, 'post', 'posts')}</Typography>)}
    </Stack>
  </Card>
);

export function QualityReport({ onClose, onOpen, onChanged }: Readonly<{ onClose: () => void; onOpen: (id: string) => void; onChanged: () => void }>) {
  const { org } = usePortal();
  const report = useApi<QualityFigures>(qualityPath(org.slug));
  const [busy, run] = useRun();
  const r = report.data;
  const check = async (ids: string[]) => {
    await run(async () => {
      const a = await checkPosts(org.slug, ids);
      (a.failed > 0 ? notifyWarning : notifySuccess)(bulkText(a, 'checked'));
      report.reload();
      onChanged();
    });
  };
  return (
    <DetailDrawer open onClose={onClose} title="Quality of planned posts" subtitle="Drafts and posts that are waiting or planned, by their last AI check">
      {!r && (report.error ? <Problem error={report.error} retry={report.reload} /> : <Loading />)}
      {r && (
        <Stack spacing={2}>
          {r.average === null
            ? <Typography variant="body2">No post was checked since its last change.</Typography>
            : (
              <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
                <ScoreRing score={Math.round(r.average)} size={56} label="Average quality" />
                <Typography variant="body2">{plural(r.checked, 'post', 'posts')} checked, {r.low} below the {r.minScore} you ask for.</Typography>
              </Stack>
            )}
          {r.unchecked > 0 && (
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography variant="body2" sx={{ flex: 1 }}>{plural(r.unchecked, 'post needs', 'posts need')} a check.</Typography>
              <Button variant="outlined" disabled={busy} onClick={() => void check(r.checkNext)}>{busy ? 'Checking…' : `Check ${r.checkNext.length} now`}</Button>
            </Stack>
          )}
          {r.improveFirst.length > 0 && (
            <Card title="Improve these first">
              <Stack spacing={1}>
                {r.improveFirst.map((p) => (
                  <Stack key={p.id} direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
                    <ScoreRing score={p.score} label={`Quality of ${p.title}`} />
                    <Stack sx={{ flex: 1, minWidth: 0 }}>
                      <Typography variant="body1" sx={{ overflowWrap: 'anywhere' }}>{p.title}</Typography>
                      <Typography variant="body2" color="text.secondary">{networkName(p.network)}{p.scheduledAt ? `, ${formatDateTime(p.scheduledAt)}` : ''}{p.weakest ? `. ${p.weakest.name}: ${p.weakest.reason}` : ''}</Typography>
                    </Stack>
                    <Button size="small" aria-label={`Open ${p.title}`} onClick={() => onOpen(p.id)}>Open</Button>
                  </Stack>
                ))}
              </Stack>
            </Card>
          )}
          {r.byParameter.length > 0 && <Averages title="By what the AI checks" rows={r.byParameter} of={10} />}
          {r.byNetwork.length > 0 && <Averages title="By network" rows={r.byNetwork.map((n) => ({ ...n, name: networkName(n.name) }))} of={100} />}
        </Stack>
      )}
    </DetailDrawer>
  );
}
