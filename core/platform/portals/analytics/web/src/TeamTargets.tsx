import {
  canManage, Card, DataTable, DetailDrawer, errorMessage, KeyValues, notifyError, notifySuccess, PanelSection, request, ScrollBox, SectionHeader, sectionPath, Stat, StatusChip, useApi, useConfirm, usePortal,
  type DataColumn, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { analyticsApi } from './api.ts';
import { formatFigure, formatUnit, monthName, when } from './format.ts';
import { grid, halves, Loaded } from './Shared.tsx';
import type { Reminders, TargetsAnswer, TargetsSummary, TeamTarget } from './teamApi.ts';
import { goalFigure, RemindersDialog, ReopenDialog, ReportDialog, ReviewDialog, TargetDialog } from './TeamTargetForms.tsx';

const STATUS: Record<TeamTarget['status'], [string, Tone]> = { assigned: ['Assigned', 'neutral'], submitted: ['Waiting for review', 'info'], reviewed: ['Reviewed', 'good'] };
const DID: Record<string, string> = { assigned: 'Assigned', changed: 'Goals changed', reported: 'Reported', reviewed: 'Reviewed', reopened: 'Opened again' };
const statusOf = (t: TeamTarget): [string, Tone] => (t.due ? ['Report due', 'warn'] : STATUS[t.status]);

type Act = { what: 'change' | 'report' | 'review' | 'reopen'; target: TeamTarget };

function Percent({ value }: Readonly<{ value: number | null }>) {
  if (value === null) return <>—</>;
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'flex-end' }}>
      <LinearProgress variant="determinate" value={value} aria-hidden sx={{ width: 64, height: 6, borderRadius: 3 }} />
      <span>{`${value}%`}</span>
    </Stack>
  );
}

/** Where the month stands, what waits for a review and the newest growth plan. */
function Overview({ month, team, onOpen }: Readonly<{ month: string; team: NonNullable<TargetsSummary['team']>; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const { latest, count } = team.plans;
  const planner = sectionPath(org.slug, 'planner');
  return (
    <>
      <Box sx={grid}>
        <Stat label={`Targets for ${monthName(month)}`} value={team.targets.toLocaleString()} hint={`${team.assigned} open, ${team.submitted} reported, ${team.reviewed} reviewed`} />
        <Stat label="Average done" value={formatFigure(team.averagePercent, 'percent')} hint="Of this month’s targets with a report" />
        <Stat label="Reviews to do" value={team.waiting.toLocaleString()} hint={`${team.reportsDue} ${team.reportsDue === 1 ? 'report is' : 'reports are'} due`} />
        <Stat label="People" value={team.people.toLocaleString()} hint="Who can get a target" />
      </Box>
      <Box sx={halves}>
        <Card title="Review next">
          {team.queue.length === 0 ? <Typography variant="body2" color="text.secondary">Nothing waits for a review.</Typography> : (
            <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
              {team.queue.map((t) => (
                <Stack component="li" key={t.id} direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'space-between', minHeight: 44 }}>
                  <Box sx={{ minWidth: 0 }}>
                    <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{t.name}</Typography>
                    <Typography variant="caption" color="text.secondary">{`${monthName(t.month)}, ${t.percent}% done, reported ${when(t.report?.at)}`}</Typography>
                  </Box>
                  <Button color="inherit" sx={{ minHeight: 44 }} aria-label={`Open the report of ${t.name} for ${monthName(t.month)}`} onClick={() => onOpen(t.id)}>Open</Button>
                </Stack>
              ))}
            </Box>
          )}
        </Card>
        <Card title={`Growth plans (${count.toLocaleString()})`}>
          {latest ? (
            <Stack spacing={1}>
              <Link component={RouterLink} to={`${planner}?plan=${latest.id}`}>{latest.name}</Link>
              <KeyValues items={latest.main.map((r) => [r.label, formatUnit(r.value, r.unit, latest.currency)])} />
              <Typography variant="caption" color="text.secondary">{`${latest.modelName}, changed ${when(latest.updatedAt)}`}</Typography>
            </Stack>
          ) : (
            <Typography variant="body2" color="text.secondary">No plan saved yet. <Link component={RouterLink} to={planner}>Work one out in the growth planner.</Link></Typography>
          )}
        </Card>
      </Box>
    </>
  );
}

const COLUMNS: Array<DataColumn<TeamTarget>> = [
  { field: 'name', header: 'Person', hideable: false, render: (t) => <>{t.name}{t.name !== t.person && <Typography variant="caption" component="div" color="text.secondary">{t.person}</Typography>}</> },
  { field: 'month', header: 'Month', render: (t) => monthName(t.month) },
  { field: 'goals', header: 'Goals', value: (t) => t.goals.map((g) => g.title).join(', ') },
  { field: 'status', header: 'Status', value: (t) => statusOf(t)[0], render: (t) => <StatusChip label={statusOf(t)[0]} tone={statusOf(t)[1]} /> },
  { field: 'percent', header: 'Done', type: 'number', render: (t) => <Percent value={t.percent} /> },
];

const Words = ({ children }: Readonly<{ children: string }>) => <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{children}</Typography>;

/** One target: its goals beside what came of them, the review and every step. */
function Detail({ target: t, onClose, onAct, onDeleted }: Readonly<{ target: TeamTarget; onClose: () => void; onAct: (act: Act) => void; onDeleted: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const remove = async () => {
    if (!(await confirm({ title: 'Delete this target?', message: `The goals, report and review of ${t.name} for ${monthName(t.month)} are gone for good.`, confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await request(analyticsApi(org.slug, `team-targets/${t.id}`), { method: 'DELETE' });
      notifySuccess('Target deleted.');
      onDeleted();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const outcome = (goal: string) => t.report?.outcomes.find((o) => o.goal === goal);
  const [label, tone] = statusOf(t);
  return (
    <DetailDrawer
      open onClose={onClose} width="md" title={t.name} subtitle={monthName(t.month)} actions={<StatusChip label={label} tone={tone} />}
      footer={(
        <>
          {t.mayDelete && <Button color="error" onClick={() => void remove()}>Delete</Button>}
          {t.mayChange && <Button color="inherit" onClick={() => onAct({ what: 'change', target: t })}>Change goals</Button>}
          {t.mayReopen && <Button color="inherit" onClick={() => onAct({ what: 'reopen', target: t })}>Open again</Button>}
          {t.mayReport && <Button variant="contained" onClick={() => onAct({ what: 'report', target: t })}>{t.report ? 'Correct the report' : 'Report'}</Button>}
          {t.mayReview && <Button variant="contained" onClick={() => onAct({ what: 'review', target: t })}>Review</Button>}
        </>
      )}
    >
      {t.notes && <PanelSection title="Notes"><Words>{t.notes}</Words></PanelSection>}
      <PanelSection title="Goals">
        <ScrollBox label="Goals">
          <Table size="small" aria-label="Goals">
            <TableHead><TableRow><TableCell>Goal</TableCell><TableCell align="right">To reach</TableCell><TableCell align="right">Reached</TableCell><TableCell>What was achieved</TableCell></TableRow></TableHead>
            <TableBody>
              {t.goals.map((g) => (
                <TableRow key={g.id}>
                  <TableCell>{g.title}{g.description && <Typography variant="caption" component="div" color="text.secondary" sx={{ whiteSpace: 'pre-wrap' }}>{g.description}</Typography>}</TableCell>
                  <TableCell align="right">{g.target === null ? '—' : goalFigure(g)}</TableCell>
                  <TableCell align="right">{outcome(g.id)?.reached?.toLocaleString() ?? '—'}</TableCell>
                  <TableCell sx={{ whiteSpace: 'pre-wrap', minWidth: 160 }}>{outcome(g.id)?.note || '—'}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      </PanelSection>
      <PanelSection title="Report">
        {t.report ? (
          <Stack spacing={1}>
            <KeyValues items={[['Done', `${t.report.percent}%`], ['Reported', when(t.report.at)], ['Sent', t.report.times === 1 ? 'Once' : `${t.report.times} times`]]} />
            {t.report.comment && <Words>{t.report.comment}</Words>}
          </Stack>
        ) : <Typography variant="body2" color="text.secondary">{t.mayReport ? 'You have not reported yet.' : 'No report yet.'}</Typography>}
      </PanelSection>
      {t.review && (
        <PanelSection title="Review">
          <Stack spacing={1}>
            <KeyValues items={[['Counts as done', `${t.review.percent}%`], ['Reviewed by', t.review.by], ['On', when(t.review.at)]]} />
            {t.review.comment && <Words>{t.review.comment}</Words>}
          </Stack>
        </PanelSection>
      )}
      <PanelSection title="History">
        <Stack component="ol" spacing={0.75} sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {t.history.map((h) => (
            <Box component="li" key={`${h.at}${h.did}`}>
              <Typography variant="body2">{`${DID[h.did]}${h.note && `: ${h.note}`}`}</Typography>
              <Typography variant="caption" color="text.secondary">{`${h.by}, ${when(h.at)}`}</Typography>
            </Box>
          ))}
        </Stack>
      </PanelSection>
    </DetailDrawer>
  );
}

const DIALOGS = { report: ReportDialog, review: ReviewDialog, reopen: ReopenDialog };

/** Team targets: goals for a person and a month, their report and its review. Members see and report on their own. */
export function TeamTargets({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const list = useApi<TargetsAnswer>(analyticsApi(org.slug, 'team-targets'));
  const summary = useApi<TargetsSummary>(analyticsApi(org.slug, 'team-targets/summary'));
  const reminders = useApi<Reminders>(manager ? analyticsApi(org.slug, 'team-targets/settings') : null);
  const [openId, setOpenId] = useState<string | null>(null);
  const [act, setAct] = useState<Act | null>(null);
  const [dialog, setDialog] = useState<'assign' | 'reminders' | null>(null);
  const reload = () => { list.reload(); summary.reload(); reminders.reload(); };
  const close = () => { setAct(null); setDialog(null); };
  const done = { onClose: close, onSaved: reload };
  const open = list.data?.targets.find((t) => t.id === openId);
  const StepDialog = act && act.what !== 'change' ? DIALOGS[act.what] : null;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description={manager ? 'Goals for a person and a month, what they report, and your review.' : 'Your goals month by month. Report how far you came when a month ends.'}
        actions={manager && (
          <Stack direction="row" spacing={1}>
            <Button color="inherit" variant="outlined" disabled={!reminders.data} onClick={() => setDialog('reminders')}>Reminders</Button>
            <Button variant="contained" disabled={!list.data} onClick={() => setDialog('assign')}>Assign a target</Button>
          </Stack>
        )}
      />
      <Loaded state={summary}>
        {(s) => (
          <>
            {s.owed.map((t) => (
              <Alert key={t.id} severity="warning" action={<Button color="inherit" aria-label={`Report for ${monthName(t.month)}`} onClick={() => setAct({ what: 'report', target: t })}>Report</Button>}>
                {`Your report for ${monthName(t.month)} is due.`}
              </Alert>
            ))}
            {s.team && <Overview month={s.month} team={s.team} onOpen={setOpenId} />}
          </>
        )}
      </Loaded>
      <Loaded state={list}>
        {(d) => (
          <>
            <DataTable<TeamTarget>
              tableId="analytics-team-targets" ariaLabel="Targets" columns={COLUMNS} rows={d.targets} getRowId={(t) => t.id} rowLabel={(t) => `${t.name}, ${monthName(t.month)}`}
              onRowClick={(t) => setOpenId(t.id)} defaultSort={{ field: 'month', dir: 'desc' }} searchPlaceholder="Find a person or goal"
              emptyText={manager ? 'No targets yet. Assign the first one.' : 'You have no targets yet.'}
            />
            {dialog === 'assign' && <TargetDialog used={d.usedGoals} {...done} />}
            {act?.what === 'change' && <TargetDialog target={act.target} used={d.usedGoals} {...done} />}
          </>
        )}
      </Loaded>
      {open && <Detail target={open} onClose={() => setOpenId(null)} onAct={setAct} onDeleted={() => { setOpenId(null); reload(); }} />}
      {StepDialog && <StepDialog target={act!.target} {...done} />}
      {dialog === 'reminders' && <RemindersDialog reminders={reminders.data!} {...done} />}
    </Stack>
  );
}
