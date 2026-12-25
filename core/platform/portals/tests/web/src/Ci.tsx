/** Connecting a CI: the tokens of a project, and what to paste into the CI so it sends its results. */
import {
  Card, CodeBlock, DataTable, formatDateTime, FormDialog, FormSelect, FormText, Loading, notifyError, notifySuccess, orgApi, Problem, request, SectionHeader, UrlTabs, useApi,
  useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { CiToken, CiTokens } from './api.ts';
import { Chip, Rows, useAct, WithProject } from './common.tsx';
import { tokenSchema } from './schemas.ts';
import { checkToken, CODE_REPORT, curlCoverage, curlInventory, curlQuality, curlResults, githubActions, JSON_REPORT, LOAD_REPORT, PARAMS } from './snippets.ts';

const LASTS = [{ value: '30', label: '30 days' }, { value: '90', label: '90 days' }, { value: '365', label: 'A year' }];

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    notifySuccess('Copied.');
  } catch {
    notifyError('Your browser did not allow copying. Select the text and copy it yourself.');
  }
}

export function Snippet({ label, text }: Readonly<{ label: string; text: string }>) {
  return (
    <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>
      <div style={{ width: '100%' }}><CodeBlock label={label} text={text} /></div>
      <Button color="inherit" variant="outlined" aria-label={`Copy: ${label}`} onClick={() => void copy(text)}>Copy</Button>
    </Stack>
  );
}

function NewToken({ project, onMade, onClose }: Readonly<{ project: string; onMade: (secret: string) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(tokenSchema, {
    defaultValues: { name: '', expiresInDays: '' },
    onSubmit: async (token) => onMade((await request<{ secret: string }>(`${orgApi(org.slug)}/ci/tokens`, { method: 'POST', body: { project, ...token } })).secret),
  });
  return (
    <FormDialog form={form} title="New token" submitLabel="Make token" description="Make one per CI, so you can stop one without the others." onClose={onClose}>
      <FormText name="name" label="What it is for" placeholder="GitHub Actions" />
      <FormSelect name="expiresInDays" label="Works for" none="Until it is revoked" options={LASTS} />
    </FormDialog>
  );
}

function Secret({ secret, onClose }: Readonly<{ secret: string; onClose: () => void }>) {
  return (
    <Dialog open maxWidth="sm" fullWidth aria-labelledby="token-title">
      <DialogTitle id="token-title">Copy the token now</DialogTitle>
      <DialogContent>
        <Stack spacing={1.5}>
          <Alert severity="warning">It is shown only this once. Keep it in your CI as a secret named TESTS_TOKEN, never in your code.</Alert>
          <Snippet label="Token" text={secret} />
        </Stack>
      </DialogContent>
      <DialogActions><Button variant="contained" onClick={onClose}>I have copied it</Button></DialogActions>
    </Dialog>
  );
}

function Tokens({ project, data, reload }: Readonly<{ project: string; data: CiTokens; reload: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const [making, setMaking] = useState(false);
  const [secret, setSecret] = useState('');
  const revoke = async (token: CiToken) => {
    if (!await confirm({ title: `Revoke ${token.name}?`, message: 'A CI that still uses it can no longer send results. This cannot be undone.', confirmLabel: 'Revoke', destructive: true })) return;
    await act(() => request(`${orgApi(org.slug)}/ci/tokens/${token.id}`, { method: 'DELETE' }), 'Token revoked.');
    reload();
  };
  return (
    <Card title="Tokens" action={data.manages && <Button variant="contained" onClick={() => setMaking(true)}>New token</Button>}>
      {!data.manages && <Typography variant="body2" color="text.secondary">Only an owner or an admin can make and revoke tokens.</Typography>}
      <DataTable
        tableId="tests.tokens" ariaLabel="Tokens" savedViews={false} exportFormats={[]} searchable={false} rows={data.items} getRowId={(t) => t.id} emptyText="No tokens yet for this project."
        columns={[
          { field: 'name', header: 'For' },
          { field: 'hint', header: 'Token', sortable: false },
          { field: 'status', header: 'Status', render: (t) => <Chip value={t.status} /> },
          { field: 'lastUsedAt', header: 'Last used', type: 'datetime', render: (t) => (t.lastUsedAt ? formatDateTime(t.lastUsedAt) : 'Never') },
          { field: 'expiresAt', header: 'Works until', type: 'datetime', render: (t) => (t.expiresAt ? formatDateTime(t.expiresAt) : 'It is revoked') },
          { field: 'createdBy', header: 'Made by' },
          ...(data.manages ? [{
            field: 'actions', header: 'Actions', sortable: false, filterable: false,
            render: (t: CiToken) => t.status === 'active' && <Button color="error" disabled={busy} aria-label={`Revoke ${t.name}`} onClick={() => void revoke(t)}>Revoke</Button>,
          }] : []),
        ]}
      />
      {making && <NewToken project={project} onClose={() => setMaking(false)} onMade={(made) => { setMaking(false); setSecret(made); reload(); }} />}
      {secret && <Secret secret={secret} onClose={() => setSecret('')} />}
    </Card>
  );
}

function HowTo({ address, chunkBytes }: Readonly<{ address: string; chunkBytes: number }>) {
  return (
    <Card title="Send results">
      <UrlTabs
        label="Ways to send results"
        items={[
          {
            value: 'github', label: 'GitHub Actions',
            content: (
              <Stack spacing={1}>
                <Typography variant="body2">Save the token as a repository secret named TESTS_TOKEN, then add this step after your tests. Change the two file names at the end to the ones your tests write.</Typography>
                <Snippet label="Step of a GitHub Actions job" text={githubActions(address, chunkBytes)} />
              </Stack>
            ),
          },
          {
            value: 'curl', label: 'Any other CI',
            content: (
              <Stack spacing={1.5}>
                <Typography variant="body2">
                  Any CI that can run curl (7.87 or newer) works. One request holds up to {Math.floor(chunkBytes / 1000)} KB; send a bigger report in pieces with chunk and chunks, as the GitHub Actions step does.
                </Typography>
                <Snippet label="Check the token" text={checkToken(address)} />
                <Snippet label="Send JUnit XML" text={curlResults(address)} />
                <Snippet label="Send coverage (lcov, or Istanbul's coverage-summary.json)" text={curlCoverage(address)} />
              </Stack>
            ),
          },
          {
            value: 'format', label: 'What to send',
            content: (
              <Stack spacing={1.5}>
                <Typography variant="body2">Most test tools write JUnit XML. If yours does not, send this JSON. Figures under metrics are shown with the run, so a load test can send its response times.</Typography>
                <Snippet label="JSON report" text={JSON_REPORT} />
                <Typography variant="body2">A load test can also send how its figures went over time, and every address it called.</Typography>
                <Snippet label="Load test" text={LOAD_REPORT} />
                <Typography variant="body2">What SonarQube or another scanner found goes to its own address, after the scan. Send the worst findings first, at most 200.</Typography>
                <Snippet label="Send a code report" text={curlQuality(address)} />
                <Snippet label="Code report" text={CODE_REPORT} />
                <Typography variant="body2">To see where tests and mocks are missing, count them per folder and send the count. Change the folders and the words to the ones of your code.</Typography>
                <Snippet label="Count tests and mocks" text={curlInventory(address)} />
                <Rows label="Values in the address" heads={['Value', 'What it is for']}>
                  {PARAMS.map(([name, use]) => <TableRow key={name}><TableCell sx={{ fontFamily: 'monospace' }}>{name}</TableCell><TableCell>{use}</TableCell></TableRow>)}
                </Rows>
              </Stack>
            ),
          },
        ]}
      />
    </Card>
  );
}

function Project({ id, picker }: Readonly<{ id: string; picker: ReactNode }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<CiTokens>(`${orgApi(org.slug)}/ci/tokens?project=${encodeURIComponent(id)}`);
  return (
    <>
      {picker}
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && (
        <>
          <Tokens project={id} data={data} reload={reload} />
          <HowTo address={data.address} chunkBytes={data.chunkBytes} />
        </>
      )}
    </>
  );
}

export function Ci({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Your CI runs the tests and sends the results here. This portal never runs your code." />
      <WithProject>{(project, picker) => <Project key={project.id} id={project.id} picker={picker} />}</WithProject>
    </Stack>
  );
}
