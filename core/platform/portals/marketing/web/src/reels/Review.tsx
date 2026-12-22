/** Before posting: what is wrong with the reel, and after posting: how the post it is linked to did. */
import { Form, FormSubmit, Stat, useApi, usePortal, useSchemaForm, Card } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { FormRecord, Loading, Problem, Status } from '../common.tsx';
import { checksPath, resultsPath, saveMeta, type Metrics, type Reel, type Report, type Results } from './api.ts';
import { linkPostSchema } from './schemas.ts';

export function Checks({ reel, locked, onSelect }: Readonly<{ reel: Reel; locked: boolean; onSelect: (clip: string) => void }>) {
  const { org } = usePortal();
  const report = useApi<Report>(locked ? null : checksPath(org.slug, reel.id));
  const r = report.data;
  return (
    <Stack spacing={2}>
      {locked && <Alert severity="warning">Save the timeline to check it. The check reads the saved version.</Alert>}
      {report.error && !r && <Problem error={report.error} retry={report.reload} />}
      {report.loading && !r && !locked && <Loading />}
      {r && (
        <>
          <Alert severity={r.errors > 0 ? 'error' : r.warnings > 0 ? 'warning' : 'success'}>
            {r.errors === 0 && r.warnings === 0 ? 'Nothing to fix. The reel is ready to export.' : `${r.errors} to fix, ${r.warnings} to look at.`}
          </Alert>
          <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }} aria-label="Issues">
            {r.issues.map((i, n) => (
              <Stack component="li" key={`${i.code}-${n}`} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                <Status value={i.level === 'error' ? 'failed' : 'pending'} />
                <Typography variant="body2" sx={{ flexGrow: 1 }}>{i.message}</Typography>
                {i.clip && <Button size="small" onClick={() => onSelect(i.clip!)}>Show the clip</Button>}
              </Stack>
            ))}
          </Stack>
          <Button onClick={report.reload}>Check again</Button>
        </>
      )}
    </Stack>
  );
}

const rate = (m: Metrics) => (m.rate === null ? '—' : `${m.rate}%`);

function Figures({ m, label }: Readonly<{ m: Metrics; label: string }>) {
  return (
    <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'repeat(2, 1fr)', sm: 'repeat(5, 1fr)' } }} aria-label={label}>
      <Stat label="Views" value={m.views} />
      <Stat label="Likes" value={m.likes} />
      <Stat label="Comments" value={m.comments} />
      <Stat label="Shares" value={m.shares} />
      <Stat label="Reaction rate" value={rate(m)} />
    </Box>
  );
}

export function ResultsPanel({ reel, onSaved }: Readonly<{ reel: Reel; onSaved: (r: Reel) => void }>) {
  const { org } = usePortal();
  const results = useApi<Results>(resultsPath(org.slug, reel.id));
  const form = useSchemaForm(linkPostSchema, {
    defaultValues: { post: String(reel.values.post ?? '') },
    onSubmit: async (v) => {
      onSaved((await saveMeta(org.slug, reel.id, { post: v.post })).reel);
      results.reload();
    },
  });
  const r = results.data;
  return (
    <Stack spacing={2}>
      <Form form={form} label="Post of this reel">
        <FormRecord name="post" module="posts" label="The post of this reel" none="Not posted yet" hint="Results come from the likes, views and comments the network reports for this post." />
        <div><FormSubmit>Link the post</FormSubmit></div>
      </Form>
      {results.error && !r && <Problem error={results.error} retry={results.reload} />}
      {r && !r.linked && <Typography variant="body2" color="text.secondary">Link the post this reel went out as, to see how it did.</Typography>}
      {r?.linked && (
        <>
          <Card title={r.post.title || 'The post'}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}><Status value={r.post.status} /><Typography variant="body2">{r.post.network ?? ''}</Typography></Stack>
          </Card>
          <Figures m={r.metrics} label="This reel" />
          {r.average ? (
            <>
              <Typography variant="subtitle2">Average of {r.others} other {r.others === 1 ? 'reel' : 'reels'}</Typography>
              <Figures m={r.average} label="Average" />
            </>
          ) : <Typography variant="body2" color="text.secondary">No other reel has results yet to compare with.</Typography>}
        </>
      )}
    </Stack>
  );
}
