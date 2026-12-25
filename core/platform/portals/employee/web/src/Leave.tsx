/**
 * Leave: my requests with my balances, asking for leave (the days it costs shown as you pick the dates), taking a
 * request back, and, for a manager, the team's leave.
 */
import { Card, dates, errorMessage, formatDate, FormDate, FormDialog, FormSelect, FormText, ScrollBox, SectionHeader, useApi, useChoices, useDebounced, usePortal, UrlTabs, useSchemaForm, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type ReactNode } from 'react';
import type { FieldOption, PortalRecord } from '@dashapp/platform-ui';
import { AnswerDialog } from './AnswerDialog.tsx';
import { applyLeave, cancelLeave, decideTeamLeave, mePath, minePath, num, previewLeave, str, teamPath, type Me, type Mine, type Preview, type Team } from './api.ts';
import { BalanceTable, daysText, Empty, HALF_DAYS, Loading, NoRecord, Problem, Status, More } from './common.tsx';
import { leaveSchema } from './schemas.ts';

/** Pending leave, and approved leave that has not started, can be taken back here; anything else only by HR. */
export const canCancel = (r: PortalRecord, today = dates.todayKey()): boolean =>
  r.values.status === 'pending' || (r.values.status === 'approved' && str(r.values.startDate) > today);

/** "1 Dec 2026 – 3 Dec 2026", with the half day. */
export const leaveRange = (r: PortalRecord): string => {
  const from = str(r.values.startDate);
  const to = str(r.values.endDate);
  const half = HALF_DAYS[str(r.values.halfDay)];
  return `${formatDate(from)}${to && to !== from ? ` – ${formatDate(to)}` : ''}${half ? ` (${half.toLowerCase()})` : ''}`;
};

/** Leave that is on or ahead and still stands, soonest first. */
export const comingUp = (rows: PortalRecord[], today = dates.todayKey()): PortalRecord[] =>
  rows
    .filter((r) => (r.values.status === 'pending' || r.values.status === 'approved') && str(r.values.endDate) >= today)
    .sort((a, b) => str(a.values.startDate).localeCompare(str(b.values.startDate)));

/** A team request that still waits for the manager's answer. */
const waits = (r: PortalRecord) => r.values.status === 'pending' && !str(r.values.managerDecision);

export function Leave({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const kinds = useChoices('leave-requests', 'leaveType');
  const me = useApi<Me>(mePath(org.slug));
  const mine = useApi<Mine>(minePath(org.slug, 'leave-requests'));
  const team = useApi<Team>(me.data && me.data.reports > 0 ? teamPath(org.slug) : null);
  const [asking, setAsking] = useState(false);
  const [cancelling, setCancelling] = useState<PortalRecord | null>(null);

  if (me.loading && !me.data) return <Loading />;
  if (me.error && !me.data) return <Problem error={me.error} retry={me.reload} />;
  const data = me.data!;
  const exited = data.profile?.values.status === 'exited';
  const coming = comingUp(mine.data?.items ?? []);
  const reload = () => {
    me.reload();
    mine.reload();
  };

  const myLeave = !data.profile ? (
    <NoRecord />
  ) : (
    <Stack spacing={2}>
      {exited && <Alert severity="info">Your employment has ended, so you cannot ask for leave.</Alert>}
      <Card title="Balances">
        <BalanceTable balances={data.balances?.balances ?? []} />
      </Card>
      {coming.length > 0 && (
        <Card title="Coming up">
          {coming.slice(0, 5).map((r) => (
            <Stack key={r.id} direction="row" spacing={1} sx={{ justifyContent: 'space-between', alignItems: 'center', py: 0.5 }}>
              <Typography variant="body2">{`${leaveRange(r)} · ${kinds.label(r.values.leaveType)}`}</Typography>
              <Status value={r.values.status} />
            </Stack>
          ))}
        </Card>
      )}
      <Card title="My requests">
        {mine.error && <Problem error={mine.error} retry={mine.reload} />}
        {mine.loading && !mine.data ? <Loading /> : (
          <RequestTable
            rows={mine.data?.items ?? []}
            empty="You have not asked for leave yet."
            action={(r) => canCancel(r) ? <Button size="small" color="inherit" onClick={() => setCancelling(r)}>Cancel</Button> : null}
          />
        )}
      </Card>
    </Stack>
  );

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Ask for time off; HR decides and the status updates here."
        actions={data.profile && !exited ? <Button variant="contained" color="inherit" onClick={() => setAsking(true)}>Ask for leave</Button> : undefined}
      />
      {data.reports > 0 ? (
        <UrlTabs
          label="Leave"
          items={[
            { value: 'mine', label: 'My leave', content: myLeave },
            { value: 'team', label: 'My team', count: team.data?.leave.filter(waits).length || null, content: <TeamLeave team={team} /> },
          ]}
        />
      ) : myLeave}
      {asking && (
        <ApplyLeaveDialog
          me={data}
          onClose={() => setAsking(false)}
          onDone={() => {
            setAsking(false);
            reload();
          }}
        />
      )}
      {cancelling && (
        <FormDialog
          title="Cancel this leave?"
          description={`${kinds.label(cancelling.values.leaveType)}, ${leaveRange(cancelling)}. HR sees it cancelled.`}
          submitLabel="Cancel leave"
          busyLabel="Cancelling…"
          danger
          onClose={() => setCancelling(null)}
          onSubmit={async () => {
            await cancelLeave(org.slug, cancelling.id);
            setCancelling(null);
            reload();
          }}
        >
          <span />
        </FormDialog>
      )}
    </Stack>
  );
}

function RequestTable({ rows, empty, who, action }: Readonly<{ rows: PortalRecord[]; empty: string; who?: boolean; action?: (r: PortalRecord) => ReactNode }>) {
  const kinds = useChoices('leave-requests', 'leaveType');
  if (rows.length === 0) return <Empty>{empty}</Empty>;
  return (
    <ScrollBox label="Leave requests">
      <Table size="small" aria-label="Leave requests">
        <TableHead>
          <TableRow>
            {who && <TableCell>Who</TableCell>}
            <TableCell>Dates</TableCell>
            <TableCell>Type</TableCell>
            <TableCell align="right">Days</TableCell>
            <TableCell>Reason</TableCell>
            <TableCell>Status</TableCell>
            {action && <TableCell />}
          </TableRow>
        </TableHead>
        <TableBody>
          {rows.map((r) => (
            <TableRow key={r.id}>
              {who && <TableCell>{str(r.values.employeeName) || str(r.values.employee)}</TableCell>}
              <TableCell>{leaveRange(r)}</TableCell>
              <TableCell>{kinds.label(r.values.leaveType)}</TableCell>
              <TableCell align="right">{num(r.values.days) ?? '—'}</TableCell>
              <TableCell>
                {str(r.values.summary)}
                {str(r.values.managerDecision) && (
                  <Typography variant="caption" color="text.secondary" component="div">
                    {`${str(r.values.managerBy)} ${str(r.values.managerDecision)} it${str(r.values.managerNote) ? `: ${str(r.values.managerNote)}` : ''}`}
                  </Typography>
                )}
                {str(r.values.hrNote) && <Typography variant="caption" color="text.secondary" component="div">HR: {str(r.values.hrNote)}</Typography>}
              </TableCell>
              <TableCell><Status value={r.values.status} /></TableCell>
              {action && <TableCell align="right">{action(r)}</TableCell>}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function TeamLeave({ team }: Readonly<{ team: { data: Team | null; error: Error | null; loading: boolean; reload: () => void } }>) {
  const { org } = usePortal();
  const [answering, setAnswering] = useState<{ request: PortalRecord; decision: 'approved' | 'declined' } | null>(null);
  if (team.error && !team.data) return <Problem error={team.error} retry={team.reload} />;
  if (!team.data) return <Loading />;
  const data = team.data;
  return (
    <Stack spacing={2}>
      <Card title="People who report to you">
        {data.members.length === 0 ? <Empty>Nobody reports to you.</Empty> : (
          <Typography variant="body2">{data.members.map((m) => [m.name ?? m.email, m.jobTitle].filter(Boolean).join(', ')).join(' · ')}</Typography>
        )}
      </Card>
      <Card title="Their leave">
        <RequestTable
          rows={data.leave}
          who
          empty="Nobody in your team has asked for leave."
          action={(r) => r.values.status === 'pending' ? (
            <Stack direction="row" spacing={0.5} sx={{ justifyContent: 'flex-end' }}>
              {r.values.managerDecision !== 'approved' && <Button size="small" onClick={() => setAnswering({ request: r, decision: 'approved' })}>Approve</Button>}
              {r.values.managerDecision !== 'declined' && <Button size="small" color="inherit" onClick={() => setAnswering({ request: r, decision: 'declined' })}>Decline</Button>}
            </Stack>
          ) : null}
        />
      </Card>
      {answering && (
        <AnswerDialog
          what="leave"
          decision={answering.decision}
          about={`${str(answering.request.values.employeeName) || str(answering.request.values.employee)}, ${leaveRange(answering.request)}. HR sees your answer and has the last word.`}
          send={(body) => decideTeamLeave(org.slug, answering.request.id, body)}
          onClose={() => setAnswering(null)}
          onDone={() => {
            setAnswering(null);
            team.reload();
          }}
        />
      )}
    </Stack>
  );
}

/** The leave types to offer: HR's active ones, or every kind until HR has set any up. */
function typeOptions(me: Me, kinds: FieldOption[]): Array<{ value: string; label: string; halfDay: boolean }> {
  if (me.leaveTypes.length === 0) return kinds.map((k) => ({ ...k, halfDay: true }));
  return me.leaveTypes.map((t) => ({ value: str(t.values.code), label: str(t.values.name), halfDay: t.values.allowHalfDay !== false }));
}

const HALVES = Object.entries(HALF_DAYS).map(([value, label]) => ({ value, label }));

/** What a request would cost, asked a moment after its dates or type change; null while they make no sense. */
function usePreview(org: string, draft: { leaveType: string; startDate: string; endDate: string; halfDay: string }) {
  const [preview, setPreview] = useState<Preview | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const key = useDebounced(`${draft.leaveType}|${draft.startDate}|${draft.endDate}|${draft.halfDay}`, 250);
  useEffect(() => {
    const [leaveType = '', startDate = '', endDate = '', half = ''] = key.split('|');
    if (!dates.isDay(startDate) || !dates.isDay(endDate) || endDate < startDate) {
      setPreview(null);
      return;
    }
    let live = true;
    const show = (p: Preview | null, message: string | null) => {
      if (!live) return;
      setPreview(p);
      setProblem(message);
    };
    previewLeave(org, { leaveType, startDate, endDate, halfDay: half || null }).then((p) => show(p, null), (e: unknown) => show(null, errorMessage(e)));
    return () => {
      live = false;
    };
  }, [key, org]);
  return { preview, problem };
}

export function ApplyLeaveDialog({ me, onClose, onDone }: Readonly<{ me: Me; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const types = typeOptions(me, useChoices('leave-requests', 'leaveType').offered());
  const today = dates.todayKey();
  const form = useSchemaForm(leaveSchema, {
    defaultValues: { summary: '', leaveType: types[0]!.value, startDate: today, endDate: today, halfDay: '', handover: '' },
    onSubmit: async (values) => {
      await applyLeave(org.slug, { ...values, halfDay: values.halfDay || null });
      onDone();
    },
  });
  const draft = form.watch();
  const canHalve = (code: string) => types.some((t) => t.value === code && t.halfDay);
  const oneDay = draft.startDate === draft.endDate;
  const { preview, problem } = usePreview(org.slug, { ...draft, halfDay: oneDay ? draft.halfDay : '' });
  const available = me.balances?.balances.find((b) => b.code === draft.leaveType)?.available;
  const left = available === null ? 'Unpaid leave' : `${daysText(available)} available`;

  return (
    <FormDialog
      title="Ask for leave"
      description={`Leave can start at most ${me.rules.backdateDays} days back. Weekly days off and holidays are not counted.`}
      submitLabel="Send to HR"
      busyLabel="Sending…"
      form={form}
      onClose={onClose}
    >
      <FormSelect name="leaveType" label="Leave type" hint={available === undefined ? undefined : left} options={types} onChange={(code) => { if (!canHalve(code)) form.setValue('halfDay', ''); }} />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormDate name="startDate" label="From" />
        <FormDate name="endDate" label="To" />
      </Stack>
      {canHalve(draft.leaveType) && oneDay && <FormSelect name="halfDay" label="Half day" none="The whole day" options={HALVES} />}
      {preview && (
        <Alert severity={preview.problem ? 'warning' : 'info'} role="status">
          {preview.problem ? `${preview.problem}.` : `This costs ${daysText(preview.days)}.`}
          {!preview.problem && preview.after !== null && ` ${daysText(preview.after)} left after it.`}
          {preview.holidays.length > 0 && ` Holidays inside: ${preview.holidays.map((h) => `${h.name} (${formatDate(h.date)})`).join(', ')}.`}
        </Alert>
      )}
      {problem && <Alert severity="warning">{problem}</Alert>}
      <FormText name="summary" label="Reason" hint="A few words, such as a family wedding." />
      <More title={t('Handover')}>
        <FormText name="handover" label="Handover notes" multiline minRows={2} />
      </More>
    </FormDialog>
  );
}
