/** How a recorded conversation went: what is counted from its lines, and the AI's review with scores a manager can correct. */
import { formatDateTime, FormDialog, FormNumber, FormText, notifyError, notifySuccess, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Loading, message, Problem, Rows, Stats } from '../common.tsx';
import { clockText, correctScore, reviewPath, writeReview, type Reviewed, type ReviewPage, type ReviewScore } from './api.ts';
import { correctionSchema } from './schemas.ts';

function Points({ title, points }: Readonly<{ title: string; points: string[] }>) {
  if (points.length === 0) return null;
  return (
    <Box>
      <Typography variant="subtitle2">{title}</Typography>
      <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{points.map((p) => <Typography component="li" variant="body2" key={p}>{p}</Typography>)}</Box>
    </Box>
  );
}

function Correct({ id, score, label, onClose, onSaved }: Readonly<{ id: string; score: ReviewScore; label: string; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const save = async (value: number | null, why: string) => {
    await correctScore(org.slug, id, { criterion: score.criterion, score: value, why });
    notifySuccess('Score saved.');
    onSaved();
  };
  const form = useSchemaForm(correctionSchema, {
    defaultValues: { score: score.corrected?.score ?? score.ai, why: score.corrected?.why ?? '' },
    onSubmit: (v) => save(v.score, v.why),
  });
  const back = () => save(null, '').catch((e: unknown) => notifyError(message(e)));
  return (
    <FormDialog form={form} title={`Correct the score: ${label}`} submitLabel="Save score" onClose={onClose}>
      <FormNumber name="score" label="Score (0 to 100)" />
      <FormText name="why" label="Why is this score right?" multiline />
      {score.corrected && <Box><Button color="inherit" onClick={() => void back()}>Use the AI's score</Button></Box>}
    </FormDialog>
  );
}

function Scores({ id, page, review, onSaved }: Readonly<{ id: string; page: ReviewPage; review: Reviewed; onSaved: () => void }>) {
  const [open, setOpen] = useState<ReviewScore | null>(null);
  const named = (key: string) => page.criteria.find((c) => c.key === key)!;
  return (
    <>
      <Rows
        label="Scores" head={['What', 'Score', 'Weight', 'Why', 'Said', '']} empty="The conversation says too little to score it."
        rows={review.scores.map((s) => ({
          key: s.criterion,
          cells: [
            named(s.criterion).label, s.corrected ? `${s.corrected.score} (AI: ${s.ai})` : s.ai, `${named(s.criterion).weight}%`,
            s.corrected ? `${s.corrected.why} (${s.corrected.by})` : s.why, s.quote ? `“${s.quote}”` : '—',
            page.canManage && <Button key="c" size="small" color="inherit" onClick={() => setOpen(s)} aria-label={`Correct ${named(s.criterion).label}`}>Correct</Button>,
          ],
        }))}
      />
      {open && <Correct id={id} score={open} label={named(open.criterion).label} onClose={() => setOpen(null)} onSaved={() => { setOpen(null); onSaved(); }} />}
    </>
  );
}

export function Review({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<ReviewPage>(reviewPath(org.slug, id));
  const [busy, setBusy] = useState(false);
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const { figures, review } = data;
  const ask = async () => {
    setBusy(true);
    try {
      await writeReview(org.slug, id);
      notifySuccess('The review is ready.');
      reload();
    } catch (e) {
      notifyError(message(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Stack spacing={2}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap' }}>
          <Typography variant="subtitle2">How it went</Typography>
          <Button variant="outlined" disabled={busy} onClick={() => void ask()}>{busy ? 'Reading…' : review ? 'Review again' : 'Review with AI'}</Button>
        </Stack>
        <Stats items={[['Score', review?.overall ?? '—', review ? 'of 100' : 'No review yet'], ['Pauses', figures.pauses, `${clockText(figures.silentMs)} silent`]]} />
        <Rows
          label="Speakers" head={['Speaker', 'Talks', 'Words a minute', 'Filler words', 'Interruptions', 'Longest turn']} empty="Nothing was heard in this recording."
          rows={figures.speakers.map((s) => ({
            key: s.speaker,
            cells: [s.speaker || 'Not named', `${s.share}% (${clockText(s.talkMs)})`, s.wordsPerMinute, s.fillers, s.interruptions, clockText(s.longestMs)],
          }))}
        />
        {review && (
          <>
            {review.outdated && <Alert severity="info">The lines were changed after this review. Review it again to take the changes in.</Alert>}
            {review.summary && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{review.summary}</Typography>}
            <Points title="Promised" points={review.commitments} />
            <Points title="Doubts and objections" points={review.objections} />
            <Points title="Next steps" points={review.nextSteps} />
            <Scores id={id} page={data} review={review} onSaved={reload} />
            <Typography variant="caption" color="text.secondary">Written by AI on {formatDateTime(new Date(review.at).toISOString())}, asked by {review.by}. Check it before you act on it.</Typography>
          </>
        )}
      </Stack>
    </Paper>
  );
}
