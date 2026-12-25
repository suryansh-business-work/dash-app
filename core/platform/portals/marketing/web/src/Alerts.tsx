/** Alerts: what happened in the last days that somebody should know about, each with the page to deal with it. */
import {
  Card, formatDateTime, NoticeBell, noticesChanged, orgApi, request, sectionPath, SectionHeader, StatusChip, useApi, useNoticesChanged, usePortal,
} from '@dashapp/platform-ui';
import CampaignIcon from '@mui/icons-material/CampaignOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { Empty, Loading, Problem, useRun } from './common.tsx';

type Alert = { id: string; kind: string; title: string; detail: string; at: string; section: string; query: string; new: boolean };
export type AlertsAnswer = { items: Alert[]; new: number; days: number; kinds: Array<{ id: string; label: string; on: boolean }>; mutedUntil: string | null; sound: boolean };

const NAMES: Record<string, string> = {
  'post-failed': 'Not published', 'post-published': 'Published', approval: 'Needs your approval', account: 'Account problem', 'campaign-failed': 'Campaign failed',
  'post-removed': 'Deleted at the network', chat: 'New direct message', handover: 'Needs a person', inbox: 'New message', 'web-lead': 'New lead', task: 'Task due', 'run-failed': 'Automation failed',
};
const alertsPath = (org: string) => `${orgApi(org)}/alerts`;
const pageOf = (org: string, a: Alert) => `${sectionPath(org, a.section)}${a.query}`;
/** Seen up to the newest alert the person was shown: one that came since then stays new. */
const markSeen = (org: string, a: AlertsAnswer) => request(alertsPath(org), { method: 'PUT', body: { seenAt: a.items[0]!.at } });
const MUTES: Array<[number, string]> = [[1, 'Quiet for an hour'], [8, 'For 8 hours'], [24, 'For a day']];
const BAD = new Set(['post-failed', 'account', 'campaign-failed', 'run-failed']);

/** A short, quiet tone; browsers allow it once the person has clicked something on the page. */
function chime() {
  const audio = new AudioContext();
  const tone = audio.createOscillator();
  const volume = audio.createGain();
  tone.frequency.value = 880;
  volume.gain.value = 0.05;
  tone.connect(volume).connect(audio.destination);
  tone.onended = () => void audio.close();
  tone.start();
  tone.stop(audio.currentTime + 0.25);
}

/** Rings when an alert is newer than the ones heard of before, if the person wants a sound and the bell is not resting. */
export function ringer() {
  let last: string | null = null;
  return (a: AlertsAnswer) => {
    const newest = a.items.find((i) => i.new)?.at ?? '';
    if (last !== null && newest > last && a.sound && !a.mutedUntil) chime();
    if (last === null || newest > last) last = newest;
  };
}

/** The bell in the header: the latest alerts on every page. */
export function AlertsBell() {
  const { org } = usePortal();
  const [heard] = useState(ringer);
  return (
    <NoticeBell<AlertsAnswer>
      name="Alerts"
      icon={CampaignIcon}
      path={alertsPath(org.slug)}
      read={(a) => (heard(a), {
        unread: a.mutedUntil ? 0 : a.new,
        items: a.items.map((i) => ({ id: i.id, title: i.title, detail: [NAMES[i.kind], i.detail].filter(Boolean).join(': '), at: i.at, unread: i.new, href: pageOf(org.slug, i) })),
      })}
      onSeen={(a) => markSeen(org.slug, a)}
      page={sectionPath(org.slug, 'alerts')}
    />
  );
}

export function Alerts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const alerts = useApi<AlertsAnswer>(alertsPath(org.slug));
  useNoticesChanged(alerts.reload);
  const [kind, setKind] = useState('');
  const [busy, run] = useRun();
  const a = alerts.data;
  if (!a) return <Stack spacing={2}><SectionHeader title={title} />{alerts.error ? <Problem error={alerts.error} retry={alerts.reload} /> : <Loading />}</Stack>;

  const save = async (work: () => Promise<unknown>) => {
    await run(work);
    noticesChanged();
  };
  const put = (body: object) => save(() => request(alertsPath(org.slug), { method: 'PUT', body }));
  const toggle = (id: string, on: boolean) => {
    const off = a.kinds.filter((k) => (k.id === id ? !on : !k.on)).map((k) => k.id);
    return save(() => request(alertsPath(org.slug), { method: 'PUT', body: { off } }));
  };
  const shown = a.items.filter((i) => !kind || i.kind === kind);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description={`What happened in the last ${a.days} days that needs somebody. ${a.new === 0 ? 'You have seen everything.' : `${a.new} new.`}`}
        actions={<Button variant="contained" disabled={busy || a.new === 0} onClick={() => void save(() => markSeen(org.slug, a))}>Mark all as seen</Button>}
      />
      <TextField select size="small" label="Show" value={kind} onChange={(e) => setKind(e.target.value)} sx={{ maxWidth: 320 }}>
        <MenuItem value="">Everything</MenuItem>
        {a.kinds.map((k) => <MenuItem key={k.id} value={k.id}>{k.label}</MenuItem>)}
      </TextField>
      <Card>
        {shown.length === 0 && <Empty>Nothing here. New alerts appear by themselves.</Empty>}
        <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {shown.map((i) => (
            <Box key={i.id} component="li" sx={{ display: 'flex', gap: 1.5, alignItems: 'center', flexWrap: 'wrap' }}>
              <StatusChip label={NAMES[i.kind]!} tone={BAD.has(i.kind) ? 'bad' : 'info'} />
              <Box sx={{ flex: '1 1 260px', minWidth: 0 }}>
                <Typography variant="body1" sx={{ fontWeight: i.new ? 600 : 400, overflowWrap: 'anywhere' }}>{i.title}{i.new && ' (new)'}</Typography>
                <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{[i.detail, formatDateTime(i.at)].filter(Boolean).join(' · ')}</Typography>
              </Box>
              <Button component={Link} to={pageOf(org.slug, i)} color="inherit" variant="outlined" aria-label={`Open ${i.title}`}>Open</Button>
            </Box>
          ))}
        </Stack>
      </Card>
      <Card title="What you want to hear about">
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center', mb: 1 }}>
          <Typography variant="body2" sx={{ flexGrow: 1 }}>{a.mutedUntil ? `The bell is quiet until ${formatDateTime(a.mutedUntil)}.` : 'The bell shows new alerts.'}</Typography>
          {a.mutedUntil
            ? <Button disabled={busy} onClick={() => void put({ muteHours: 0 })}>Show them again</Button>
            : MUTES.map(([hours, label]) => <Button key={hours} disabled={busy} onClick={() => void put({ muteHours: hours })}>{label}</Button>)}
        </Stack>
        <FormControlLabel sx={{ display: 'flex', mb: 1 }} disabled={busy} control={<Switch checked={a.sound} onChange={(e) => void put({ sound: e.target.checked })} />} label="Play a sound for something new" />
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>Only for you. Others keep their own choice.</Typography>
        {a.kinds.map((k) => (
          <FormControlLabel key={k.id} sx={{ display: 'flex' }} disabled={busy} control={<Switch checked={k.on} onChange={(e) => void toggle(k.id, e.target.checked)} />} label={k.label} />
        ))}
      </Card>
    </Stack>
  );
}
