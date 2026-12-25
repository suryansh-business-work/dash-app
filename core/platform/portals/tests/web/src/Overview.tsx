/** The front page: how ready each project is, what failed lately, screens that stopped working, open runs and the charts. */
import { Card, ChartGrid, Empty, formatDate, formatDateTime, Loading, orgApi, Problem, SectionHeader, Stat, useApi, usePortal, withQuery, type Summary } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import type { Front, Verdicts } from './api.ts';
import { Gate } from './Code.tsx';
import { Rows, To, useLink } from './common.tsx';
import { Verdicted } from './Quality.tsx';
import { screenName } from './Screens.tsx';

function Projects() {
  const { org } = usePortal();
  const link = useLink();
  const { data, error, reload } = useApi<Verdicts>(`${orgApi(org.slug)}/quality`);
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  if (data.items.length === 0) return <Empty>Add the first project under <To inText href={link('projects')}>Projects</To>, then <To inText href={link('ci')}>connect your CI</To>.</Empty>;
  return (
    <Rows label="Projects" heads={['Project', 'Score', 'Can it be released?', 'In the way']}>
      {data.items.map((v) => (
        <TableRow key={v.project.id}>
          <TableCell><To href={link('quality', { project: v.project.id })}>{v.project.name}</To></TableCell>
          <TableCell>{v.score === null ? '—' : Math.round(v.score)}</TableCell>
          <TableCell><Verdicted verdict={v} /></TableCell>
          <TableCell>{v.blockers[0] ?? 'Nothing'}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

function Failed({ data }: Readonly<{ data: Front }>) {
  const link = useLink();
  if (data.failed.length === 0) return <Empty>No run failed in the last {data.days} days.</Empty>;
  return (
    <Rows label="Failed runs" heads={['Run', 'Failed', 'When']}>
      {data.failed.map((run) => (
        <TableRow key={run.id}>
          <TableCell><To href={link('runs', { run: run.id })}>{run.title}</To></TableCell><TableCell>{run.failed}</TableCell><TableCell>{formatDateTime(run.at)}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

function Crashed({ data }: Readonly<{ data: Front }>) {
  if (data.screens.length === 0) return <Empty>No screen stopped working in the last {data.days} days, as far as Logs knows.</Empty>;
  return (
    <Rows label="Crashed screens" heads={['Screen', 'App', 'Times', 'Last seen']}>
      {data.screens.map((s) => (
        <TableRow key={`${s.app} ${s.page}`}>
          <TableCell sx={{ overflowWrap: 'anywhere' }}>{screenName(s)}</TableCell><TableCell>{s.app}</TableCell><TableCell>{s.total}</TableCell><TableCell>{formatDateTime(s.lastSeenAt)}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

function ByHand({ data }: Readonly<{ data: Front }>) {
  const link = useLink();
  if (data.manual.items.length === 0) return <Empty>No manual run is open.</Empty>;
  return (
    <Rows label="Open manual runs" heads={['Run', 'Project', 'Left', 'Failed or blocked', 'Due']}>
      {data.manual.items.map((run) => (
        <TableRow key={run.id}>
          <TableCell><To href={link('manual-runs', { run: run.id })}>{run.name}</To></TableCell><TableCell>{run.projectName}</TableCell>
          <TableCell>{run.left} of {run.total}</TableCell><TableCell>{run.failed}</TableCell><TableCell>{run.dueDate ? formatDate(run.dueDate) : '—'}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

function Scans({ data }: Readonly<{ data: Front }>) {
  const link = useLink();
  if (data.code.length === 0) return <Empty>Your CI has not sent a code report yet.</Empty>;
  return (
    <Rows label="Code quality" heads={['Project', 'Gate', 'Bugs', 'Security problems', 'When']}>
      {data.code.map((r) => (
        <TableRow key={r.id}>
          <TableCell><To href={link('code', { project: r.project })}>{r.projectName}</To></TableCell><TableCell><Gate gate={r.gate} /></TableCell>
          <TableCell>{r.bugs ?? '—'}</TableCell><TableCell>{r.vulnerabilities ?? '—'}</TableCell><TableCell>{formatDateTime(r.at)}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

function Lately({ data }: Readonly<{ data: Front }>) {
  const link = useLink();
  const bugs = Object.values(data.openBugs).reduce((sum, n) => sum + n, 0);
  const serious = (data.openBugs.critical ?? 0) + (data.openBugs.high ?? 0);
  const all = (section: string) => <To href={link(section)}>See all</To>;
  return (
    <>
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(180px, 1fr))', gap: 1.5 }}>
        <Stat label="Passing runs" value={data.runs.passed} hint={`In the last ${data.days} days`} />
        <Stat label="Failed runs" value={data.runs.failed} hint={`In the last ${data.days} days`} />
        <Stat label="Open bugs" value={bugs} hint={`${serious} of them serious`} />
        <Stat label="Crashed screens" value={data.crashed} hint={`In the last ${data.days} days`} />
        <Stat label="Open manual runs" value={data.manual.open} />
        <Stat label="Late test cases" value={data.lateCases} hint="Past the day they were due" />
      </Box>
      <Card title="Projects" action={all('quality')}><Projects /></Card>
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 1.5 }}>
        <Card title="Failed runs" action={all('runs')}><Failed data={data} /></Card>
        <Card title="Crashed screens" action={all('screens')}><Crashed data={data} /></Card>
        <Card title="Open manual runs" action={all('manual-runs')}><ByHand data={data} /></Card>
        <Card title="Code quality" action={all('code')}><Scans data={data} /></Card>
      </Box>
    </>
  );
}

export function Overview({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Front>(`${orgApi(org.slug)}/front`);
  const summary = useApi<Summary>(withQuery(`${orgApi(org.slug)}/summary`, new URLSearchParams({ tz: Intl.DateTimeFormat().resolvedOptions().timeZone }).toString()));
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Every project at a glance." />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && <Lately data={data} />}
      {summary.data && <ChartGrid charts={summary.data.charts} />}
    </Stack>
  );
}
