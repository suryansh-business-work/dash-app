import { canManage, Card, errorMessage, FormDialog, FormSelect, FormText, moduleApi, notifyError, notifySuccess, type RecordPage, request, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type InstallLog, type InstallLogLine, type InstallsImport } from './api.ts';
import { Dashboard } from './Dashboards.tsx';
import { when } from './format.ts';
import { Loaded } from './Shared.tsx';

const PLATFORMS = [['ios', 'iPhone and iPad'], ['android', 'Android'], ['desktop', 'Computer'], ['web', 'Web app']].map(([value, label]) => ({ value: value!, label }));

const schema = y.object({
  source: y.string().required('Choose the app'),
  platform: y.string().required('Choose a platform'),
  file: y.string().required('Choose a file or paste its lines'),
});

const count = (n: number) => n.toLocaleString();

/** What a file holds, before and after it is brought in. */
export function importLine(p: InstallsImport): string {
  if (!p.first) return 'This file has no line that can be used.';
  const days = p.days === 1 ? 'on 1 day' : `on ${count(p.days)} days`;
  const replaced = p.replaced ? ` ${count(p.replaced)} of them already have numbers, which are replaced.` : '';
  return `${count(p.installs)} downloads ${days}, from ${p.first} to ${p.last}.${replaced}`;
}

function ImportDialog({ onClose, onSaved }: Readonly<{ onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const sources = useApi<RecordPage>(`${moduleApi(org.slug, 'sources')}?pageSize=100`);
  const [seen, setSeen] = useState<InstallsImport | null>(null);
  const form = useSchemaForm(schema, {
    defaultValues: { source: '', platform: 'ios', file: '' },
    // The first press checks the file, the second brings it in.
    onSubmit: async (v) => {
      const told = await request<InstallsImport>(analyticsApi(org.slug, 'installs/import'), { method: 'POST', body: { ...v, preview: !seen } });
      if (!seen) {
        setSeen(told);
        return;
      }
      notifySuccess(`${count(told.installs)} downloads brought in.`);
      onSaved();
      onClose();
    },
  });
  const read = async (chosen: File) => {
    try {
      form.setValue('file', await chosen.text(), { shouldValidate: true });
      setSeen(null);
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const wrong = seen !== null && (seen.wrong > 0 || seen.days === 0);
  return (
    <FormDialog title="Bring in past downloads" form={form} submitLabel={seen && !wrong ? 'Bring them in' : 'Check the file'} onClose={onClose}>
      <Typography variant="body2" color="text.secondary">
        The CSV file a store gives you, or your own: a column with the day (2026-12-31) and one with the downloads; country and platform if you have them.
      </Typography>
      <FormSelect name="source" label="App" options={(sources.data?.items ?? []).map((s) => ({ value: s.id, label: String(s.values.name) }))} onChange={() => setSeen(null)} />
      <FormSelect name="platform" label="Platform" options={PLATFORMS} hint="For lines that do not name one." onChange={() => setSeen(null)} />
      <Box>
        <Button component="label" color="inherit" variant="outlined" sx={{ minHeight: 44 }}>
          Choose a CSV file
          <input
            type="file" accept=".csv,.tsv,.txt,text/csv,text/plain" hidden aria-label="File of downloads"
            onChange={(e) => {
              const chosen = e.target.files?.[0];
              e.target.value = '';
              if (chosen) void read(chosen);
            }}
          />
        </Button>
      </Box>
      <FormText name="file" label="Lines of the file" multiline minRows={4} maxRows={10} onChange={() => setSeen(null)} />
      {seen && (
        <Alert severity={wrong ? 'error' : 'info'} role="status">
          {importLine(seen)}
          {seen.wrong > 0 && (
            <>
              <Box component="p" sx={{ my: 1 }}>{seen.wrong === 1 ? '1 line is wrong. Correct it and check again.' : `${count(seen.wrong)} lines are wrong. Correct them and check again.`}</Box>
              <Box component="ul" sx={{ m: 0, pl: 2 }}>{seen.problems.map((p) => <li key={p.line}>{`Line ${p.line}: ${p.problem}`}</li>)}</Box>
            </>
          )}
        </Alert>
      )}
    </FormDialog>
  );
}

const VIA = { key: 'Job with a key', file: 'File', assistant: 'Assistant' } as const;

/** The days a line of the log holds, as "2026-12-01" or "2026-12-01 to 2026-12-07". */
export function logDays(line: Pick<InstallLogLine, 'first' | 'last'>): string {
  if (!line.first) return '—';
  return line.first === line.last ? line.first : `${line.first} to ${line.last}`;
}

/** Every time numbers came in, newest first, and why a try was turned away. */
function HowNumbersCame() {
  const { org } = usePortal();
  const [page, setPage] = useState(1);
  const state = useApi<InstallLog>(`${analyticsApi(org.slug, 'installs/log')}?page=${page}`);
  return (
    <Card title="How the numbers came in">
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={1.5}>
            {d.total === 0 ? (
              <Typography variant="body2">No numbers have come in yet.</Typography>
            ) : (
              <Box sx={{ overflowX: 'auto' }}>
                <Table size="small" aria-label="How the numbers came in">
                  <TableHead>
                    <TableRow>
                      <TableCell>When</TableCell><TableCell>How</TableCell><TableCell>App</TableCell><TableCell>Days</TableCell><TableCell align="right">Downloads</TableCell><TableCell>Result</TableCell>
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {d.items.map((l) => (
                      <TableRow key={`${l.at}|${l.via}|${l.sourceId}|${l.by}`}>
                        <TableCell>{when(l.at)}</TableCell>
                        <TableCell>{VIA[l.via]}{l.by ? ` · ${l.by}` : ''}</TableCell>
                        <TableCell>{l.source || '—'}</TableCell>
                        <TableCell>{logDays(l)}</TableCell>
                        <TableCell align="right">{l.installs === null ? '—' : count(l.installs)}</TableCell>
                        <TableCell>{l.ok ? <Chip size="small" color="success" label="Taken" /> : <Chip size="small" color="error" label={`Turned away: ${l.problem}`} />}</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </Box>
            )}
            {d.total > d.pageSize && <Pagination count={Math.ceil(d.total / d.pageSize)} page={page} onChange={(_, p) => setPage(p)} aria-label="Pages of the log" />}
          </Stack>
        )}
      </Loaded>
    </Card>
  );
}

/** How the store numbers get here: which days are still missing, a file, or the address for a job of your own. */
function StoreNumbers({ onSaved }: Readonly<{ onSaved: () => void }>) {
  const { org } = usePortal();
  const [importing, setImporting] = useState(false);
  const state = useApi<{ days: string[] }>(analyticsApi(org.slug, 'installs/missing'));
  return (
    <Card title="Numbers of the app stores" action={<Button variant="outlined" color="inherit" onClick={() => setImporting(true)}>Bring in a file</Button>}>
      <Stack spacing={1.5}>
        <Loaded state={state}>
          {({ days }) => (
            <Typography variant="body2">
              {days.length === 0 ? 'Every one of the last 31 days has a number.' : `${days.length} of the last 31 days have no number yet: ${days.slice(0, 7).join(', ')}${days.length > 7 ? ' and more' : ''}.`}
            </Typography>
          )}
        </Loaded>
        <Typography variant="body2" color="text.secondary">
          A job of your own can send them every day: POST to /api/analytics/installs with the ingestion key of the app in x-analytics-key and a body like the one below. A day sent again replaces its number. First starts are counted from the app_install event your app sends.
        </Typography>
        <Box component="pre" tabIndex={0} role="region" aria-label="Example of a body" sx={{ m: 0, p: 1.5, overflowX: 'auto', bgcolor: 'action.hover', borderRadius: 1, fontSize: '0.8125rem' }}>
          {'{ "days": [{ "day": "2026-12-01", "platform": "ios", "country": "IN", "installs": 42 }] }'}
        </Box>
      </Stack>
      {importing && <ImportDialog onClose={() => setImporting(false)} onSaved={() => { state.reload(); onSaved(); }} />}
    </Card>
  );
}

/** App downloads: what the stores counted, first starts of the app, and who signed up after that. */
export function AppDownloads({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const [round, setRound] = useState(0);
  return (
    <Stack spacing={3}>
      <Dashboard
        key={round}
        title={title}
        area="installs"
        description="Downloads as the app stores counted them, first starts of the app on a device, and the sign-ups that followed on it."
        empty="Nothing was downloaded or started in this period, or nobody sent it yet."
      />
      {canManage(session, org) && <StoreNumbers onSaved={() => setRound((n) => n + 1)} />}
      {canManage(session, org) && <HowNumbersCame key={round} />}
    </Stack>
  );
}
