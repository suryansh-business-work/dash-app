/** Every running project at a glance, the one in most trouble first: how far it is, the hours of its budget, and why it is at risk. */
import { Card, type CustomSections, Empty, formatDate, KeyValues, Loaded, msg, orgApi, Page, sectionPath, StatusChip, t, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useNavigate } from 'react-router-dom';
import { hours, percent } from './common.tsx';
import { type Health as Project, LEVEL } from './tickets.ts';

const REASONS: Readonly<Record<string, string>> = {
  ended: msg('It should have ended {{n}} days ago and is not done.'),
  'over-budget': msg('{{n}}% of its budgeted hours are used.'),
  'budget-ahead': msg('{{n}}% of its budgeted hours are used, more than the work that is done.'),
  behind: msg('The work is {{n}} points of a hundred behind the calendar.'),
  milestones: msg('Milestones missed: {{n}}.'),
  late: msg('Tasks past their due day: {{n}}.'),
  bugs: msg('Open bugs: {{n}}.'),
};

function Bar({ label, value }: Readonly<{ label: string; value: number }>) {
  return (
    <Stack spacing={0.5}>
      <Typography variant="caption" color="text.secondary">{`${label}: ${percent(value)}`}</Typography>
      <LinearProgress variant="determinate" value={Math.min(value, 100)} aria-label={label} />
    </Stack>
  );
}

function One({ project }: Readonly<{ project: Project }>) {
  const { org } = usePortal();
  const navigate = useNavigate();
  const [label, tone] = LEVEL[project.level];
  const budget = project.budgetHours;
  return (
    <Card title={project.name} action={<StatusChip label={t(label)} tone={tone} />}>
      <Stack spacing={1.5}>
        <Bar label={t('Work done')} value={project.progress} />
        {project.elapsed !== null && <Bar label={t('Time gone')} value={project.elapsed} />}
        {budget !== null && budget > 0 && <Bar label={t('Budgeted hours used')} value={Math.round(project.usedMs / 36_000 / budget)} />}
        {project.reasons.length > 0 && (
          <Stack component="ul" aria-label={t('Why')} sx={{ m: 0, pl: 2.5 }}>
            {project.reasons.map((r) => <Typography key={r.code} component="li" variant="body2">{t(REASONS[r.code]!, { n: r.n })}</Typography>)}
          </Stack>
        )}
        <KeyValues
          columns={3} items={[
            [t('Score'), t('{{n}} of 100', { n: project.score })], [t('Tasks done'), t('{{done}} of {{all}}', { done: project.done, all: project.tasks })], [t('Hours used'), hours(project.usedMs)],
            [t('Client'), project.client], [t('Starts'), formatDate(project.startDate)], [t('Ends'), formatDate(project.endDate)],
          ]}
        />
        <Button color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => void navigate(`${sectionPath(org.slug, 'board')}?project=${project.id}`)}>{t('Open the board')}</Button>
      </Stack>
    </Card>
  );
}

export const Health: CustomSections[string] = ({ title }) => {
  const { org } = usePortal();
  const state = useApi<{ projects: Project[] }>(`${orgApi(org.slug)}/board/health`);
  return (
    <Page title={title} description={t('Judged by the work done, the hours of the budget, bugs, due days and the calendar. The one that needs you most comes first. Only owners and admins see this page.')}>
      <Loaded state={state}>
        {({ projects }) => (projects.length === 0 ? <Empty>{t('No running projects.')}</Empty> : <Stack spacing={2}>{projects.map((p) => <One key={p.id} project={p} />)}</Stack>)}
      </Loaded>
    </Page>
  );
};
