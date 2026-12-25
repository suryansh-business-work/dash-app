/**
 * The machine the platform runs on and its database, for the platform team: how busy and how full they are now, the
 * readings of the last month, and what they say about the machine's size.
 */
import { Card, SectionHeader, TrendChart, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { databasePath, serverPath, trafficPath, type DatabaseInfo, type Measured, type Reading, type Room, type ServerInfo, type Traffic } from './api.ts';
import { byteText, Empty, Loaded, Rows, Stats } from './common.tsx';

export const SPANS: Array<[number, string]> = [[1, 'Last day'], [7, 'Last 7 days'], [30, 'Last 30 days']];
const LEVELS = [['cpu', 'Processor'], ['memory', 'Memory'], ['disk', 'Disk']] as const;

const roomText = (r: Room) => `${byteText(r.used)} of ${byteText(r.total)}`;

/** "Up for 3 days" or "Up for 5 hours", from seconds. */
export function upText(seconds: number | null) {
  if (seconds === null) return undefined;
  const hours = Math.floor(seconds / 3600);
  return hours < 48 ? `Up for ${hours} hours` : `Up for ${Math.floor(hours / 24)} days`;
}

export function Server({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [days, setDays] = useState(7);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Read from the machine itself. A reading is kept every five minutes, for 30 days."
        actions={(
          <TextField select label="Window" value={days} onChange={(e) => setDays(Number(e.target.value))} sx={{ minWidth: 160 }}>
            {SPANS.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
          </TextField>
        )}
      />
      <Loaded<ServerInfo> path={serverPath(org.slug, days)}>
        {(d, reload) => (d.readable ? <Machine info={d} reload={reload} /> : <Alert severity="info">This server cannot be read: only a Linux machine tells how busy it is.</Alert>)}
      </Loaded>
      <Loaded<Traffic> path={trafficPath(org.slug, days)}>{(d) => <Answers traffic={d} />}</Loaded>
    </Stack>
  );
}

export const when = (at: string) => at.slice(5, 16).replace('T', ' ');

function Answers({ traffic }: Readonly<{ traffic: Traffic }>) {
  const { total, points, portals } = traffic;
  if (total.requests === 0) return <Card title="Requests"><Empty>Nothing is counted yet: every portal tells its requests every five minutes.</Empty></Card>;
  const labels = points.map((p) => when(p.at));
  const share = Math.round((total.failed / total.requests) * 1000) / 10;
  return (
    <Card title="Requests">
      <Stats
        items={[
          ['Requests', total.requests],
          ['Errors of the server', total.failed, `${share}% of the requests`],
          ['Usual answer', `${total.averageMs} ms`, `95 of 100 within ${total.p95Ms} ms`],
          ['Slowest answer', `${total.longestMs} ms`],
        ]}
      />
      <TrendChart
        title="Requests and errors" axis="category" labels={labels}
        series={[{ key: 'requests', label: 'Requests', data: points.map((p) => p.requests) }, { key: 'failed', label: 'Errors', data: points.map((p) => p.failed) }]}
      />
      <TrendChart
        title="Answer time in milliseconds" axis="category" labels={labels}
        series={[{ key: 'average', label: 'Usual', data: points.map((p) => p.averageMs) }, { key: 'p95', label: '95 of 100 within', data: points.map((p) => p.p95Ms) }]}
      />
      <Rows
        label="Requests by portal" head={['Portal', 'Requests', 'Errors', 'Usual (ms)', '95 of 100 within (ms)', 'Slowest (ms)']} empty=""
        rows={portals.map((p) => ({ key: p.name, cells: [p.name, p.requests, p.failed, p.averageMs, p.p95Ms, p.longestMs] }))}
      />
    </Card>
  );
}

function Machine({ info, reload }: Readonly<{ info: Reading; reload: () => void }>) {
  const { now } = info;
  const series = LEVELS.map(([key, label]) => ({ key, label, data: info.points.map((p) => p[key] / 100) }));
  return (
    <>
      {info.advice.map((a) => <Alert key={a.text} severity={a.tone}>{a.text}</Alert>)}
      <Card title="Right now" action={<Button variant="outlined" color="inherit" onClick={reload}>Read again</Button>}>
        <Stats
          items={[
            ['Processor', `${now.cpu}%`, `${now.cores} processors, load ${now.load.join(', ')}`],
            ['Memory', `${now.memory.percent}%`, roomText(now.memory)],
            ['Disk', now.disk ? `${now.disk.percent}%` : '—', now.disk ? roomText(now.disk) : 'The database does not say'],
            ['Swap', `${now.swap.percent}%`, now.swap.total > 0 ? roomText(now.swap) : 'None set up'],
          ]}
        />
        <Typography variant="caption" color="text.secondary">{[now.system && `Linux ${now.system}`, upText(now.upSeconds)].filter(Boolean).join(' · ')}</Typography>
      </Card>
      <Card title="Over time">
        {info.points.length === 0 ? <Empty>No reading yet: the first one comes within five minutes.</Empty> : (
          <>
            <TrendChart title="In use" axis="category" format="percent" labels={info.points.map((p) => when(p.at))} series={series} />
            <Rows
              label="Levels" head={['What', 'Usual', 'Highest']} empty=""
              rows={LEVELS.map(([key, label]) => ({ key, cells: [label, `${info.levels[key].usual}%`, `${info.levels[key].peak}%`] }))}
            />
          </>
        )}
      </Card>
    </>
  );
}

const size = (n: number | null) => (n === null ? '—' : byteText(n));

export function Database({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [name, setName] = useState('');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How big each database is and whether it answers. Only sizes and counts are read here, never what is inside." />
      <Loaded<DatabaseInfo> path={databasePath(org.slug, name)}>{(d, reload) => <Databases info={d} pick={setName} reload={reload} />}</Loaded>
    </Stack>
  );
}

function Databases({ info, pick, reload }: Readonly<{ info: DatabaseInfo; pick: (name: string) => void; reload: () => void }>) {
  const { health, disk } = info;
  const { connections } = health;
  const sizes = (d: Measured) => [size(d.data), size(d.stored), size(d.indexes)];
  return (
    <>
      {!health.answers && <Alert severity="error">The database does not answer.</Alert>}
      <Card title="Health" action={<Button variant="outlined" color="inherit" onClick={reload}>Ask again</Button>}>
        <Stats
          items={[
            ['Answered in', `${health.ms} ms`],
            ['Version', health.version ?? '—', upText(health.upSeconds)],
            ['Connections', connections ? connections.current : '—', connections ? `${connections.available} more can open` : 'This portal may not ask'],
            ['Disk', disk ? `${disk.percent}%` : '—', disk ? roomText(disk) : undefined],
          ]}
        />
      </Card>
      <Card title="Databases">
        <Rows
          label="Databases" head={['Name', 'Collections', 'Records', 'Data', 'On disk', 'Indexes']} empty=""
          rows={info.databases.map((d) => ({
            key: d.name,
            cells: [
              <Button key="n" color="inherit" aria-pressed={d.name === info.chosen} onClick={() => pick(d.name)} sx={{ textTransform: 'none', textAlign: 'left' }}>{d.name === info.own ? `${d.name} (this portal)` : d.name}</Button>,
              d.parts ?? '—', d.records ?? '—', ...sizes(d),
            ],
          }))}
        />
      </Card>
      <Card title={`Collections of ${info.chosen}`}>
        <Rows
          label="Collections" head={['Name', 'Indexes', 'Records', 'Data', 'On disk', 'Size of indexes']} empty="Nothing is stored in it yet."
          rows={info.collections.map((c) => ({ key: c.name, cells: [c.name, c.parts ?? '—', c.records ?? '—', ...sizes(c)] }))}
        />
        {info.collectionCount > info.collections.length && <Typography variant="caption" color="text.secondary">The first {info.collections.length} of {info.collectionCount}.</Typography>}
      </Card>
    </>
  );
}
