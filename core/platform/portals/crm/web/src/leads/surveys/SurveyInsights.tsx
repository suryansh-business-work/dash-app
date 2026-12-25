/**
 * The insights of one survey for a period: the funnel, where people stop, and question by question what was picked
 * (a chart with a table behind it), the average of a rating, the NPS and some answers in words.
 */
import { Card, Stat, TrendChart, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { fixed } from '../../api.ts';
import { Empty, Loading, Problem } from '../../common.tsx';
import { surveyInsightsPath, type QuestionNumbers, type SurveyNumbers } from './openApi.ts';
import { GroupCards, Partial, Tiles, TrendCard, usePeriod } from './surveyParts.tsx';

const averageOf = (q: QuestionNumbers) => {
  if (q.type === 'NUMBER') return 'Of the numbers given';
  return q.type === 'NPS' ? 'From 0 to 10' : `From 1 to ${q.scale ?? 5}`;
};

function Question({ q }: Readonly<{ q: QuestionNumbers }>) {
  return (
    <Card title={q.label}>
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary">
          {q.answered} answered, {q.skipped} skipped{q.multi ? '. Several answers could be picked.' : ''}
        </Typography>
        {q.answered > 0 && (
          <>
            {q.average !== null && (
              <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))', gap: 1.5 }}>
                <Stat label="Average" value={fixed(q.average)} hint={averageOf(q)} />
                {q.nps && <Stat label="NPS" value={q.nps.score} hint="From -100 to 100: the share of 9 and 10 less the share of 0 to 6." />}
                {q.nps && <Stat label="Would recommend" value={q.nps.promoters} hint={`${q.nps.passives} undecided, ${q.nps.detractors} would not`} />}
              </Box>
            )}
            {q.options.length > 0 && (
              <TrendChart title="How often each was picked" type="bar" axis="category" labels={q.options.map((o) => o.label)} series={[{ key: 'count', label: 'Picked', data: q.options.map((o) => o.count) }]} height={220} />
            )}
            {q.texts.length > 0 && (
              <Box component="ul" aria-label={`Newest answers to ${q.label}`} sx={{ m: 0, pl: 2.5, display: 'grid', gap: 0.75 }}>
                {q.texts.map((text, i) => <Typography component="li" variant="body2" key={i} sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{text}</Typography>)}
              </Box>
            )}
          </>
        )}
      </Stack>
    </Card>
  );
}

export function SurveyInsights({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const [period, picker] = usePeriod();
  const { data: d, error, loading, reload } = useApi<SurveyNumbers>(period && surveyInsightsPath(org.slug, id, period));
  return (
    <Stack spacing={2}>
      {picker}
      {error && !d && <Problem error={error} retry={reload} />}
      {loading && !d && <Loading />}
      {d && d.totals.views === 0 && <Empty>Nobody opened this survey in this period. Share its link on the Share tab, or pick a longer period.</Empty>}
      {d && d.totals.views > 0 && (
        <>
          <Partial partial={d.partial} most={d.most} />
          <Tiles totals={d.totals} verified={d.survey.share?.mode === 'verified'} />
          <TrendCard trend={d.trend} />
          <Card title="Where people stopped">
            {d.stopped.length === 0 ? <Empty>Everybody who started went on to the end.</Empty> : (
              <TrendChart title="The last question they answered" type="bar" axis="category" labels={d.stopped.map((s) => s.label)} series={[{ key: 'count', label: 'Stopped after it', data: d.stopped.map((s) => s.count) }]} height={220} />
            )}
          </Card>
          <GroupCards sources={d.sources} devices={d.devices} />
          <Typography variant="h6" component="h2">Question by question</Typography>
          {d.questions.map((q) => <Question key={q.qid} q={q} />)}
        </>
      )}
    </Stack>
  );
}
