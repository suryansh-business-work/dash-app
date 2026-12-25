/**
 * Rate limits: the rules (in the order the limiter asks them) with their editor, a tester that shows which rules
 * would count a request, a simulator that plays requests against one rule, the calling systems, and blocked clients.
 */
import {
  Card, Form, formatDateTime, FormDialog, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, ScrollBox, SectionHeader, StatusChip, useApi, useConfirm, usePortal,
  useSchemaForm, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import type { PortalRecord } from '@dashapp/platform-ui';
import { useState } from 'react';
import {
  createRule, deleteRule, liftAll, liftBlock, limitStatsPath, list, modulePage, num, simulateRule, str, switchRule, systemsPath, testRequest, updateRule,
  type LimitStats, type Page, type Simulation, type System, type TestAnswer,
} from './api.ts';
import { EmbeddedModule, Empty, Loading, message, Problem, Status, useAct, More } from './common.tsx';
import { Last24Hours } from './LimitStats.tsx';
import { ALGORITHMS, CHANNELS, KEYS, METHODS, ruleSchema, simulateSchema, SURFACES, tryRequestSchema } from './schemas.ts';

const KEY_LABELS: Record<(typeof KEYS)[number], string> = {
  ip: 'IP address', user: 'User', device: 'Device', 'ip-user': 'IP and user', 'api-key': 'API key', system: 'Calling system', global: 'Everyone together',
};
const ALGORITHM_LABELS: Record<(typeof ALGORITHMS)[number], string> = { 'fixed-window': 'Fixed window', 'sliding-window': 'Sliding window', 'token-bucket': 'Token bucket' };

export const NEW_RULE = {
  name: '', description: '', enabled: true, mode: 'enforce', priority: 100, surface: 'all', app: '*', channel: 'all', audience: 'all',
  operations: '', operationType: 'all', paths: '', methods: [] as string[], keyBy: 'ip', algorithm: 'sliding-window', limit: 100, windowSeconds: 60,
  burst: 0, blockSeconds: 0, exemptRoles: [] as string[], exemptIps: '', message: '', notifyTeam: false,
};

function valuesOf(r: PortalRecord): typeof NEW_RULE {
  const v = r.values;
  const s = (k: 'mode' | 'surface' | 'app' | 'channel' | 'audience' | 'operationType' | 'keyBy' | 'algorithm') => str(v[k]) || NEW_RULE[k];
  const n = (k: 'priority' | 'limit' | 'windowSeconds' | 'burst' | 'blockSeconds') => num(v[k]) ?? NEW_RULE[k];
  return {
    name: str(v.name), description: str(v.description), enabled: v.enabled !== false, mode: s('mode'), priority: n('priority'), surface: s('surface'), app: s('app'),
    channel: s('channel'), audience: s('audience'), operations: str(v.operations), operationType: s('operationType'), paths: str(v.paths), methods: list(v.methods),
    keyBy: s('keyBy'), algorithm: s('algorithm'), limit: n('limit'), windowSeconds: n('windowSeconds'), burst: n('burst'), blockSeconds: n('blockSeconds'),
    exemptRoles: list(v.exemptRoles), exemptIps: str(v.exemptIps), message: str(v.message), notifyTeam: v.notifyTeam === true,
  };
}

const rulesPath = (org: string) => modulePage(org, 'rate-limit-rules', '&sort=priority&dir=asc');

export function RateLimits({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const rules = useApi<Page>(rulesPath(org.slug));
  const stats = useApi<LimitStats>(limitStatsPath(org.slug));
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  if (rules.loading && !rules.data) return <Loading />;
  if (rules.error && !rules.data) return <Problem error={rules.error} retry={rules.reload} />;
  const items = rules.data!.items;
  const hits = (r: PortalRecord) => {
    const x = stats.data?.rules.find((of) => of.name === r.id);
    return x ? `${x.refused + x.watched} of ${x.requests}` : '—';
  };
  const turn = (r: PortalRecord, on: boolean) => act(() => switchRule(org.slug, r.id, on, r.version).finally(rules.reload), on ? 'The rule is on.' : 'The rule is off.');
  const remove = async (r: PortalRecord) => {
    const sure = await confirm({ title: `Delete ${str(r.values.name)}?`, message: 'It stops limiting at once, and the callers it blocked may come in again.', confirmLabel: 'Delete', destructive: true });
    if (sure) await act(() => deleteRule(org.slug, r.id).then(rules.reload), 'Deleted.');
  };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Lower priorities are asked first. A rule in monitor mode counts without blocking anyone."
        actions={<Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New rule</Button>}
      />
      {stats.data && <Last24Hours stats={stats.data} />}
      <Card title="Rules">
        {items.length === 0 ? <Empty>No rules yet: nothing is limited.</Empty> : (
          <ScrollBox label="Rules">
            <Table size="small" aria-label="Rules">
              <TableHead>
                <TableRow>
                  <TableCell>Priority</TableCell>
                  <TableCell>Name</TableCell>
                  <TableCell>Applies to</TableCell>
                  <TableCell>Limit</TableCell>
                  <TableCell>Mode</TableCell>
                  <TableCell>Over the limit (24 h)</TableCell>
                  <TableCell>On</TableCell>
                  <TableCell align="right">Change</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {items.map((r) => (
                  <TableRow key={r.id}>
                    <TableCell>{num(r.values.priority) ?? '—'}</TableCell>
                    <TableCell>{str(r.values.name)}</TableCell>
                    <TableCell>{str(r.values.surface)} · {str(r.values.app) || '*'} · {str(r.values.channel)}</TableCell>
                    <TableCell>{num(r.values.limit)} per {num(r.values.windowSeconds)} s by {KEY_LABELS[str(r.values.keyBy) as keyof typeof KEY_LABELS] ?? str(r.values.keyBy)}</TableCell>
                    <TableCell>{r.values.mode === 'monitor' ? <StatusChip label="Monitor" tone="info" /> : <StatusChip label="Enforce" tone="warn" />}</TableCell>
                    <TableCell>{hits(r)}</TableCell>
                    <TableCell><Switch checked={r.values.enabled !== false} disabled={busy} onChange={(_, on) => void turn(r, on)} slotProps={{ input: { 'aria-label': `${str(r.values.name)} is on` } }} /></TableCell>
                    <TableCell align="right">
                      <Stack direction="row" sx={{ justifyContent: 'flex-end' }}>
                        <Button size="small" color="inherit" aria-label={`Edit ${str(r.values.name)}`} onClick={() => setEditing(r)}>Edit</Button>
                        <Button size="small" color="error" aria-label={`Delete ${str(r.values.name)}`} disabled={busy} onClick={() => void remove(r)}>Delete</Button>
                      </Stack>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <Tester />
      <Simulator rules={items} />
      {editing && (
        <RuleDialog
          rule={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            rules.reload();
          }}
        />
      )}
    </Stack>
  );
}

export function RuleDialog({ rule, onClose, onDone }: Readonly<{ rule: PortalRecord | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(ruleSchema, {
    defaultValues: rule ? valuesOf(rule) : NEW_RULE,
    onSubmit: async (values) => {
      if (rule) await updateRule(org.slug, rule.id, rule.version, values);
      else await createRule(org.slug, values);
      onDone();
    },
  });
  const choice = (name: string, label: string, options: ReadonlyArray<readonly [value: string, label: string]>) => (
    <FormSelect name={name} label={label} options={options.map(([value, text]) => ({ value, label: text }))} />
  );
  return (
    <FormDialog form={form} title={rule ? `Edit ${str(rule.values.name)}` : 'New rate-limit rule'} submitLabel={rule ? 'Save' : 'Create'} maxWidth="md" onClose={onClose}>
      <FormText name="name" label="Name" />
      <FormSwitch name="enabled" label="On" />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
        <FormNumber name="limit" label="Requests" />
        <FormNumber name="windowSeconds" label="Window (seconds)" />
      </Stack>
      <More title={t('Which requests it covers')}>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
          {choice('surface', 'Surface', [['all', 'All surfaces'], ...SURFACES.map((s) => [s, s] as const)])}
          <FormText name="app" label="App" />
          {choice('channel', 'Channel', [['all', 'All channels'], ...CHANNELS.map((c) => [c, c] as const)])}
        </Stack>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
          {choice('audience', 'Audience', [['all', 'Everyone'], ['anonymous', 'Signed out'], ['authenticated', 'Signed in']])}
          {choice('operationType', 'Operation type', [['all', 'All'], ['query', 'Query'], ['mutation', 'Mutation'], ['subscription', 'Subscription']])}
        </Stack>
        <FormText name="operations" label="Operations" hint="GraphQL operation names, one per line; * wildcards allowed." multiline minRows={2} />
        <FormText name="paths" label="Paths" hint="REST paths, one per line; * wildcards allowed." multiline minRows={2} />
        <FormSelect name="methods" label="Methods" hint="Leave empty for every method." options={METHODS.map((m) => ({ value: m, label: m.toUpperCase() }))} slotProps={{ select: { multiple: true } }} />
      </More>
      <More title={t('Counting and blocking')}>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
          {choice('mode', 'Mode', [['enforce', 'Enforce'], ['monitor', 'Monitor only']])}
          <FormNumber name="priority" label="Priority" />
        </Stack>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
          {choice('keyBy', 'Count per', KEYS.map((k) => [k, KEY_LABELS[k]] as const))}
          {choice('algorithm', 'Algorithm', ALGORITHMS.map((a) => [a, ALGORITHM_LABELS[a]] as const))}
        </Stack>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
          <FormNumber name="burst" label="Burst" />
          <FormNumber name="blockSeconds" label="Cool-off (seconds)" />
        </Stack>
        <FormText name="exemptIps" label="Exempt addresses" multiline minRows={2} />
      </More>
      <More title={t('Description and messages')}>
        <FormText name="description" label="Description" multiline minRows={2} />
        <FormSwitch name="notifyTeam" label="Notify the team" />
        <FormText name="message" label="Message" hint="What a blocked caller is told." />
      </More>
    </FormDialog>
  );
}

const OUTCOMES: Record<TestAnswer['outcome'], 'success' | 'info' | 'warning' | 'error'> = {
  off: 'info', 'allow-listed': 'success', 'block-listed': 'error', counted: 'warning', unlimited: 'success',
};

const TRIED = [['channel', 'Channel'], ['surface', 'Surface'], ['app', 'App'], ['operation', 'Operation'], ['path', 'Path'], ['method', 'Method'], ['ip', 'IP address'], ['userId', 'User']] as const;

/** Which rules would count one request. */
function Tester() {
  const { org } = usePortal();
  const [answer, setAnswer] = useState<TestAnswer | null>(null);
  const form = useSchemaForm(tryRequestSchema, {
    defaultValues: { channel: 'rest', surface: 'website', app: '', operation: '', path: '', method: 'GET', ip: '', userId: '' },
    onSubmit: async (tried) => setAnswer(await testRequest(org.slug, { ...tried, roles: [] })),
  });
  return (
    <Card title="Test a request">
      <Form form={form} sx={{ mb: 1 }}>
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          {TRIED.map(([name, label]) => <FormText key={name} name={name} label={label} fullWidth={false} />)}
          <FormSubmit variant="outlined" busyLabel="Testing…">Test</FormSubmit>
        </Stack>
      </Form>
      {answer && (
        <Stack spacing={1}>
          <Alert severity={OUTCOMES[answer.outcome]}>{answer.message}</Alert>
          {answer.rules.length > 0 && (
            <ScrollBox label="Rule trace">
              <Table size="small" aria-label="Rule trace">
                <TableBody>
                  {answer.rules.map((r) => (
                    <TableRow key={r.id}>
                      <TableCell>{r.name}</TableCell>
                      <TableCell>{r.skipped ? <StatusChip label="Skipped" /> : <StatusChip label={r.mode === 'monitor' ? 'Counts (monitor)' : 'Counts'} tone="warn" />}</TableCell>
                      <TableCell>{r.skipped ?? r.key}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
          )}
        </Stack>
      )}
    </Card>
  );
}

/** Requests at chosen times against one rule: which pass and which are refused. */
function Simulator({ rules }: Readonly<{ rules: PortalRecord[] }>) {
  const { org } = usePortal();
  const [result, setResult] = useState<Simulation | null>(null);
  const form = useSchemaForm(simulateSchema, {
    defaultValues: { ruleId: '', offsets: '0, 1000, 2000, 3000' },
    onSubmit: async (played) => setResult(await simulateRule(org.slug, played)),
  });
  return (
    <Card title="Simulate a rule">
      <Form form={form} sx={{ mb: 1 }}>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: 'flex-start' }}>
          <FormSelect name="ruleId" label="Rule" options={rules.map((r) => ({ value: r.id, label: str(r.values.name) }))} fullWidth={false} sx={{ minWidth: 220 }} />
          <FormText name="offsets" label="Request times (ms after the first)" sx={{ flexGrow: 1 }} />
          <FormSubmit variant="outlined" busyLabel="Simulating…">Simulate</FormSubmit>
        </Stack>
      </Form>
      {result && (
        <Stack spacing={1}>
          <Typography variant="body2">{result.allowed} allowed, {result.refused} refused{result.monitor ? ' (monitor mode: nobody is actually blocked)' : ''}.</Typography>
          <ScrollBox label="Simulation">
            <Table size="small" aria-label="Simulation">
              <TableHead>
                <TableRow>
                  <TableCell>At</TableCell>
                  <TableCell>Result</TableCell>
                  <TableCell>Count</TableCell>
                  <TableCell>Retry after</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {result.steps.map((s, i) => (
                  <TableRow key={`${s.at}-${i}`}>
                    <TableCell>{s.at} ms</TableCell>
                    <TableCell>{s.allowed ? <StatusChip label="Allowed" tone="good" /> : <StatusChip label={s.cooling ? 'Cooling off' : 'Refused'} tone="bad" />}</TableCell>
                    <TableCell>{s.count}</TableCell>
                    <TableCell>{s.allowed ? '—' : `${s.retryAfter} s`}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        </Stack>
      )}
    </Card>
  );
}

/** Every calling system (surface and app) with what it asked in the last 24 hours, its breaches, active blocks and the rules that govern it. */
export function Systems({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const data = useApi<{ systems: System[] }>(systemsPath(org.slug));
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const systems = data.data!.systems;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The surfaces and apps that call in, with what they asked in the last 24 hours and the clients that were blocked." />
      <Card>
        {systems.length === 0 ? <Empty>No system has asked the limiter, has a rule of its own or a blocked client yet.</Empty> : (
          <ScrollBox label="Systems">
            <Table size="small" aria-label="Systems">
              <TableHead>
                <TableRow>
                  <TableCell>Surface</TableCell>
                  <TableCell>App</TableCell>
                  <TableCell align="right">Requests (24 h)</TableCell>
                  <TableCell align="right">Refused (24 h)</TableCell>
                  <TableCell align="right">Rules</TableCell>
                  <TableCell align="right">Breaches</TableCell>
                  <TableCell align="right">Blocked now</TableCell>
                  <TableCell>Last block</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {systems.map((s) => (
                  <TableRow key={`${s.surface}/${s.app}`}>
                    <TableCell>{s.surface}</TableCell>
                    <TableCell>{s.app}</TableCell>
                    <TableCell align="right">{s.requests}</TableCell>
                    <TableCell align="right">{s.refused}</TableCell>
                    <TableCell align="right">{s.ruleCount}</TableCell>
                    <TableCell align="right">{s.breaches}</TableCell>
                    <TableCell align="right">{s.blocked}</TableCell>
                    <TableCell>{s.lastBlockedAt ? formatDateTime(s.lastBlockedAt) : '—'}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
    </Stack>
  );
}

/** Clients blocked right now, with a way to lift a block early; the full history below. */
export function BlockedClients({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const data = useApi<Page>(modulePage(org.slug, 'blocked-clients', '&f.status=blocked'));
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const [error, setError] = useState('');
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const items = data.data!.items;
  const lift = async (r: PortalRecord) => {
    setError('');
    try {
      await liftBlock(org.slug, r.id);
    } catch (e) {
      setError(message(e));
    }
    data.reload();
  };
  const everybody = async () => {
    const sure = await confirm({ title: 'Lift every block?', message: 'Everybody who waits can call again at once. The rules keep counting.', confirmLabel: 'Lift all', destructive: true });
    if (sure) await act(() => liftAll(org.slug).then(data.reload), 'Lifted.');
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Lifting a block lets the client in again at once; the rule still counts its next requests." />
      {error && <Alert severity="error">{error}</Alert>}
      <Card title="Blocked now" action={items.length > 1 && <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void everybody()}>Lift all {data.data!.total}</Button>}>
        {items.length === 0 ? <Empty>Nobody is blocked.</Empty> : (
          <ScrollBox label="Blocked now">
            <Table size="small" aria-label="Blocked now">
              <TableBody>
                {items.map((r) => (
                  <TableRow key={r.id}>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{str(r.values.client)}</TableCell>
                    <TableCell>{str(r.values.surface)} · {str(r.values.app) || '—'}</TableCell>
                    <TableCell>{str(r.values.expiresAt) ? `Until ${formatDateTime(str(r.values.expiresAt))}` : 'Until lifted'}</TableCell>
                    <TableCell><Status value={r.values.status} /></TableCell>
                    <TableCell align="right"><Button size="small" color="inherit" onClick={() => void lift(r)}>Lift</Button></TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <EmbeddedModule module="blocked-clients" title="All blocks" />
    </Stack>
  );
}
