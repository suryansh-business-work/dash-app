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
export type AlertsAnswer = { items: Alert[]; new: number; days: number; kinds: Array<{ id: string; label: string; on: boolean }> };

const NAMES: Record<string, string> = {
  'post-failed': 'Not published', 'post-published': 'Published', approval: 'Needs your approval', account: 'Account problem', 'campaign-failed': 'Campaign failed',
  inbox: 'New message', 'web-lead': 'New lead', task: 'Task due', 'run-failed': 'Automation failed',
};
const alertsPath = (org: string) => `${orgApi(org)}/alerts`;
const pageOf = (org: string, a: Alert) => `${sectionPath(org, a.section)}${a.query}`;
/** Seen up to the newest alert the person was shown: one that came since then stays new. */
const markSeen = (org: string, a: AlertsAnswer) => request(alertsPath(org), { method: 'PUT', body: { seenAt: a.items[0]!.at } });
const BAD = new Set(['post-failed', 'account', 'campaign-failed', 'run-failed']);

/** The bell in the header: the latest alerts on every page. */
export function AlertsBell() {
  const { org } = usePortal();
  return (
    <NoticeBell<AlertsAnswer>
      name="Alerts"
      icon={CampaignIcon}
      path={alertsPath(org.slug)}
      read={(a) => ({
        unread: a.new,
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
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>Only for you. Others keep their own choice.</Typography>
        {a.kinds.map((k) => (
          <FormControlLabel key={k.id} sx={{ display: 'flex' }} disabled={busy} control={<Switch checked={k.on} onChange={(e) => void toggle(k.id, e.target.checked)} />} label={k.label} />
        ))}
      </Card>
    </Stack>
  );
}
