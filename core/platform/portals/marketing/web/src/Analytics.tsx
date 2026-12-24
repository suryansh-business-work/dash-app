/** Marketing analytics: overview, funnel, content, social, contacts and automation for a window of days and chosen networks. */
import { Card, numberText, ScrollBox, SectionHeader, sectionPath, Stat, TrendChart, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Tabs from '@mui/material/Tabs';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsPath, funnelPath, insightsPath, type AiRow, type Analytics as Data, type Dashboard, type Funnel as FunnelData, type FunnelGroup, type Tally } from './api.ts';
import { addDays, Empty, Loading, NETWORKS, networkName, today, usd } from './common.tsx';

const TABS = ['Overview', 'Funnel', 'Content', 'Social', 'Contacts', 'Automation'] as const;
type TabName = (typeof TABS)[number];
const WEEKDAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
const n = (v: number) => numberText(v);
const pct = (v: number) => `${numberText(Math.round(v * 10) / 10)}%`;
const hour = (h: number) => `${String(h).padStart(2, '0')}:00`;
const label = (key: string) => (key ? key.charAt(0).toUpperCase() + key.slice(1).replace(/-/g, ' ') : 'Not set');

export function Analytics({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [days, setDays] = useState(30);
  const [networks, setNetworks] = useState<string[]>([]);
  const [tab, setTab] = useState<TabName>('Overview');
  // Days of their own choice; otherwise the last ones up to today.
  const [own, setOwn] = useState<{ from: string; to: string } | null>(null);
  const last = { from: addDays(today(), -(days - 1)), to: today() };
  const { from, to } = own && own.from && own.from <= own.to ? own : last;
  const day = (key: 'from' | 'to', label: string) => (
    <TextField label={label} type="date" value={own![key]} onChange={(e) => setOwn({ ...own!, [key]: e.target.value })} error={own!.from > own!.to} helperText={own!.from > own!.to ? 'The first day is after the last one' : undefined} slotProps={{ inputLabel: { shrink: true }, htmlInput: { max: today() } }} />
  );
  const data = useApi<Data>(analyticsPath(org.slug, from, to, networks));
  const insights = useApi<Dashboard>(insightsPath(org.slug));
  const toggle = (k: string) => setNetworks((all) => (all.includes(k) ? all.filter((x) => x !== k) : [...all, k]));

  const d = data.data;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How posts, links, contacts and automations are doing." />
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={2} sx={{ alignItems: { md: 'center' } }}>
        <ToggleButtonGroup exclusive size="small" value={own ? 0 : days} onChange={(_, v: number | null) => { if (v === null) return; if (v) setDays(v); setOwn(v ? null : last); }} aria-label="Window">
          <ToggleButton value={7}>7 days</ToggleButton>
          <ToggleButton value={30}>30 days</ToggleButton>
          <ToggleButton value={90}>90 days</ToggleButton>
          <ToggleButton value={0}>Own days</ToggleButton>
        </ToggleButtonGroup>
        {own && <>{day('from', 'From')}{day('to', 'To')}</>}
        <Stack direction="row" spacing={0.5} sx={{ flexWrap: 'wrap', gap: 0.5 }} role="group" aria-label="Networks">
          {Object.entries(NETWORKS).map(([k, name]) => (
            <Chip key={k} label={name} size="small" clickable color={networks.includes(k) ? 'primary' : 'default'} variant={networks.includes(k) ? 'filled' : 'outlined'} onClick={() => toggle(k)} aria-pressed={networks.includes(k)} />
          ))}
          {networks.length > 0 && <Chip label="All networks" size="small" variant="outlined" onClick={() => setNetworks([])} />}
        </Stack>
      </Stack>
      {insights.data && insights.data.insights.length > 0 && (
        <Card title="Worth a look">
          <Stack spacing={1}>
            {insights.data.insights.map((i) => (
              <Alert key={i.key} severity={i.severity} action={i.section && i.section !== 'analytics' ? <Link href={sectionPath(org.slug, i.section)}>Open</Link> : undefined}>
                {i.text}
              </Alert>
            ))}
          </Stack>
        </Card>
      )}
      {data.loading && !d && <Loading />}
      {data.error && !d && (
        <Alert severity="error" action={<Link component="button" onClick={data.reload}>Try again</Link>}>Could not load these analytics. {data.error.message}</Alert>
      )}
      {d && (
        <>
          <Tabs value={tab} onChange={(_, v: TabName) => setTab(v)} variant="scrollable" aria-label="Analytics">
            {TABS.map((t) => <Tab key={t} value={t} label={t} />)}
          </Tabs>
          {d.empty && <Empty>Nothing in this window yet. Pick a longer window or connect a social account.</Empty>}
          {!d.empty && tab === 'Overview' && <Overview d={d} />}
          {!d.empty && tab === 'Funnel' && <Funnel d={d} from={from} to={to} />}
          {!d.empty && tab === 'Content' && <Content d={d} />}
          {!d.empty && tab === 'Social' && <Social d={d} />}
          {!d.empty && tab === 'Contacts' && <Contacts d={d} />}
          {!d.empty && tab === 'Automation' && <Automation d={d} />}
        </>
      )}
    </Stack>
  );
}

const Grid = ({ children }: Readonly<{ children: React.ReactNode }>) => (
  <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(180px, 1fr))' }}>{children}</Box>
);

function TallyTable({ title, rows, name = label }: Readonly<{ title: string; rows: Tally; name?: (k: string) => string }>) {
  const total = rows.reduce((s, r) => s + r.count, 0);
  return (
    <Card title={title}>
      {rows.length === 0 ? <Empty>None yet.</Empty> : (
        <ScrollBox label={title}>
          <Table size="small" aria-label={title}>
            <TableBody>
              {rows.map((r) => (
                <TableRow key={r.key}>
                  <TableCell>{name(r.key)}</TableCell>
                  <TableCell align="right">{n(r.count)}</TableCell>
                  <TableCell align="right" sx={{ color: 'text.secondary' }}>{total ? pct((r.count / total) * 100) : '—'}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

function Overview({ d }: Readonly<{ d: Data }>) {
  const o = d.overview;
  return (
    <Stack spacing={2}>
      <Grid>
        <Stat label="Followers" value={n(o.followers)} hint={`${o.followerGrowth >= 0 ? '+' : ''}${n(o.followerGrowth)} in ${d.days} days`} />
        <Stat label="Posts published" value={n(o.posts)} />
        <Stat label="Engagement" value={n(o.engagement)} hint={`${pct(o.engagementRate)} of views`} />
        <Stat label="Views" value={n(o.views)} />
        <Stat label="Link clicks" value={n(o.linkClicks)} />
        <Stat label="New contacts" value={n(o.newContacts)} hint={`${n(o.converted)} became customers`} />
        <Stat label="Flagged comments" value={n(o.flaggedComments)} />
        <Stat label="Email opens" value={pct(o.emailOpenRate)} hint={`${pct(o.emailClickRate)} clicked`} />
      </Grid>
      <TrendChart
        title="Day by day"
        labels={d.series.days}
        series={[
          { key: 'engagement', label: 'Engagement', data: d.series.engagement },
          { key: 'clicks', label: 'Link clicks', data: d.series.clicks },
          { key: 'contacts', label: 'New contacts', data: d.series.contacts },
        ]}
      />
      {d.links.length > 0 && (
        <Card title="Most clicked links">
          <ScrollBox label="Most clicked links">
            <Table size="small" aria-label="Most clicked links">
              <TableBody>
                {d.links.map((l) => (
                  <TableRow key={l.id}><TableCell>{l.label ?? 'Untitled link'}</TableCell><TableCell align="right">{n(l.clicks)}</TableCell></TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        </Card>
      )}
    </Stack>
  );
}

/** A lead type or a source as the contacts carry it; "none" is the contacts without one. */
const part = (k: string) => (k === 'none' ? 'Not set' : k);

function GroupTable({ title, rows }: Readonly<{ title: string; rows: FunnelGroup[] }>) {
  return (
    <Card title={title}>
      {rows.length === 0 ? <Empty>None yet.</Empty> : (
        <ScrollBox label={title}>
          <Table size="small" aria-label={title}>
            <TableHead>
              <TableRow><TableCell>Name</TableCell><TableCell align="right">Contacts</TableCell><TableCell align="right">Became customers</TableCell><TableCell align="right">Conversion</TableCell></TableRow>
            </TableHead>
            <TableBody>
              {rows.map((r) => (
                <TableRow key={r.key}><TableCell>{part(r.key)}</TableCell><TableCell align="right">{n(r.contacts)}</TableCell><TableCell align="right">{n(r.converted)}</TableCell><TableCell align="right">{pct(r.conversion)}</TableCell></TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

function Funnel({ d, from, to }: Readonly<{ d: Data; from: string; to: string }>) {
  const { org } = usePortal();
  const [leadType, setLeadType] = useState('');
  const [origin, setOrigin] = useState('');
  const found = useApi<FunnelData>(funnelPath(org.slug, from, to, leadType, origin));
  const f = found.data;
  const steps = f?.steps ?? d.funnel.steps;
  const timeInStage = f?.timeInStage ?? d.funnel.timeInStage;
  const top = steps[0]?.reached ?? 0;
  const pick = (name: string, value: string, set: (v: string) => void, all: string[]) => (
    <TextField select size="small" label={name} value={value} onChange={(e) => set(e.target.value)} sx={{ minWidth: 200 }}>
      <MenuItem value="">All</MenuItem>
      {all.map((k) => <MenuItem key={k} value={k}>{part(k)}</MenuItem>)}
    </TextField>
  );
  return (
    <Stack spacing={2}>
      {f && (
        <Stack direction={{ xs: 'column', md: 'row' }} spacing={2} sx={{ alignItems: { md: 'center' } }}>
          {pick('Lead type', leadType, setLeadType, f.choices.leadTypes)}
          {pick('Source', origin, setOrigin, f.choices.origins)}
          <Typography variant="body2" color="text.secondary">{n(f.contacts)} contacts, {n(f.lost)} lost</Typography>
        </Stack>
      )}
      <Card title="From contact to customer">
        {steps.length === 0 ? <Empty>No contacts in this window.</Empty> : (
          <Stack spacing={1}>
            {steps.map((s, i) => (
              <Box key={s.stage}>
                <Stack direction="row" sx={{ justifyContent: 'space-between' }}>
                  <Typography variant="body2">{label(s.stage)}</Typography>
                  <Typography variant="body2" color="text.secondary">{n(s.reached)}{i > 0 ? ` · ${pct(s.conversion)} of the step before` : ''}</Typography>
                </Stack>
                <Box sx={{ height: 10, borderRadius: 5, bgcolor: 'action.hover' }}>
                  <Box sx={{ height: 10, borderRadius: 5, bgcolor: 'primary.main', width: top ? `${(s.reached / top) * 100}%` : 0 }} />
                </Box>
              </Box>
            ))}
          </Stack>
        )}
      </Card>
      {timeInStage.length > 0 && (
        <Card title="Average time in each stage">
          <ScrollBox label="Average time in each stage">
            <Table size="small" aria-label="Average time in each stage">
              <TableBody>
                {timeInStage.map((t) => (
                  <TableRow key={t.stage}><TableCell>{label(t.stage)}</TableCell><TableCell align="right">{t.hours >= 48 ? `${Math.round(t.hours / 24)} days` : `${Math.round(t.hours)} hours`}</TableCell></TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        </Card>
      )}
      {f && (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { md: '1fr 1fr' } }}>
          <GroupTable title="By lead type" rows={f.byType} />
          <GroupTable title="By source" rows={f.bySource} />
        </Box>
      )}
    </Stack>
  );
}

function Content({ d }: Readonly<{ d: Data }>) {
  const c = d.content;
  return (
    <Stack spacing={2}>
      <Grid>
        <Stat label="Best hour to post" value={c.bestHour === null ? '—' : hour(c.bestHour)} />
        <Stat label="Best day to post" value={c.bestWeekday === null ? '—' : WEEKDAYS[c.bestWeekday] ?? '—'} />
      </Grid>
      <Card title="Top posts">
        {c.topPosts.length === 0 ? <Empty>No published posts in this window.</Empty> : (
          <ScrollBox label="Top posts">
            <Table size="small" aria-label="Top posts">
              <TableHead>
                <TableRow><TableCell>Post</TableCell><TableCell>Network</TableCell><TableCell align="right">Engagement</TableCell><TableCell align="right">Rate</TableCell></TableRow>
              </TableHead>
              <TableBody>
                {c.topPosts.map((p) => (
                  <TableRow key={p.id}>
                    <TableCell>{p.postUrl ? <Link href={p.postUrl} target="_blank" rel="noopener noreferrer">{p.title ?? 'Untitled post'}</Link> : (p.title ?? 'Untitled post')}</TableCell>
                    <TableCell>{networkName(p.network)}</TableCell>
                    <TableCell align="right">{n(p.engagement)}</TableCell>
                    <TableCell align="right">{pct(p.rate)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <TrendChart title="Engagement by hour" type="bar" axis="category" labels={c.byHour.map((_, h) => hour(h))} series={[{ key: 'engagement', label: 'Engagement', data: c.byHour }]} />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { md: '1fr 1fr' } }}>
        <TallyTable title="Posts by status" rows={c.byStatus} />
        <TallyTable title="Posts by format" rows={c.byFormat} />
      </Box>
    </Stack>
  );
}

const accountName = (a: Data['social']['accounts'][number]) => `${a.name ?? a.handle ?? 'Account'} · ${networkName(a.network)}`;

/** The followers of one account, from the first day they were counted. */
function Growth({ d }: Readonly<{ d: Data }>) {
  const counted = d.social.accounts.filter((a) => a.history.some((x) => x !== null));
  const [id, setId] = useState('');
  const a = counted.find((x) => x.id === id) ?? counted[0];
  if (!a) return null;
  const start = a.history.findIndex((x) => x !== null);
  return (
    <Stack spacing={1}>
      <TextField select size="small" label="Account" value={a.id} onChange={(e) => setId(e.target.value)} sx={{ maxWidth: 360 }}>
        {counted.map((x) => <MenuItem key={x.id} value={x.id}>{accountName(x)}</MenuItem>)}
      </TextField>
      <TrendChart title={`Followers of ${accountName(a)}`} labels={d.series.days.slice(start)} series={[{ key: 'followers', label: 'Followers', data: a.history.slice(start) as number[] }]} />
    </Stack>
  );
}

function Social({ d }: Readonly<{ d: Data }>) {
  const s = d.social;
  return (
    <Stack spacing={2}>
      <Card title="Accounts">
        {s.accounts.length === 0 ? <Empty>No social accounts yet.</Empty> : (
          <ScrollBox label="Accounts">
            <Table size="small" aria-label="Accounts">
              <TableHead>
                <TableRow><TableCell>Account</TableCell><TableCell align="right">Followers</TableCell><TableCell align="right">Growth</TableCell><TableCell align="right">Posts</TableCell><TableCell align="right">Engagement rate</TableCell></TableRow>
              </TableHead>
              <TableBody>
                {s.accounts.map((a) => (
                  <TableRow key={a.id}>
                    <TableCell>{accountName(a)}</TableCell>
                    <TableCell align="right">{n(a.followers)}</TableCell>
                    <TableCell align="right">{a.growth >= 0 ? '+' : ''}{n(a.growth)}</TableCell>
                    <TableCell align="right">{n(a.posts)}</TableCell>
                    <TableCell align="right">{pct(a.engagementRate)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <Growth d={d} />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { md: '1fr 1fr' } }}>
        <TallyTable title="Comment sentiment" rows={s.sentiment} />
        <TallyTable title="Inbox" rows={s.inboxByStatus} />
      </Box>
    </Stack>
  );
}

function Contacts({ d }: Readonly<{ d: Data }>) {
  const c = d.contacts;
  return (
    <Stack spacing={2}>
      <Grid>
        <Stat label="Contacts" value={n(c.total)} />
        <Stat label="With email" value={n(c.withEmail)} />
        <Stat label="With phone" value={n(c.withPhone)} />
        <Stat label="Opted out" value={n(c.optedOut)} />
      </Grid>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { md: '1fr 1fr 1fr' } }}>
        <TallyTable title="Where they came from" rows={c.byOrigin} />
        <TallyTable title="Stage" rows={c.byStage} />
        <TallyTable title="City" rows={c.byCity} name={(k) => k || 'Not set'} />
      </Box>
    </Stack>
  );
}

function AiTable({ title, rows }: Readonly<{ title: string; rows: AiRow[] }>) {
  return (
    <Card title={title}>
      {rows.length === 0 ? <Empty>None yet.</Empty> : (
        <ScrollBox label={title}>
          <Table size="small" aria-label={title}>
            <TableHead>
              <TableRow><TableCell>Name</TableCell><TableCell align="right">Calls</TableCell><TableCell align="right">Tokens</TableCell><TableCell align="right">Cost</TableCell></TableRow>
            </TableHead>
            <TableBody>
              {rows.map((r) => (
                <TableRow key={r.key}>
                  <TableCell>{r.name || label(r.key)}</TableCell>
                  <TableCell align="right">{n(r.calls)}</TableCell>
                  <TableCell align="right">{n(r.tokens)}</TableCell>
                  <TableCell align="right">{usd(r.usd)}{r.unpriced > 0 ? ` + ${n(r.unpriced)} without a price` : ''}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

function Automation({ d }: Readonly<{ d: Data }>) {
  const a = d.automation;
  return (
    <Stack spacing={2}>
      <Grid>
        <Stat label="Runs" value={n(a.runs)} />
        <Stat label="Succeeded" value={pct(a.successRate)} hint={`${n(a.completed)} completed, ${n(a.partial)} partly`} />
        <Stat label="Failed" value={n(a.failed)} />
        <Stat label="AI cost" value={usd(a.ai.usd)} hint={`${n(a.ai.calls)} calls, ${n(a.ai.tokens)} tokens${a.ai.unpriced ? `, ${n(a.ai.unpriced)} without a price` : ''}`} />
      </Grid>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { md: '1fr 1fr 1fr' } }}>
        <TallyTable title="Runs by workflow" rows={a.byWorkflow} />
        <TallyTable title="Sequence enrollments" rows={a.enrollments} />
        <TallyTable title="Outreach tasks" rows={a.tasks} />
      </Box>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { md: '1fr 1fr' } }}>
        <AiTable title="AI cost by agent" rows={a.ai.byAgent} />
        <AiTable title="AI cost by feature" rows={a.ai.byFeature} />
      </Box>
    </Stack>
  );
}
