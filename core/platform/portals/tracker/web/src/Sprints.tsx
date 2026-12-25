/** Sprints and milestones of a project: plan them, start one, complete it, and see how far each is. */
import { act, Card, type CustomSections, dates, Empty, formatDate, Loaded, orgApi, Page, send, StatusChip, t, useChoices } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { NoProject, useBoard } from './Board.tsx';
import { CompleteForm, SprintForm } from './BoardForms.tsx';
import { type Board, type Sprint, SPRINT, type Task, weigh } from './tickets.ts';

/** How much of some tasks is done, as a bar with words. */
function Progress({ name, tasks }: Readonly<{ name: string; tasks: readonly Task[] }>) {
  const { done, all, points } = weigh(tasks);
  if (all === 0) return <Typography variant="body2" color="text.secondary">{t('No tasks in it yet.')}</Typography>;
  return (
    <Stack spacing={0.5}>
      <Typography variant="body2" color="text.secondary">{points ? t('{{done}} of {{all}} points done', { done, all }) : t('{{done}} of {{all}} tasks done', { done, all })}</Typography>
      <LinearProgress variant="determinate" value={Math.round(done / all * 100)} aria-label={t('Progress of {{name}}', { name })} />
    </Stack>
  );
}

const period = (from: string | null, to: string | null): string => [from, to].map((d) => (d ? formatDate(d) : '')).filter(Boolean).join(' – ');
const ORDER = ['active', 'planned', 'completed'];

function Plan({ board, mayPlan, org, reload, open }: Readonly<{ board: Board; mayPlan: boolean; org: string; reload: () => void; open: (sprint: string) => void }>) {
  const [form, setForm] = useState<{ kind: 'edit' | 'complete'; sprint?: Sprint } | null>(null);
  const states = useChoices('milestones', 'status');
  const of = (sprint: Sprint) => board.tasks.filter((x) => x.sprint === sprint.id);
  const sprints = [...board.sprints].sort((a, b) => ORDER.indexOf(a.status) - ORDER.indexOf(b.status));
  const active = board.sprints.some((s) => s.status === 'active');
  const close = () => setForm(null);
  const saved = () => { close(); reload(); };
  return (
    <Stack spacing={2}>
      <Card title={t('Sprints')} action={mayPlan && <Button variant="contained" color="inherit" onClick={() => setForm({ kind: 'edit' })}>{t('New sprint')}</Button>}>
        {sprints.length === 0 && <Empty>{t('No sprints yet. A sprint is some weeks of work you plan together.')}</Empty>}
        <Stack component="ul" sx={{ listStyle: 'none', m: 0, p: 0, gap: 2 }}>
          {sprints.map((sprint) => (
            <Stack key={sprint.id} component="li" aria-label={sprint.name} spacing={1} sx={{ borderBottom: 1, borderColor: 'divider', pb: 2 }}>
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="subtitle1" component="h3" sx={{ overflowWrap: 'anywhere' }}>{sprint.name}</Typography>
                <StatusChip label={t(SPRINT[sprint.status][0])} tone={SPRINT[sprint.status][1]} />
                <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>{period(sprint.startDate, sprint.endDate)}</Typography>
                <Button color="inherit" onClick={() => open(sprint.id)}>{t('Open on the board')}</Button>
                {mayPlan && sprint.status !== 'completed' && <Button color="inherit" onClick={() => setForm({ kind: 'edit', sprint })}>{t('Edit')}</Button>}
                {mayPlan && sprint.status === 'planned' && !active && <Button variant="outlined" color="inherit" onClick={() => void act(() => send('POST', `${orgApi(org)}/sprints/${sprint.id}/start`), t('Sprint started.')).then(reload)}>{t('Start')}</Button>}
                {mayPlan && sprint.status === 'active' && <Button variant="outlined" color="inherit" onClick={() => setForm({ kind: 'complete', sprint })}>{t('Complete')}</Button>}
              </Stack>
              {sprint.goal && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{sprint.goal}</Typography>}
              {sprint.status === 'completed'
                ? <Typography variant="body2" color="text.secondary">{t('{{done}} of {{all}} points done', { done: sprint.pointsDone ?? 0, all: sprint.pointsPlanned ?? 0 })}</Typography>
                : <Progress name={sprint.name} tasks={of(sprint)} />}
            </Stack>
          ))}
        </Stack>
      </Card>
      <Card title={t('Milestones')}>
        {board.milestones.length === 0 && <Empty>{t('No milestones yet. Add them under Milestones.')}</Empty>}
        <Stack component="ul" sx={{ listStyle: 'none', m: 0, p: 0, gap: 2 }}>
          {board.milestones.map((m) => {
            const late = m.dueDate !== null && m.status !== 'hit' && m.dueDate < dates.todayKey();
            return (
              <Stack key={m.id} component="li" aria-label={m.name} spacing={1}>
                <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                  <Typography variant="subtitle1" component="h3">{m.name}</Typography>
                  <StatusChip label={states.label(m.status)} tone={m.status === 'hit' ? 'good' : m.status === 'missed' ? 'bad' : 'neutral'} />
                  {m.dueDate && <StatusChip label={formatDate(m.dueDate)} tone={late ? 'bad' : 'neutral'} />}
                </Stack>
                <Progress name={m.name} tasks={board.tasks.filter((x) => x.milestone === m.id)} />
              </Stack>
            );
          })}
        </Stack>
      </Card>
      {form?.kind === 'edit' && <SprintForm project={board.project} sprint={form.sprint} onClose={close} onSaved={saved} />}
      {form?.kind === 'complete' && <CompleteForm sprint={form.sprint!} left={of(form.sprint!).filter((x) => x.status !== 'done').length} next={board.sprints.filter((s) => s.status === 'planned')} onClose={close} onSaved={saved} />}
    </Stack>
  );
}

export const Sprints: CustomSections[string] = ({ title }) => {
  const { desk, state, picker } = useBoard('sprints');
  return (
    <Page title={title} description={t('One sprint of a project runs at a time. What is not done when it ends moves on.')} actions={state.data && picker(state.data)}>
      <Loaded state={state}>
        {({ board, mayPlan }) => (board ? <Plan board={board} mayPlan={mayPlan} org={desk.org} reload={state.reload} open={(sprint) => desk.open('board', `?project=${board.project}&sprint=${sprint}`)} /> : <NoProject />)}
      </Loaded>
    </Page>
  );
};
