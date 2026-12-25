/**
 * Email validations: check an address (syntax, mail server, mailbox, throwaway and role addresses), see how checks
 * went over the last days and by portal, and read the log of every check with what each test found.
 */
import {
  Card, DataTable, formatDateTime, FormDialog, FormText, KeyValues, msg, request, ScrollBox, SectionHeader, Stat, StatusChip, t, useApi, usePortal, useSchemaForm,
  type DataColumn, type FetchRows, type PortalRecord, type Tone,
} from '@dashapp/platform-ui';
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
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useState } from 'react';
import { Viewer } from './Viewer.tsx';
import { bool, CHECK_LABELS, checkEmail, logPath, revalidate, statsPath, str, type Check, type EmailStats, type LogPage, type Validation } from './api.ts';
import { Empty, Loading, Problem, useManager } from './common.tsx';
import { usePortalNames } from './people.tsx';
import { emailSchema } from './schemas.ts';

const VERDICT: Record<string, { label: string; tone: Tone }> = {
  valid: { label: 'Valid', tone: 'good' },
  risky: { label: 'Risky', tone: 'warn' },
  invalid: { label: 'Invalid', tone: 'bad' },
};
export function Verdict({ value }: Readonly<{ value: unknown }>) {
  const v = VERDICT[str(value)];
  return v ? <StatusChip label={v.label} tone={v.tone} /> : <StatusChip label={str(value) || '—'} />;
}

/** Each test's outcome from a stored check; null when a test it depends on failed, so it did not run. */
export function checksOf(v: PortalRecord['values']): Check[] {
  const syntax = bool(v.validSyntax);
  const server = syntax && bool(v.acceptsMail);
  const smtp = server && bool(v.smtpConnected);
  const when = (ran: boolean, passed: boolean) => (ran ? passed : null);
  const outcomes: Array<[string, boolean | null]> = [
    ['syntax', syntax],
    ['mail-server', when(syntax, bool(v.acceptsMail))],
    ['smtp-connection', when(server, bool(v.smtpConnected))],
    ['mailbox-exists', when(smtp, bool(v.deliverable))],
    ['mailbox-enabled', when(smtp, !bool(v.disabled))],
    ['inbox-has-space', when(smtp, !bool(v.fullInbox))],
    ['not-catch-all', when(smtp, !bool(v.catchAll))],
    ['not-disposable', when(syntax, !bool(v.disposable))],
    ['not-role-account', when(syntax, !bool(v.roleAccount))],
  ];
  return outcomes.map(([key, passed]) => ({ key, passed }));
}

/** Share of a total as a whole percent; 0 of 0 is 0. */
export const percent = (part: number, total: number) => (total > 0 ? Math.round((part / total) * 100) : 0);

/** "12 more than before", next to the period of the same length just before. */
export function moved(now: number, before: number): string {
  if (now === before) return 'Same as the period before';
  return `${Math.abs(now - before)} ${now > before ? 'more' : 'fewer'} than the period before`;
}

export function EmailValidations({ title }: Readonly<{ title: string }>) {
  const manager = useManager();
  const [view, setView] = useState<'dashboard' | 'log'>('dashboard');
  const [checking, setChecking] = useState(false);
  const [shown, setShown] = useState<{ record: PortalRecord; checks: Check[] } | null>(null);
  const [tick, setTick] = useState(0);

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Check whether an address can receive mail before you write to it, and see how past checks went."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setChecking(true)}>Check an email</Button>}
      />
      <ToggleButtonGroup exclusive size="small" value={view} onChange={(_, v: 'dashboard' | 'log' | null) => v && setView(v)} aria-label="View">
        <ToggleButton value="dashboard">Dashboard</ToggleButton>
        <ToggleButton value="log">Log</ToggleButton>
      </ToggleButtonGroup>
      {view === 'dashboard' ? <Dashboard key={tick} /> : <Log key={tick} onOpen={(record) => setShown({ record, checks: checksOf(record.values) })} />}
      {checking && (
        <CheckDialog
          onClose={() => setChecking(false)}
          onDone={(v) => {
            setChecking(false);
            setShown(v);
            setTick((t) => t + 1);
          }}
        />
      )}
      {shown && (
        <ResultDialog
          result={shown}
          canRecheck={manager}
          onClose={() => setShown(null)}
          onDone={(v) => {
            setShown(v);
            setTick((t) => t + 1);
          }}
        />
      )}
    </Stack>
  );
}

function Dashboard() {
  const { org } = usePortal();
  const names = usePortalNames();
  const [days, setDays] = useState(30);
  const stats = useApi<EmailStats>(statsPath(org.slug, days));
  if (stats.loading && !stats.data) return <Loading />;
  if (stats.error && !stats.data) return <Problem error={stats.error} retry={stats.reload} />;
  const s = stats.data;
  if (!s) return null;
  const was = s.previous;
  const share = (key: 'valid' | 'risky' | 'invalid') => `${percent(s.verdicts[key], s.total)}%, was ${percent(was.verdicts[key], was.total)}%`;
  const peak = Math.max(1, ...s.days.map((_, i) => s.trend.valid[i]! + s.trend.risky[i]! + s.trend.invalid[i]!));

  return (
    <Stack spacing={2}>
      <TextField select label="Period" value={days} onChange={(e) => setDays(Number(e.target.value))} size="small" sx={{ width: 200 }}>
        <MenuItem value={7}>Last 7 days</MenuItem>
        <MenuItem value={30}>Last 30 days</MenuItem>
        <MenuItem value={90}>Last 90 days</MenuItem>
      </TextField>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'repeat(2, 1fr)', md: 'repeat(5, 1fr)' } }}>
        <Stat label="Checks" value={s.total} hint={moved(s.total, was.total)} />
        <Stat label="Addresses" value={s.unique} hint={moved(s.unique, was.unique)} />
        <Stat label="Valid" value={s.verdicts.valid} hint={share('valid')} />
        <Stat label="Risky" value={s.verdicts.risky} hint={share('risky')} />
        <Stat label="Invalid" value={s.verdicts.invalid} hint={share('invalid')} />
      </Box>
      {s.total === 0 ? <Card><Empty>No checks in this period.</Empty></Card> : (
        <>
          <Card title="Checks per day">
            <Box role="img" aria-label={`Checks per day from ${s.from} to ${s.to}`} sx={{ display: 'flex', alignItems: 'flex-end', gap: '2px', height: 120 }}>
              {s.days.map((d, i) => {
                const parts: Array<[number, string]> = [[s.trend.invalid[i]!, 'error.main'], [s.trend.risky[i]!, 'warning.main'], [s.trend.valid[i]!, 'success.main']];
                return (
                  <Box key={d} title={`${d}: ${parts.reduce((n, [c]) => n + c, 0)}`} sx={{ flex: 1, display: 'flex', flexDirection: 'column-reverse', height: '100%' }}>
                    {parts.map(([count, color]) => count > 0 && <Box key={color} sx={{ height: `${(count / peak) * 100}%`, bgcolor: color }} />)}
                  </Box>
                );
              })}
            </Box>
          </Card>
          <Stack direction={{ xs: 'column', md: 'row' }} spacing={2}>
            <Box sx={{ flex: 1 }}>
              <Card title="By portal">
                <ScrollBox label="By portal">
                  <Table size="small" aria-label="By portal">
                    <TableHead>
                      <TableRow>
                        <TableCell>Portal</TableCell>
                        <TableCell align="right">Valid</TableCell>
                        <TableCell align="right">Risky</TableCell>
                        <TableCell align="right">Invalid</TableCell>
                        <TableCell align="right">Total</TableCell>
                        <TableCell align="right">Valid share</TableCell>
                      </TableRow>
                    </TableHead>
                    <TableBody>
                      {s.portals.map((p) => (
                        <TableRow key={p.portal}>
                          <TableCell>{names([p.portal])}</TableCell>
                          <TableCell align="right">{p.valid}</TableCell>
                          <TableCell align="right">{p.risky}</TableCell>
                          <TableCell align="right">{p.invalid}</TableCell>
                          <TableCell align="right">{p.total}</TableCell>
                          <TableCell align="right">{percent(p.valid, p.total)}%</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </ScrollBox>
              </Card>
            </Box>
            <Box sx={{ flex: 1 }}>
              <Card title="Tests that failed">
                <KeyValues columns={1} items={s.failing.map((f) => [CHECK_LABELS[f.key] ?? f.key, String(f.count)])} />
              </Card>
            </Box>
          </Stack>
        </>
      )}
    </Stack>
  );
}

const MODES: Record<string, string> = { single: msg('One by one'), bulk: msg('From a list') };

function Log({ onOpen }: Readonly<{ onOpen: (r: PortalRecord) => void }>) {
  const { org } = usePortal();
  const names = usePortalNames();
  const [portals, setPortals] = useState<string[]>([]);
  const columns = useMemo<DataColumn<PortalRecord>[]>(() => {
    const choices = (all: Array<[string, string]>) => all.map(([value, label]) => ({ value, label }));
    return [
      { field: 'email', header: t('Email'), value: (r) => r.values.email, hideable: false, sortable: false, filterable: false },
      { field: 'verdict', header: t('Verdict'), type: 'enum', options: choices(Object.entries(VERDICT).map(([value, v]) => [value, v.label])), value: (r) => r.values.verdict, render: (r) => <Verdict value={r.values.verdict} />, sortable: false },
      { field: 'mode', header: t('How'), type: 'enum', options: choices(Object.entries(MODES).map(([value, label]) => [value, t(label)])), value: (r) => r.values.mode ?? 'single', render: (r) => t(MODES[str(r.values.mode)] ?? MODES.single!), sortable: false },
      { field: 'portal', header: t('Portal'), type: 'enum', options: choices(portals.map((p) => [p, names([p])])), value: (r) => r.values.portal, render: (r) => names([str(r.values.portal)]) || '—', sortable: false },
      { field: 'checkedBy', header: t('Checked by'), value: (r) => str(r.values.checkedBy) || r.createdBy, sortable: false, filterable: false },
      { field: 'createdAt', header: t('When'), type: 'datetime', sortable: false },
    ];
  }, [portals, names]);
  const fetchRows = useCallback<FetchRows<PortalRecord>>(async (query, signal) => {
    const page = await request<LogPage>(logPath(org.slug, query), { signal });
    setPortals(page.portals);
    return { rows: page.items, total: page.total };
  }, [org.slug]);
  return (
    <DataTable<PortalRecord>
      tableId="admin-email-checks"
      ariaLabel={t('Checks')}
      columns={columns}
      fetchRows={fetchRows}
      getRowId={(r) => r.id}
      rowLabel={(r) => str(r.values.email)}
      onRowClick={onOpen}
      searchPlaceholder={t('Search')}
      emptyText={t('No checks match.')}
    />
  );
}

export function CheckDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (v: Validation) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(emailSchema, { defaultValues: { email: '' }, onSubmit: async ({ email }) => onDone(await checkEmail(org.slug, email)) });
  return (
    <FormDialog
      title="Check an email"
      description="Looks up the domain's mail server and asks it about the mailbox, without sending anything."
      submitLabel="Check"
      busyLabel="Checking…"
      form={form}
      onClose={onClose}
    >
      <FormText name="email" label="Email" autoFocus />
    </FormDialog>
  );
}

function ResultDialog({ result, canRecheck, onClose, onDone }: Readonly<{ result: { record: PortalRecord; checks: Check[] }; canRecheck: boolean; onClose: () => void; onDone: (v: Validation) => void }>) {
  const { org } = usePortal();
  const v = result.record.values;
  const found = (
    <>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Verdict value={v.verdict} />
        <Typography variant="caption" color="text.secondary">{formatDateTime(result.record.createdAt)}</Typography>
      </Stack>
      {str(v.suggestion) && <Alert severity="info">Did you mean {str(v.suggestion)}?</Alert>}
      <ScrollBox label="Tests">
        <Table size="small" aria-label="Tests">
          <TableBody>
            {result.checks.map((c) => (
              <TableRow key={c.key}>
                <TableCell>{CHECK_LABELS[c.key] ?? c.key}</TableCell>
                <TableCell align="right">
                  {c.passed === null ? <StatusChip label="Not run" /> : c.passed ? <StatusChip label="Passed" tone="good" /> : <StatusChip label="Failed" tone="bad" />}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </ScrollBox>
    </>
  );
  if (!canRecheck) return <Viewer title={str(v.email)} onClose={onClose}>{found}</Viewer>;
  return (
    <FormDialog
      title={str(v.email)}
      submitLabel="Check again"
      busyLabel="Checking…"
      onClose={onClose}
      onSubmit={async () => onDone(await revalidate(org.slug, result.record.id))}
    >
      {found}
    </FormDialog>
  );
}
