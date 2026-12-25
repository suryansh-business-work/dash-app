/** One website campaign: its figures, which version does better, its pages, its leads and what it was before. */
import {
  canManage, Card, DataTable, DetailHero, formatDateTime, sectionPath, StatTile, StatusChip, TrendChart, UrlTabs, useApi, useConfirm, usePortal, type DataColumn,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { Empty, Loading, plural, Problem, Status, useRun } from '../common.tsx';
import { act, askCampaign, campaignPath, DEVICES, EFFECTS, KINDS, shownState, TRIGGERS, type Detail, type Figures, type WebCampaign } from './api.ts';
import { SubmitDialog } from '../campaigns/dialogs.tsx';
import { CampaignDialog } from './CampaignDialog.tsx';
import { Leads } from './Leads.tsx';
import { Preview } from './Preview.tsx';
import { TryIt } from './TryIt.tsx';

const FIGURES: DataColumn<Figures>[] = [
  { field: 'views', header: 'Views', type: 'number', align: 'right' },
  { field: 'people', header: 'People', type: 'number', align: 'right' },
  { field: 'clicks', header: 'Clicks', type: 'number', align: 'right' },
  { field: 'leads', header: 'Leads', type: 'number', align: 'right' },
  { field: 'closes', header: 'Closed', type: 'number', align: 'right' },
  { field: 'rate', header: 'Success %', type: 'number', align: 'right' },
];

/** "From 1 Dec 2026 to 5 Jan 2027, every year". */
export function datesText(c: WebCampaign): string {
  const from = c.from ? `From ${formatDateTime(c.from)}` : 'Since it was started';
  const until = c.until ? ` to ${formatDateTime(c.until)}` : ', with no end';
  return `${from}${until}${c.yearly ? ', every year' : ''}`;
}

export function CampaignPage({ id, onOpen, onBack }: Readonly<{ id: string; onOpen: (id: string) => void; onBack: () => void }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const [days, setDays] = useState(30);
  const page = useApi<Detail>(`${campaignPath(org.slug, id)}?days=${days}`);
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const [dialog, setDialog] = useState<'edit' | 'ask' | null>(null);
  const d = page.data;
  const back = <Box><Button color="inherit" onClick={onBack}>Back to the website campaigns</Button></Box>;
  if (!d) return <Stack spacing={1.5}>{back}{page.error ? <Problem error={page.error} retry={page.reload} /> : <Loading />}</Stack>;
  const c = d.campaign;
  const running = c.state === 'live' || c.state === 'scheduled';
  const waits = c.state === 'waiting';
  const draft = c.state === 'draft';
  const many = c.variants.length > 1;
  const reread = () => {
    setDialog(null);
    page.reload();
  };

  const go = async (action: string, done: string) => {
    if (await run(() => act(org.slug, id, action), done)) page.reload();
  };
  const start = async () => {
    const others = c.meets.map((m) => `${m.name} (priority ${m.priority})`).join(', ');
    const sure = !others || await confirm({ title: `Start ${c.name}?`, message: `It shares pages and days with ${others}. Only the one with the highest priority shows; this one has ${c.priority}.`, confirmLabel: 'Start anyway' });
    if (!sure) return;
    await go('start', 'It is on.');
  };
  const copy = () => run(async () => onOpen((await act(org.slug, id, 'copy')).id), 'Copied as a draft.');
  const remove = async () => {
    if (!(await confirm({ title: `Delete ${c.name}?`, message: 'Its figures, versions and leads go too. The contacts stay.', confirmLabel: 'Delete', destructive: true }))) return;
    if (await run(() => act(org.slug, id, 'remove'), 'Campaign deleted.')) onBack();
  };
  const button = (label: string, work: () => void, color: 'inherit' | 'error' = 'inherit') => (
    <Button key={label} color={color} variant="outlined" disabled={busy} onClick={work}>{label}</Button>
  );

  return (
    <Stack spacing={1.5}>
      {back}
      <DetailHero
        title={c.name}
        subtitle={datesText(c)}
        chips={<><Status value={shownState(c.state)} /><StatusChip label={KINDS[c.kind]!} /></>}
        actions={(
          <>
            {manager && !running && <Button variant="contained" disabled={busy} onClick={() => void start()}>{waits ? 'Approve and start' : 'Start'}</Button>}
            {draft && button('Ask for approval', () => setDialog('ask'))}
            {manager && running && button('Pause', () => void go('pause', 'Paused.'))}
            {manager && (running || c.state === 'paused') && button('Stop', () => void go('stop', 'Stopped.'))}
            {(draft || (manager && !waits)) && button('Edit', () => setDialog('edit'))}
            {button('Copy', () => void copy())}
            {manager && c.state !== 'live' && !waits && button('Delete', () => void remove(), 'error')}
          </>
        )}
        stats={(
          <>
            <StatTile label="Views" value={d.total.views} />
            <StatTile label="People" value={d.total.people} hint="Without browsers that ask not to be followed" />
            <StatTile label="Clicks" value={d.total.clicks} />
            <StatTile label="Leads" value={d.total.leads} />
            <StatTile label="Success" value={`${d.total.rate}%`} hint="Clicked or sent the form" />
            <StatTile label="Closed it" value={`${d.total.closeRate}%`} />
          </>
        )}
      />
      {waits && (
        <Alert severity="info" action={<Button color="inherit" size="small" component={Link} to={sectionPath(org.slug, 'approvals')}>Open the approvals</Button>}>
          It waits for an owner or admin and cannot change until then. Whoever asked can take the request back.
        </Alert>
      )}
      {c.meets.length > 0 && (
        <Alert severity="info">It shares pages and days with {c.meets.map((m) => `${m.name} (priority ${m.priority})`).join(', ')}. Only the one with the highest priority shows; this one has {c.priority}.</Alert>
      )}
      <TextField select size="small" label="Period" value={days} onChange={(e) => setDays(Number(e.target.value))} sx={{ width: 180 }}>
        {[7, 30, 90, 365].map((n) => <MenuItem key={n} value={n}>Last {n} days</MenuItem>)}
      </TextField>
      <UrlTabs
        label="Campaign details"
        items={[
          {
            value: 'results', label: 'Results', content: (
              <Stack spacing={2}>
                <Card>
                  <TrendChart title="Day by day" labels={d.days} series={[
                    { key: 'views', label: 'Views', data: d.viewsByDay }, { key: 'clicks', label: 'Clicks', data: d.clicksByDay }, { key: 'leads', label: 'Leads', data: d.leadsByDay },
                  ]} />
                </Card>
                {many && <Versions detail={d} onPick={manager ? (v) => void go(v ? `winner/${v}` : 'test', v ? 'Everybody sees this version now.' : 'The test goes on.') : undefined} />}
              </Stack>
            ),
          },
          {
            value: 'pages', label: 'Pages', count: d.pages.length,
            content: <DataTable tableId="web-campaign-pages" ariaLabel="Pages of the campaign" columns={[{ field: 'page', header: 'Page', hideable: false }, ...FIGURES] as DataColumn<Detail['pages'][number]>[]} rows={d.pages} getRowId={(p) => p.page} emptyText="Nobody has seen it yet." />,
          },
          { value: 'leads', label: 'Leads', content: <Leads campaign={id} /> },
          { value: 'setup', label: 'Setup', content: <Setup campaign={c} /> },
          { value: 'try', label: 'Try it', content: <TryIt campaigns={[c]} started={c} onOpen={onOpen} /> },
          {
            value: 'versions', label: 'History', count: d.versions.length,
            content: (
              <Card title="What it was before">
                {d.versions.length === 0 && <Empty>Nothing was changed yet. The last 10 changes are kept.</Empty>}
                <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
                  {d.versions.map((v) => (
                    <Stack key={v.id} component="li" direction="row" spacing={2} sx={{ alignItems: 'center' }}>
                      <Typography variant="body2" sx={{ flex: 1 }}>{v.name}, until {v.by} changed it on {formatDateTime(v.at)}</Typography>
                      {(draft || (manager && !waits)) && button('Put this back', () => void go(`versions/${v.id}`, 'It is as it was.'))}
                    </Stack>
                  ))}
                </Stack>
              </Card>
            ),
          },
        ]}
      />
      {dialog === 'edit' && <CampaignDialog campaign={c} kind={c.kind} onClose={() => setDialog(null)} onDone={reread} />}
      {dialog === 'ask' && (
        <SubmitDialog
          what="It"
          approving="Approving it puts it on the website."
          send={(reviewer, note) => askCampaign(org.slug, id, reviewer, note)}
          onClose={() => setDialog(null)}
          onDone={reread}
        />
      )}
    </Stack>
  );
}

function Versions({ detail: d, onPick }: Readonly<{ detail: Detail; onPick?: (variant: string) => void }>) {
  const leader = d.variants.find((v) => v.id === d.leader);
  const { winner } = d.campaign;
  const verdict = () => {
    if (!leader) return 'No version does better than the others yet.';
    const name = `Version ${leader.id.toUpperCase()}`;
    if (d.sure) return `${name} does better, and that is more than luck.`;
    return `${name} is ahead, but it may be luck. Wait until every version was seen by at least ${plural(d.enough, 'person', 'people')}.`;
  };
  return (
    <Card title="Which version does better" action={winner && onPick && <Button onClick={() => onPick('')}>Go on testing</Button>}>
      <Typography variant="body2" sx={{ mb: 1.5 }}>{winner ? `Everybody sees version ${winner.toUpperCase()}.` : verdict()}</Typography>
      <DataTable
        tableId="web-campaign-versions"
        ariaLabel="Versions of the campaign"
        columns={[
          { field: 'id', header: 'Version', hideable: false, render: (v) => `${v.id.toUpperCase()}: ${v.title}` },
          ...FIGURES as DataColumn<Detail['variants'][number]>[],
          ...(onPick ? [{ field: 'pick', header: '', type: 'actions' as const, render: (v: Detail['variants'][number]) => v.id !== winner && <Button size="small" onClick={() => onPick(v.id)}>Show {v.id.toUpperCase()} to everybody</Button> }] : []),
        ]}
        rows={d.variants}
        getRowId={(v) => v.id}
      />
    </Card>
  );
}

function Setup({ campaign: c }: Readonly<{ campaign: WebCampaign }>) {
  const amount = { delay: `: ${c.triggerValue} seconds`, scroll: `: ${c.triggerValue}%` }[c.trigger] ?? '';
  const lines = [
    `Pages: ${c.pages.join(', ') || 'every page'}`,
    ...(c.exceptPages.length > 0 ? [`Never on: ${c.exceptPages.join(', ')}`] : []),
    `Devices: ${DEVICES[c.device]}`,
    `${TRIGGERS[c.trigger]}${amount}`,
    c.againHours === 0 ? 'Never again after it was closed' : `Again ${plural(c.againHours, 'hour', 'hours')} after it was closed`,
    ...(c.maxViews > 0 ? [`At most ${plural(c.maxViews, 'time', 'times')} for one visitor`] : []),
    ...(c.countdown ? ['It shows the time that is left'] : []),
    ...(c.kind === 'banner' ? [`In the element ${c.place} of the page`] : []),
    ...(c.effect ? [EFFECTS[c.effect]!] : []),
    ...(c.onceDone ? ['Not again for people who did what it asks'] : []),
    ...c.dates.map((d) => `Also from ${formatDateTime(d.startsAt)} until ${formatDateTime(d.endsAt)}`),
  ];
  return (
    <Stack spacing={2}>
      <Card title="Where and when">{lines.map((l) => <Typography key={l} variant="body2">{l}</Typography>)}</Card>
      {c.variants.map((v) => (
        <Card key={v.id} title={`Version ${v.id.toUpperCase()}, share ${v.weight}`}><Preview campaign={c} variant={v} /></Card>
      ))}
    </Stack>
  );
}
