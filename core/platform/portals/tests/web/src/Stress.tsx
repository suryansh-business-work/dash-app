/** Stress tests of the platform team, on the staging host only: start one, watch it while it runs, and stop it. */
import {
  Card, Empty, formatDateTime, Form, FormNumber, FormSelect, FormSubmit, FormText, Loading, notifySuccess, orgApi, type PortalRecord, Problem, request, SectionHeader, Stat, TrendChart, useApi,
  useChoices, usePolling, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import type { StressLive, StressRuns, StressSample } from './api.ts';
import { duration, numberOf, percent, textOf } from './api.ts';
import { Chip, grid, Rows, To, useAct, useLink, useUrl } from './common.tsx';
import { stressStartSchema } from './schemas.ts';

const figure = (run: PortalRecord, key: string): string => String(numberOf(run, key) ?? 0);

function NewTest({ data, onStarted }: Readonly<{ data: StressRuns; onStarted: (id: string) => void }>) {
  const { org } = usePortal();
  const scenarios = useChoices('stress-runs', 'scenario');
  const form = useSchemaForm(stressStartSchema(data.maxUsers, data.maxDurationSeconds, data.allowedHost), {
    defaultValues: {
      scenario: scenarios.initial('load'), users: Math.min(10, data.maxUsers), durationSeconds: Math.min(60, data.maxDurationSeconds), rampSeconds: Math.min(10, data.maxDurationSeconds),
      target: `https://${data.allowedHost}/`,
    },
    onSubmit: async (test) => {
      const run = await request<PortalRecord>(`${orgApi(org.slug)}/stress/runs`, { method: 'POST', body: test });
      notifySuccess('The stress test is queued. Its runner picks it up in a moment.');
      onStarted(run.id);
    },
  });
  return (
    <Card title="Start a stress test">
      <Form form={form} label="Start a stress test" spacing={1.5}>
        <Box sx={grid}>
          <FormSelect name="scenario" label="Scenario" options={scenarios.offered()} />
          <FormNumber name="users" label="Users" hint={`At most ${data.maxUsers} at once.`} />
          <FormNumber name="durationSeconds" label="Duration (seconds)" hint={`At most ${data.maxDurationSeconds} seconds.`} />
          <FormNumber name="rampSeconds" label="Ramp (seconds)" hint="Time to reach all users; 0 starts them at once." />
        </Box>
        <FormText name="target" label="Address to load" hint={`Only https addresses on ${data.allowedHost}.`} />
        <Stack direction="row"><FormSubmit busyLabel="Starting…">Start stress test</FormSubmit></Stack>
      </Form>
    </Card>
  );
}

/** How full DashApp's own server was at each report that Tech answered. */
function ServerLoad({ samples }: Readonly<{ samples: StressSample[] }>) {
  const known = samples.filter((s) => s.serverCpu !== null);
  if (known.length === 0) return null;
  const line = (key: 'serverCpu' | 'serverMemory', label: string) => ({ key, label, data: known.map((s) => Number(s[key]) / 100) });
  return (
    <TrendChart
      title="Server in use" description="The server DashApp runs on. A staging host on another machine is not in it." axis="category" format="percent"
      labels={known.map((s) => s.at.slice(11, 19))} series={[line('serverCpu', 'Processor'), line('serverMemory', 'Memory')]}
    />
  );
}

function Live({ id, onChanged }: Readonly<{ id: string; onChanged: () => void }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const { data, error, reload } = useApi<StressLive>(`${orgApi(org.slug)}/stress/runs/${id}`);
  usePolling(() => { reload(); onChanged(); }, { intervalMs: 3000, enabled: data?.live === true });
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const { run } = data;
  const stop = () => act(async () => {
    await request(`${orgApi(org.slug)}/stress/runs/${id}/stop`, { method: 'POST', body: {} });
    reload();
    onChanged();
  }, 'Stopping: the runner stops at its next report.');
  return (
    <Card title={textOf(run, 'title')} action={data.live && <Button color="inherit" variant="outlined" disabled={busy} onClick={() => void stop()}>Stop</Button>}>
      <Stack spacing={1.5}>
        <Box sx={{ ...grid, gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))' }}>
          <Stat label="Status" value={<Chip value={textOf(run, 'status')} />} hint={data.live ? 'Updates by itself' : 'Over'} />
          <Stat label="Users" value={figure(run, 'peakUsers')} hint={`of ${figure(run, 'users')}`} />
          <Stat label="Requests per second" value={figure(run, 'rps')} />
          <Stat label="Requests" value={figure(run, 'requests')} />
          <Stat label="Failing" value={percent(numberOf(run, 'errorRate'))} hint={`${figure(run, 'errors')} errors`} />
          <Stat label="Slowest 5%" value={duration(numberOf(run, 'p95Ms'))} hint={`median ${duration(numberOf(run, 'p50Ms'))}`} />
        </Box>
        {textOf(run, 'message') && <Alert severity={textOf(run, 'status') === 'completed' ? 'success' : 'warning'}>{textOf(run, 'message')}</Alert>}
        <ServerLoad samples={data.samples} />
        {data.samples.length === 0 ? <Empty>No report came in yet.</Empty> : (
          <Rows label="Reports" heads={['At', 'Users', 'Requests per second', 'Errors', 'Median', '95th', '99th', 'Server']}>
            {[...data.samples].reverse().slice(0, 15).map((s) => (
              <TableRow key={s.at}>
                <TableCell>{formatDateTime(s.at)}</TableCell>
                <TableCell>{s.users}</TableCell>
                <TableCell>{s.rps}</TableCell>
                <TableCell>{s.errors}</TableCell>
                <TableCell>{duration(s.p50Ms)}</TableCell>
                <TableCell>{duration(s.p95Ms)}</TableCell>
                <TableCell>{duration(s.p99Ms)}</TableCell>
                <TableCell>{s.serverCpu === null ? '—' : `${s.serverCpu}% processor, ${s.serverMemory}% memory`}</TableCell>
              </TableRow>
            ))}
          </Rows>
        )}
      </Stack>
    </Card>
  );
}

export function Stress({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const link = useLink();
  const url = useUrl();
  const scenarios = useChoices('stress-runs', 'scenario');
  const { data, error, reload } = useApi<StressRuns>(`${orgApi(org.slug)}/stress/runs`);
  const open = url.get('stress');
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Load the staging host with virtual users, and watch what it can take." />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && !data.enabled && <Alert severity="info">Stress tests are switched off. Choose the workflow and the staging host under <To inText href={link('stress-settings')}>Stress test settings</To> to switch them on.</Alert>}
      {data?.enabled && <NewTest data={data} onStarted={(id) => { url.set({ stress: id }); reload(); }} />}
      {open && <Live key={open} id={open} onChanged={reload} />}
      {data && (
        <Card title="Stress tests">
          {data.items.length === 0 ? <Empty>No stress test was started yet.</Empty> : (
            <Rows label="Stress tests" heads={['Started', 'By', 'Scenario', 'Users', 'Status', 'Failing', '']}>
              {data.items.map((run) => (
                <TableRow key={run.id} selected={run.id === open}>
                  <TableCell>{formatDateTime(run.createdAt)}</TableCell>
                  <TableCell>{textOf(run, 'startedBy')}</TableCell>
                  <TableCell>{scenarios.label(run.values.scenario)}</TableCell>
                  <TableCell>{figure(run, 'users')}</TableCell>
                  <TableCell><Chip value={textOf(run, 'status')} /></TableCell>
                  <TableCell>{percent(numberOf(run, 'errorRate'))}</TableCell>
                  <TableCell><Button size="small" color="inherit" onClick={() => url.set({ stress: run.id })}>Watch</Button></TableCell>
                </TableRow>
              ))}
            </Rows>
          )}
        </Card>
      )}
    </Stack>
  );
}
