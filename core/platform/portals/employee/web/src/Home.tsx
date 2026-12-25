/**
 * The first page: what waits for me, my leave, latest payslip, targets and notices, as cards each person can arrange.
 * Owners and admins also see the organization's numbers below.
 */
import {
  canManage, ChartGrid, DashboardGrid, dates, formatDate, formatMoney, formatValue, orgApi, SectionHeader, sectionPath, Stat, useApi, useChoices, usePortal,
  type DashboardWidget, type PortalRecord, type Summary,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { homePath, num, str, type Home as Answer } from './api.ts';
import { daysText, Empty, Loading, NoRecord, Problem, Status } from './common.tsx';
import { leaveRange } from './Leave.tsx';
import { NoticeList } from './Notices.tsx';

/** The page of each thing to do. */
const TO_DO = { training: 'trainings', review: 'reviews', step: 'checklists', policy: 'policies', paper: 'policies' } as const;

/** A line with something on its right. */
function Line({ children, end }: Readonly<{ children: ReactNode; end: ReactNode }>) {
  return (
    <Stack direction="row" spacing={1} sx={{ justifyContent: 'space-between', alignItems: 'center', py: 0.5 }}>
      <Typography variant="body2" component="div" sx={{ minWidth: 0 }}>{children}</Typography>
      <Typography variant="body2" component="div" sx={{ whiteSpace: 'nowrap' }}>{end}</Typography>
    </Stack>
  );
}

function Payslip({ slip }: Readonly<{ slip: PortalRecord | null }>) {
  if (!slip) return <Empty>No payslip yet.</Empty>;
  const v = slip.values;
  return (
    <>
      <Typography sx={{ fontSize: '1.375rem', fontWeight: 650 }}>{formatMoney(num(v.net))}</Typography>
      <Typography variant="body2" color="text.secondary">
        {`${dates.formatMonth(str(v.month))}${str(v.payOn) ? `, pay date ${formatDate(str(v.payOn))}` : ''}`}
      </Typography>
      {str(v.payStatus) && <Status value={v.payStatus} />}
    </>
  );
}

function widgetsOf(h: Answer, go: (section: string) => string, kindOf: (v: unknown) => string): DashboardWidget[] {
  const open = (section: string) => <Button size="small" color="inherit" href={go(section)}>Open</Button>;
  const paid = (h.balances?.balances ?? []).filter((b) => b.available !== null);
  return [
    {
      id: 'leave', title: 'Leave left', w: 4, h: 3, actions: open('leave'),
      render: () => paid.length === 0 ? <Empty>HR has not set up leave types yet.</Empty> : paid.map((b) => <Line key={b.code} end={daysText(b.available)}>{b.name}</Line>),
    },
    { id: 'payslip', title: 'Latest payslip', w: 4, h: 3, actions: open('payslips'), render: () => <Payslip slip={h.payslip} /> },
    {
      id: 'next', title: 'Coming up', w: 4, h: 3, actions: open('calendar'),
      render: () => (
        <>
          {h.nextHoliday && <Line end={formatDate(h.nextHoliday.date)}>{h.nextHoliday.name}</Line>}
          {h.upcoming.map((r) => <Line key={r.id} end={<Status value={r.values.status} />}>{`${kindOf(r.values.leaveType)}, ${leaveRange(r)}`}</Line>)}
          {!h.nextHoliday && h.upcoming.length === 0 && <Empty>No holiday or leave ahead.</Empty>}
        </>
      ),
    },
    {
      id: 'todo', title: 'To do', w: 6, h: 3,
      render: () => h.toDo.length === 0 ? <Empty>Nothing to do right now.</Empty> : h.toDo.map((x) => (
        <Line key={`${x.kind}-${x.id}`} end={x.date && <Typography variant="body2" component="span" color={x.late ? 'error' : undefined}>{`${x.late ? 'Was due' : 'Due'} ${formatDate(x.date)}`}</Typography>}>
          <Link variant="body2" href={go(TO_DO[x.kind])}>{x.title}</Link>
        </Line>
      )),
    },
    {
      id: 'news', title: 'Announcements', w: 6, h: 3, actions: open('announcements'),
      render: () => h.news.length === 0 ? <Empty>No announcements yet.</Empty> : h.news.map((n) => <Line key={n.id} end={n.date && formatDate(n.date)}>{n.title}</Line>),
    },
    {
      id: 'targets', title: 'This month\'s targets', w: 6, h: 3, actions: open('targets'),
      render: () => h.targets.length === 0 ? <Empty>No targets this month.</Empty> : h.targets.map((t) => <Line key={t.id} end={<Status value={t.values.status} />}>{str(t.values.title)}</Line>),
    },
    {
      id: 'notices', title: h.unread ? `Notices (${h.unread} new)` : 'Notices', w: 6, h: 3, actions: open('notices'),
      render: () => h.notices.length === 0 ? <Empty>Nothing yet.</Empty> : <NoticeList items={h.notices} />,
    },
  ];
}

/** What waits: the manager's team leave, my targets to report, my claims at Finance. */
function Waiting({ h, go }: Readonly<{ h: Answer; go: (section: string) => string }>) {
  const reports = h.targets.filter((t) => t.values.status === 'assigned').length;
  const due = h.targetsDue;
  const late = due.some((t) => t.late);
  const claims = h.claims.submitted + h.claims.approved;
  const others = h.approvals - h.teamWaiting;
  return (
    <>
      {h.teamWaiting > 0 && (
        <Alert severity="info" action={<Button color="inherit" size="small" href={`${go('leave')}?selectedtab=team`}>Answer</Button>}>
          {`${h.teamWaiting} leave ${h.teamWaiting === 1 ? 'request' : 'requests'} of your team ${h.teamWaiting === 1 ? 'waits' : 'wait'} for you.`}
        </Alert>
      )}
      {others > 0 && (
        <Alert severity="info" action={<Button color="inherit" size="small" href={go('team')}>My team</Button>}>
          {`${others} ${others === 1 ? 'request, claim, review or step' : 'requests, claims, reviews or steps'} of your team ${others === 1 ? 'waits' : 'wait'} for you.`}
        </Alert>
      )}
      {due.length > 0 && (
        <Alert severity={late ? 'error' : 'warning'} action={<Button color="inherit" size="small" href={go('targets')}>Report</Button>}>
          {`Report on your ${due.length === 1 ? 'target' : 'targets'}: ${due.map((t) => `${t.title} (${t.late ? 'was due' : 'due'} ${formatDate(t.date)})`).join(', ')}.`}
        </Alert>
      )}
      {due.length === 0 && reports > 0 && (
        <Alert severity="warning" action={<Button color="inherit" size="small" href={go('targets')}>Report</Button>}>
          {`${reports} ${reports === 1 ? 'target' : 'targets'} of this month ${reports === 1 ? 'waits' : 'wait'} for your report.`}
        </Alert>
      )}
      {claims > 0 && (
        <Typography variant="body2" color="text.secondary">
          <Link href={go('expenses')}>Expense claims</Link>
          {`: ${h.claims.submitted} with Finance, ${h.claims.approved} approved and not paid yet.`}
        </Typography>
      )}
    </>
  );
}

function Organization() {
  const { org } = usePortal();
  const query = new URLSearchParams({ tz: Intl.DateTimeFormat().resolvedOptions().timeZone, today: dates.todayKey() });
  const summary = useApi<Summary>(`${orgApi(org.slug)}/summary?${query.toString()}`);
  if (summary.error) return <Problem error={summary.error} retry={summary.reload} />;
  if (!summary.data) return <Loading />;
  return (
    <Stack spacing={1.5}>
      <Typography variant="h2" component="h2">The whole organization</Typography>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))' }}>
        {summary.data.kpis.map((k) => <Stat key={k.id} label={k.label} value={formatValue(k.value, k.format, k.currency)} hint={k.hint} />)}
      </Box>
      <ChartGrid charts={summary.data.charts} />
    </Stack>
  );
}

export function Home() {
  const { org, session } = usePortal();
  const kinds = useChoices('leave-requests', 'leaveType');
  const home = useApi<Answer>(homePath(org.slug));
  const go = (section: string) => sectionPath(org.slug, section);

  if (home.loading && !home.data) return <Loading />;
  if (home.error && !home.data) return <Problem error={home.error} retry={home.reload} />;
  const h = home.data!;
  return (
    <Stack spacing={2}>
      <SectionHeader title={h.profile ? `Hello, ${str(h.profile.values.name)}` : 'Hello'} description="Your leave, salary, targets and what waits for you." />
      <Waiting h={h} go={go} />
      {h.profile ? <DashboardGrid dashboardId="employee-home" org={org.slug} widgets={widgetsOf(h, go, kinds.label)} exportName="My home" /> : <NoRecord />}
      {canManage(session, org) && <Organization />}
    </Stack>
  );
}
