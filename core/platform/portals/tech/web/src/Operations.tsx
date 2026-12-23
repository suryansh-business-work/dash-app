/**
 * Operations: runtime health (errors, crashes and warnings over a window, next to the releases that shipped), package
 * updates graded against the newest versions, which environment keys each service has set, and whether each of
 * dashapp's own portals is well.
 */
import { Card, DayBars, DetailDrawer, formatDateTime, ScrollBox, SectionHeader, Stat, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  environmentsPath, failuresPath, packagesPath, portalsPath, refreshPackages, runtimePath, str,
  type EnvMatrix, type PackageReport, type PortalHealthRow, type RouteFailures, type Runtime,
} from './api.ts';
import { EmbeddedModule, Empty, Loaded, Loading, message, Problem, Rows, Stats, Status } from './common.tsx';
import { OwnErrors } from './OwnErrors.tsx';
import { ScheduledJobs } from './ScheduledJobs.tsx';
import { ENVIRONMENT_LABELS } from './schemas.ts';
import { CompareKeys, DriftCard, ImportKeys, ImportPackages } from './Upkeep.tsx';

export const WINDOWS: Array<[number, string]> = [[1, 'Last hour'], [6, 'Last 6 hours'], [24, 'Last 24 hours'], [72, 'Last 3 days'], [168, 'Last 7 days'], [720, 'Last 30 days']];

/** Errors per hour (or day) as bars; crashes darker at the foot. */
function Trend({ trend }: Readonly<{ trend: Runtime['trend'] }>) {
  return (
    <DayBars
      label={`Errors per ${trend.bucket}`} height={120}
      bars={trend.points.map((p) => ({
        key: p.at, text: `${formatDateTime(p.at)}: ${p.errors} errors, ${p.crashes} crashes, ${p.warnings} warnings`,
        parts: [{ value: p.warnings, color: 'warning.light' }, { value: p.errors - p.crashes, color: 'error.light' }, { value: p.crashes, color: 'error.dark' }],
      }))}
    />
  );
}

export function RuntimeHealth({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const [hours, setHours] = useState(24);
  const data = useApi<Runtime>(runtimePath(org.slug, hours));
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const r = data.data!;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="What the apps reported while people used them. A spike right after a release is the first place to look."
        actions={
          <TextField select label="Window" value={hours} onChange={(e) => setHours(Number(e.target.value))} size="small" sx={{ minWidth: 180 }}>
            {WINDOWS.map(([h, label]) => <MenuItem key={h} value={h}>{label}</MenuItem>)}
          </TextField>
        }
      />
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
        <Stat label="Errors" value={r.totals.errors} />
        <Stat label="Crashes" value={r.totals.crashes} />
        <Stat label="Warnings" value={r.totals.warnings} />
        <Stat label="Reports" value={r.totals.events} />
      </Box>
      <Card title={r.trend.bucket === 'hour' ? 'Per hour' : 'Per day'}>
        {r.totals.events === 0 ? <Empty>Nothing reported in this window.</Empty> : <Trend trend={r.trend} />}
        {r.deployments.length > 0 && (
          <Typography variant="caption" color="text.secondary" component="div" sx={{ mt: 1 }}>
            Released in this window: {r.deployments.map((d) => `${d.release ?? '?'} (${d.environment ?? '?'}, ${d.date})`).join(' · ')}
          </Typography>
        )}
      </Card>
      <Card title="By app">
        {r.apps.length === 0 ? <Empty>No app reported anything.</Empty> : (
          <ScrollBox label="By app">
            <Table size="small" aria-label="By app">
              <TableHead>
                <TableRow>
                  <TableCell>App</TableCell>
                  <TableCell align="right">Crashes</TableCell>
                  <TableCell align="right">Errors</TableCell>
                  <TableCell align="right">Warnings</TableCell>
                  <TableCell>Last report</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {r.apps.map((a) => (
                  <TableRow key={a.app}>
                    <TableCell>{a.app}</TableCell>
                    <TableCell align="right">{a.crashes}</TableCell>
                    <TableCell align="right">{a.errors}</TableCell>
                    <TableCell align="right">{a.warnings}</TableCell>
                    <TableCell>{formatDateTime(a.lastAt)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5 }}>
        <Failures title="Failing routes" hours={hours} of="page" rows={r.routes.map((x) => ({ name: x.page, ...x }))} />
        <Failures title="Failing operations" hours={hours} of="operation" rows={r.operations.map((x) => ({ name: x.operation, ...x }))} />
      </Box>
      {session.user.admin && <OwnErrors org={org.slug} />}
      {session.user.admin && <ScheduledJobs org={org.slug} />}
      <EmbeddedModule module="runtime-errors" title="All reports" />
    </Stack>
  );
}

type FailuresProps = Readonly<{ title: string; hours: number; of: 'page' | 'operation'; rows: Array<{ name: string; failures: number; lastMessage: string }> }>;

function Failures({ title, hours, of, rows }: FailuresProps) {
  const { org } = usePortal();
  const [opened, setOpened] = useState<string | null>(null);
  return (
    <Card title={title}>
      {rows.length === 0 ? <Empty>None.</Empty> : (
        <ScrollBox label={title}>
          <Table size="small" aria-label={title}>
            <TableBody>
              {rows.map((x) => (
                <TableRow key={x.name}>
                  <TableCell sx={{ fontFamily: 'monospace' }}>{x.name}<Typography variant="caption" color="text.secondary" component="div">{x.lastMessage}</Typography></TableCell>
                  <TableCell align="right">{x.failures}</TableCell>
                  <TableCell align="right"><Button color="inherit" aria-label={`Details: ${x.name}`} onClick={() => setOpened(x.name)}>Details</Button></TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      <DetailDrawer open={opened !== null} onClose={() => setOpened(null)} title={opened} subtitle={title}>
        {opened && (
          <Loaded<RouteFailures> path={failuresPath(org.slug, hours, of, opened)}>
            {({ total, messages, latest }) => (
              <Stack spacing={2}>
                <Typography variant="body2">Failed {total === 1 ? 'once' : `${total} times`} in this window.</Typography>
                <Rows label="What went wrong" head={['Message', 'Times', 'Last']} empty="Nothing in this window any more." rows={messages.map((m) => ({ key: m.message, cells: [m.message, m.failures, formatDateTime(m.lastAt)] }))} />
                <Rows
                  label="Latest reports" head={['When', 'App', 'Message']} empty="No report is kept."
                  rows={latest.map(({ id, values: v }) => ({ key: id, cells: [formatDateTime(str(v.occurredAt)), str(v.app), str(v.message)] }))}
                />
              </Stack>
            )}
          </Loaded>
        )}
      </DetailDrawer>
    </Card>
  );
}

const cacheText = (c: PortalHealthRow['cache']) => {
  if (!c) return '—';
  const hits = c.hits ?? 0;
  const asked = hits + (c.misses ?? 0);
  return asked ? `${c.status}, ${Math.round((hits / asked) * 100)}% of ${asked} answers` : c.status;
};

/** Every portal of dashapp as it answers right now: its database, its events and how much the cache saves. */
export function PortalHealth({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Each portal is asked for its health when this page opens. One that limps still answers, without its events or its cache." />
      <Loaded<{ items: PortalHealthRow[]; at: string }> path={portalsPath(org.slug)}>
        {({ items, at }, reload) => {
          const count = (state: string) => items.filter((p) => p.state === state).length;
          return (
            <>
              <Stats items={[['Fine', count('ok')], ['Some trouble', count('degraded')], ['Down', count('down')], ['Portals', items.length]]} />
              <Card title={`Asked ${formatDateTime(at)}`} action={<Button variant="outlined" color="inherit" onClick={reload}>Ask again</Button>}>
                <Rows
                  label="Portals" head={['Portal', 'State', 'Answered in', 'Database', 'Events', 'Cache']} empty="No portal is set up."
                  rows={items.map((p) => ({
                    key: p.id,
                    cells: [
                      p.name, <div key="s"><Status value={p.state} /> {p.mode && <Status value={p.mode === 'coming-soon' ? p.mode : 'closed'} />}<Typography variant="caption" color="text.secondary" component="div">{p.error}</Typography></div>,
                      `${p.ms} ms`, p.database ?? '—', p.events ?? '—', cacheText(p.cache),
                    ],
                  }))}
                />
              </Card>
            </>
          );
        }}
      </Loaded>
    </Stack>
  );
}

export function PackageUpdates({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const data = useApi<PackageReport>(packagesPath(org.slug));
  const [notice, setNotice] = useState<{ tone: 'success' | 'error'; text: string } | null>(null);
  const [importing, setImporting] = useState(false);
  const [busy, setBusy] = useState(false);
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const r = data.data!;
  const count = (k: string) => r.counts[k] ?? 0;
  const outdated = r.items.filter((i) => ['major', 'minor', 'patch'].includes(i.grade));
  const stale = r.items.filter((i) => i.stale).length;
  const refresh = async () => {
    setBusy(true);
    try {
      const x = await refreshPackages(org.slug);
      setNotice({ tone: 'success', text: `Asked about ${x.checked} packages: ${x.changed} changed, ${x.unanswered} got no answer.` });
    } catch (e) {
      setNotice({ tone: 'error', text: message(e) });
    }
    setBusy(false);
    data.reload();
  };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="A declared range that already installs the newest version is up to date, whatever floor it names. Internal packages are never graded."
        actions={(
          <>
            <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void refresh()}>{busy ? 'Asking…' : 'Ask the registries'}</Button>
            <Button variant="contained" color="inherit" onClick={() => setImporting(true)}>Import a project</Button>
          </>
        )}
      />
      {notice && <Alert severity={notice.tone} onClose={() => setNotice(null)}>{notice.text}</Alert>}
      {stale > 0 && <Alert severity="info">{stale} {stale === 1 ? 'package has' : 'packages have'} a stored grade that no longer matches: ask the registries to save the new ones.</Alert>}
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
        <Stat label="Major behind" value={count('major')} />
        <Stat label="Minor behind" value={count('minor')} />
        <Stat label="Patch behind" value={count('patch')} />
        <Stat label="Up to date" value={count('up-to-date')} />
      </Box>
      <Card title="By project">
        {r.projects.length === 0 ? <Empty>No packages recorded yet.</Empty> : (
          <ScrollBox label="By project">
            <Table size="small" aria-label="By project">
              <TableBody>
                {r.projects.map((p) => (
                  <TableRow key={p.project}>
                    <TableCell>{p.project}</TableCell>
                    <TableCell>{p.total} packages</TableCell>
                    <TableCell>{p.outdated} behind{p.major > 0 && <> <StatusChip label={`${p.major} major`} tone="bad" /></>}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <Card title="Behind">
        {outdated.length === 0 ? <Empty>Everything is up to date.</Empty> : (
          <ScrollBox label="Behind">
            <Table size="small" aria-label="Behind">
              <TableHead>
                <TableRow>
                  <TableCell>Package</TableCell>
                  <TableCell>Project</TableCell>
                  <TableCell>Declared</TableCell>
                  <TableCell>Latest</TableCell>
                  <TableCell>Update</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {outdated.map((i) => (
                  <TableRow key={i.id}>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{str(i.values.package)}</TableCell>
                    <TableCell>{str(i.values.project)}</TableCell>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{str(i.values.range)}</TableCell>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{str(i.values.latest)}</TableCell>
                    <TableCell><Status value={i.grade} /></TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <DriftCard drift={r.drift} />
      <EmbeddedModule module="package-updates" title="All packages" />
      {importing && <ImportPackages onClose={() => setImporting(false)} onDone={(text) => { setImporting(false); setNotice({ tone: 'success', text }); data.reload(); }} />}
    </Stack>
  );
}

/** Keys by service, one column per environment: set, missing, or not used there. Values are never shown. */
export function Environments({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const data = useApi<EnvMatrix>(environmentsPath(org.slug));
  const [open, setOpen] = useState<'file' | 'server' | null>(null);
  const [notice, setNotice] = useState('');
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const m = data.data!;
  const dialog = { onClose: () => setOpen(null), onDone: (text: string) => { setOpen(null); setNotice(text); data.reload(); } };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="The important keys each service needs to run: database, cache, queue, secrets file, public address, signing secrets and ports, listed by name. Keys of outside services (Slack, mail, payments, AI, storage) are kept in Integrations, not here. Secret values stay on the servers and never appear here."
        actions={(
          <>
            <Button variant="outlined" color="inherit" onClick={() => setOpen('server')}>Compare with this server</Button>
            <Button variant="contained" color="inherit" onClick={() => setOpen('file')}>Add from a file</Button>
          </>
        )}
      />
      {notice && <Alert severity="success" onClose={() => setNotice('')}>{notice}</Alert>}
      {m.missing > 0 && <Alert severity="warning">{m.missing === 1 ? '1 required key has' : `${m.missing} required keys have`} no value set.</Alert>}
      <Card>
        {m.rows.length === 0 ? <Empty>No keys recorded yet.</Empty> : (
          <ScrollBox label="Environment keys">
            <Table size="small" aria-label="Environment keys">
              <TableHead>
                <TableRow>
                  <TableCell>Service</TableCell>
                  <TableCell>Key</TableCell>
                  {m.environments.map((e) => <TableCell key={e}>{ENVIRONMENT_LABELS[e] ?? e}</TableCell>)}
                </TableRow>
              </TableHead>
              <TableBody>
                {m.rows.map((row) => (
                  <TableRow key={`${row.service}/${row.name}`}>
                    <TableCell>{row.service}</TableCell>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{row.name}</TableCell>
                    {m.environments.map((e) => {
                      const c = row.cells[e];
                      return (
                        <TableCell key={e}>
                          {!c ? '—' : c.present ? <StatusChip label="Set" tone="good" /> : <StatusChip label={c.required ? 'Missing' : 'Not set'} tone={c.required ? 'bad' : 'neutral'} />}
                        </TableCell>
                      );
                    })}
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <EmbeddedModule module="env-keys" title="All keys" />
      {open === 'file' && <ImportKeys {...dialog} />}
      {open === 'server' && <CompareKeys {...dialog} />}
    </Stack>
  );
}
