/** The containers of the platform: whether each is up, what it uses, its last lines, and starting it again. */
import { Card, CodeBlock, StatusChip, TrendChart, useApi, usePortal, type Tone } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loaded, Loading, Problem, Rows, Stats } from './common.tsx';
import { SPANS, when } from './Server.tsx';
import { ask, toolPath, usagePath, type Container, type Usage } from './serverTools.ts';
import { at, ToolPage, WhyDialog } from './ServerTools.tsx';

const ABOUT = 'Every service of the platform on this server. Restarting one closes it for a few seconds; the page shows no settings of a container, because they hold passwords.';

export function Containers({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <ToolPage title={title} description={ABOUT}>
      {(now) => (
        <>
          <Loaded<{ containers: Container[] }> path={toolPath(org.slug, 'containers?usage=true')}>
            {({ containers }, reload) => <List all={containers} locked={now.locked} reload={reload} />}
          </Loaded>
          <OverTime />
        </>
      )}
    </ToolPage>
  );
}

/** Which service used how much over the last days, and the line of one of them. */
function OverTime() {
  const { org } = usePortal();
  const [days, setDays] = useState(7);
  const [service, setService] = useState('');
  return (
    <Card
      title="Use over time"
      action={(
        <TextField select label="Window" value={days} onChange={(e) => setDays(Number(e.target.value))} sx={{ minWidth: 160 }}>
          {SPANS.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
      )}
    >
      <Loaded<Usage> path={usagePath(org.slug, days, service)}>
        {({ chosen, services, points }) => (chosen === null ? <Empty>No reading yet: the first one comes within five minutes. They are kept for 30 days.</Empty> : (
          <>
            <TrendChart
              title={`${chosen}, usual use in an hour`} axis="category" format="percent" labels={points.map((p) => when(p.at))}
              series={[{ key: 'cpu', label: 'Processor', data: points.map((p) => p.cpu / 100) }, { key: 'memory', label: 'Memory', data: points.map((p) => p.memory / 100) }]}
            />
            <Rows
              label="Use by service" head={['Service', 'Processor', 'Highest', 'Memory', 'Highest']} empty=""
              rows={services.map((s) => ({
                key: s.name,
                cells: [
                  <Button key="n" color="inherit" aria-pressed={s.name === chosen} onClick={() => setService(s.name)} sx={{ textTransform: 'none', textAlign: 'left' }}>{s.name}</Button>,
                  `${s.cpu}%`, `${s.cpuPeak}%`, `${s.memory}%`, `${s.memoryPeak}%`,
                ],
              }))}
            />
          </>
        ))}
      </Loaded>
    </Card>
  );
}

function state(c: Container): { label: string; tone: Tone } {
  if (!c.running) return c.exitCode === 0 ? { label: 'Stopped', tone: 'neutral' } : { label: c.outOfMemory ? 'Stopped: out of memory' : `Stopped with code ${c.exitCode}`, tone: 'bad' };
  if (c.health === 'unhealthy') return { label: 'Up, does not answer', tone: 'bad' };
  if (c.health === 'starting') return { label: 'Starting', tone: 'info' };
  return { label: 'Up', tone: 'good' };
}

const share = (n: number | null | undefined) => (n === null || n === undefined ? '—' : `${n}%`);
type Action = 'start' | 'stop' | 'restart';
const WORDS: Record<Action, { label: string; done: string; about: string }> = {
  start: { label: 'Start', done: 'started', about: 'It opens again for everybody.' },
  stop: { label: 'Stop', done: 'stopped', about: 'It stays closed for everybody until somebody starts it, or until the next deploy.' },
  restart: { label: 'Restart', done: 'restarted', about: 'It is closed for a few seconds.' },
};

function List({ all, locked, reload }: Readonly<{ all: Container[]; locked: boolean; reload: () => void }>) {
  const { org } = usePortal();
  const [asked, setAsked] = useState<{ service: string; action: Action } | null>(null);
  const [log, setLog] = useState('');
  const bad = all.filter((c) => state(c).tone === 'bad').length;
  const can = (c: Container): Action[] => {
    if (c.own) return [];
    if (!c.running) return ['start'];
    return c.guarded ? ['restart'] : ['restart', 'stop'];
  };
  return (
    <>
      <Stats items={[['Up', all.filter((c) => c.running).length, `of ${all.length}`], ['Need a look', bad], ['Restarted by themselves', all.filter((c) => c.restarts > 0).length]]} />
      <Card title="Containers" action={<Button variant="outlined" color="inherit" onClick={reload}>Read again</Button>}>
        <Rows
          label="Containers" head={['Service', 'State', 'Since', 'Processor', 'Memory', 'Restarts', 'Change']} empty="No container of the platform runs on this server."
          rows={all.map((c) => ({
            key: c.id,
            cells: [
              <div key="n">{c.service}<Typography variant="caption" color="text.secondary" component="div" sx={{ overflowWrap: 'anywhere' }}>{c.image}</Typography></div>,
              <StatusChip key="s" {...state(c)} />,
              at(Date.parse(c.finishedAt ?? c.startedAt)),
              share(c.usage?.cpu),
              <div key="m">{share(c.usage?.memory)}<Typography variant="caption" color="text.secondary" component="div">{c.usage?.memoryText}</Typography></div>,
              c.restarts,
              <Stack key="a" direction="row" sx={{ gap: 0.5 }}>
                <Button size="small" color="inherit" onClick={() => setLog(c.service)}>Log</Button>
                {can(c).map((action) => <Button key={action} size="small" color={action === 'stop' ? 'error' : 'inherit'} disabled={locked} onClick={() => setAsked({ service: c.service, action })}>{WORDS[action].label}</Button>)}
              </Stack>,
            ],
          }))}
        />
      </Card>
      {asked && (
        <WhyDialog
          title={`${WORDS[asked.action].label} ${asked.service}?`} description={WORDS[asked.action].about} submitLabel={WORDS[asked.action].label} danger={asked.action === 'stop'}
          done={`${asked.service} is ${WORDS[asked.action].done}.`} run={(reason) => ask(org.slug, `containers/${asked.service}/${asked.action}`, { reason })}
          onClose={() => setAsked(null)} onDone={() => { setAsked(null); reload(); }}
        />
      )}
      {log && <LogDialog service={log} onClose={() => setLog('')} />}
    </>
  );
}

function LogDialog({ service, onClose }: Readonly<{ service: string; onClose: () => void }>) {
  const { org } = usePortal();
  const [tail, setTail] = useState(200);
  const { data, error, loading, reload } = useApi<{ lines: string[] }>(toolPath(org.slug, `containers/${service}/logs?tail=${tail}`));
  return (
    <Dialog open fullWidth maxWidth="lg" onClose={onClose} aria-label={`Log of ${service}`}>
      <DialogTitle>Log of {service}</DialogTitle>
      <DialogContent>
        <Stack spacing={1.5} sx={{ pt: 1 }}>
          <TextField select label="Lines" value={tail} onChange={(e) => setTail(Number(e.target.value))} sx={{ width: 160 }}>
            {[200, 500, 2000].map((n) => <MenuItem key={n} value={n}>Last {n}</MenuItem>)}
          </TextField>
          {error && <Problem error={error} retry={reload} />}
          {!data && loading && <Loading />}
          {data && <CodeBlock label="Passwords, tokens and email addresses are covered" text={data.lines.join('\n') || 'It has said nothing yet.'} />}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" disabled={loading} onClick={reload}>Read again</Button>
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
    </Dialog>
  );
}
