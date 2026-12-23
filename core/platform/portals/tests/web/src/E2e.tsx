/** End to end runs of the platform team: start one in the CI, see how the earlier ones went, and the safety mode around a run. */
import {
  Card, Empty, formatDateTime, Form, FormSubmit, FormText, Loading, notifySuccess, orgApi, Problem, request, SectionHeader, usePolling, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import type { E2eRuns } from './api.ts';
import { textOf } from './api.ts';
import { Chip, Rows, To, useAct, useLink } from './common.tsx';
import { e2eStartSchema, suiteList } from './schemas.ts';

const ACTIVE = ['starting', 'started'];

function Safety({ data, reload }: Readonly<{ data: E2eRuns; reload: () => void }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const { safety } = data;
  if (safety?.values.active !== true) return null;
  const until = textOf(safety, 'until');
  const end = () => act(async () => {
    await request(`${orgApi(org.slug)}/e2e/safety/end`, { method: 'POST', body: {} });
    reload();
  }, 'Safety mode ended.');
  return (
    <Alert severity="warning" action={<Button color="inherit" disabled={busy} onClick={() => void end()}>End safety mode</Button>}>
      Safety mode is on: messages to real people are held while the run is on{until && `, at most until ${formatDateTime(until)}`}.
    </Alert>
  );
}

function Start({ data, reload }: Readonly<{ data: E2eRuns; reload: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(e2eStartSchema, {
    defaultValues: { ref: data.ref, suites: data.suites.join(', ') },
    onSubmit: async ({ ref, suites }) => {
      const list = suiteList(suites);
      await request(`${orgApi(org.slug)}/e2e/runs`, { method: 'POST', body: { ...(ref ? { ref } : {}), ...(list.length ? { suites: list } : {}) } });
      notifySuccess('The run is starting. Its results arrive when your CI is done.');
      reload();
    },
  });
  return (
    <Card title="Start a run">
      <Form form={form} label="Start a run" spacing={1.5}>
        <Stack direction={{ xs: 'column', md: 'row' }} spacing={1.5}>
          <FormText name="ref" label="Branch or tag" hint="Leave empty for the one in the settings." />
          <FormText name="suites" label="Suites" hint="Separate them with commas; empty runs the ones in the settings, or all." />
        </Stack>
        <Stack direction="row"><FormSubmit disabled={!data.ready} busyLabel="Starting…">Start run</FormSubmit></Stack>
      </Form>
    </Card>
  );
}

export function E2e({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const link = useLink();
  const { data, error, reload } = useApi<E2eRuns>(`${orgApi(org.slug)}/e2e/runs`);
  usePolling(reload, { intervalMs: 5000, enabled: Boolean(data?.items.some((run) => ACTIVE.includes(textOf(run, 'status')))) });
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Start the end to end tests in your CI, and see how each run went." />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && (
        <>
          <Safety data={data} reload={reload} />
          {!data.ready && <Alert severity="info">Choose the repository and workflow under <To inText href={link('e2e-settings')}>End to end settings</To> before you start a run.</Alert>}
          <Start data={data} reload={reload} />
          <Card title="Runs">
            {data.items.length === 0 ? <Empty>No run was started from here yet.</Empty> : (
              <Rows label="Runs" heads={['Started', 'By', 'How', 'Branch', 'Suites', 'Status', 'Result']}>
                {data.items.map((run) => (
                  <TableRow key={run.id}>
                    <TableCell>{formatDateTime(run.createdAt)}</TableCell>
                    <TableCell>{textOf(run, 'startedBy')}</TableCell>
                    <TableCell>{textOf(run, 'trigger') === 'schedule' ? 'Schedule' : 'By hand'}</TableCell>
                    <TableCell>{textOf(run, 'ref')}</TableCell>
                    <TableCell>{Array.isArray(run.values.suites) && run.values.suites.length ? run.values.suites.join(', ') : 'All'}</TableCell>
                    <TableCell><Chip value={textOf(run, 'status')} /></TableCell>
                    <TableCell>{textOf(run, 'message')}</TableCell>
                  </TableRow>
                ))}
              </Rows>
            )}
          </Card>
        </>
      )}
    </Stack>
  );
}
