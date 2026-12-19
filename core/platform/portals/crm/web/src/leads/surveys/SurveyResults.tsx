/**
 * Survey results: at `/survey-results` every survey's open link in numbers for a period (opened, started, sent, by
 * source and device, over time, and survey by survey); at `/survey-results/:id` one survey with its insights, the
 * responses and how it is shared.
 */
import { ScrollBox, SectionHeader, sectionPath, StatusChip, UrlTabs, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { Link as RouterLink, useLocation } from 'react-router-dom';
import { percent } from '../../api.ts';
import { Empty, Loading, Problem } from '../../common.tsx';
import { PageNotFound } from '../../shared/CrmShell.tsx';
import { surveysPath, type Survey } from '../detail/tabsApi.ts';
import { SHARE_LABEL, surveyDashboardPath, timeText, type ShareState, type SurveyDashboard } from './openApi.ts';
import { SurveyInsights } from './SurveyInsights.tsx';
import { GroupCards, Partial, Tiles, TrendCard, usePeriod } from './surveyParts.tsx';
import { SurveyResponsesTab } from './SurveyResponses.tsx';
import { SurveySharing } from './SurveySharing.tsx';

export const ShareChip = ({ state }: Readonly<{ state: ShareState }>) => <StatusChip label={SHARE_LABEL[state]} tone={state === 'live' ? 'good' : 'neutral'} />;

function SurveysTable({ rows, base }: Readonly<{ rows: SurveyDashboard['surveys']; base: string }>) {
  return (
    <ScrollBox label="Surveys">
      <Table size="small" aria-label="Surveys">
        <TableHead>
          <TableRow>
            <TableCell>Survey</TableCell><TableCell>Link</TableCell><TableCell align="right">Opened</TableCell><TableCell align="right">Started</TableCell>
            <TableCell align="right">Sent</TableCell><TableCell align="right">Sent of started</TableCell><TableCell align="right">Average time</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {rows.map(({ id, title, state, totals: t }) => (
            <TableRow key={id}>
              <TableCell><Link component={RouterLink} to={`${base}/${id}`} sx={{ display: 'inline-block', py: 1.25 }}>{title}</Link></TableCell>
              <TableCell><ShareChip state={state} /></TableCell>
              <TableCell align="right">{t.views}</TableCell><TableCell align="right">{t.starts}</TableCell><TableCell align="right">{t.completions}</TableCell>
              <TableCell align="right">{percent(t.completionRate)}</TableCell><TableCell align="right">{timeText(t.averageSeconds)}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function Dashboard({ title, base }: Readonly<{ title: string; base: string }>) {
  const { org } = usePortal();
  const [period, picker] = usePeriod();
  const { data: d, error, loading, reload } = useApi<SurveyDashboard>(period && surveyDashboardPath(org.slug, period));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What surveys bring in through the link anybody can open. Open a survey to share it, read its responses or see its insights." />
      {picker}
      {error && !d && <Problem error={error} retry={reload} />}
      {loading && !d && <Loading />}
      {d && d.surveys.length === 0 && (
        <Empty>No surveys yet. <Link component={RouterLink} to={sectionPath(org.slug, 'lead-surveys')}>Create one</Link>, then share it here.</Empty>
      )}
      {d && d.surveys.length > 0 && (
        <>
          <Partial partial={d.partial} most={d.most} />
          <Typography variant="body2" color="text.secondary">{d.states.live} live · {d.states.closed} closed · {d.states.none} not shared</Typography>
          <Tiles totals={d.totals} verified={d.surveys.some((s) => s.mode === 'verified')} />
          <TrendCard trend={d.trend} />
          <GroupCards sources={d.sources} devices={d.devices} />
          <Typography variant="h6" component="h2">Survey by survey</Typography>
          <SurveysTable rows={d.surveys} base={base} />
        </>
      )}
    </Stack>
  );
}

function OneSurvey({ id, base }: Readonly<{ id: string; base: string }>) {
  const { org } = usePortal();
  const all = useApi<{ surveys: Survey[] }>(surveysPath(org.slug));
  if (!all.data) return all.error ? <Problem error={all.error} retry={all.reload} /> : <Loading />;
  const survey = all.data.surveys.find((s) => s.id === id);
  if (!survey) return <PageNotFound backTo={base} backLabel="Back to survey results" />;
  return (
    <Stack spacing={2}>
      <Button component={RouterLink} to={base} color="inherit" sx={{ alignSelf: 'flex-start' }}>All surveys</Button>
      <SectionHeader title={survey.title} description={survey.description} actions={<ShareChip state={survey.share?.state ?? 'none'} />} />
      <UrlTabs
        label="Survey"
        items={[
          { value: 'insights', label: 'Insights', content: <SurveyInsights id={id} /> },
          { value: 'responses', label: 'Responses', content: <SurveyResponsesTab survey={survey} /> },
          { value: 'share', label: 'Share', content: <SurveySharing survey={survey} onChanged={all.reload} /> },
        ]}
      />
    </Stack>
  );
}

export function SurveyResults({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const base = sectionPath(org.slug, 'survey-results');
  const parts = useLocation().pathname.slice(base.length).split('/').filter(Boolean).map(decodeURIComponent);
  if (parts.length === 0) return <Dashboard title={title} base={base} />;
  if (parts.length > 1) return <PageNotFound backTo={base} backLabel="Back to survey results" />;
  return <OneSurvey id={parts[0]!} base={base} />;
}
