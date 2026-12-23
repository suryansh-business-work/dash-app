/**
 * DNS records: what is written down, next to what the internet answers today. The records a domain has that nobody
 * wrote down are found and added from here; the records at the provider are changed from here too (`DnsManage`).
 */
import { Card, formatDateTime, notifyWarning, SectionHeader, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { addDns, checkDns, dnsLivePath, findDns, modulePage, str, type DnsFound, type DnsLive, type DnsSeen, type Page } from './api.ts';
import { EmbeddedModule, Loaded, Rows, Stats, Status, useAct } from './common.tsx';
import { DnsManage } from './DnsManage.tsx';

const LIVE = ['dns-records', 'domains'];
const isWrong = (i: DnsSeen) => ['differs', 'missing', 'unknown'].includes(i.state);

export function DnsRecords({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Every record is looked up once a day, so a change nobody wrote down shows here. Records can be changed at your DNS provider from here, once its connection is set up in Integrations." />
      <Loaded<DnsLive> path={dnsLivePath(org.slug)} live={LIVE}>{(d, reload) => <Seen live={d} reload={reload} />}</Loaded>
      <DnsManage />
      <FindRecords />
      <EmbeddedModule module="dns-records" title="All records" />
    </Stack>
  );
}

function Seen({ live, reload }: Readonly<{ live: DnsLive; reload: () => void }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const [all, setAll] = useState(false);
  const count = (...states: string[]) => states.reduce((sum, s) => sum + (live.counts[s] ?? 0), 0);
  const wrong = live.items.filter(isWrong);
  const shown = all ? [...wrong, ...live.items.filter((i) => !isWrong(i))] : wrong;
  return (
    <Card
      title="Seen from the internet"
      action={<Button variant="outlined" color="inherit" disabled={busy || live.items.length === 0} onClick={() => void act(() => checkDns(org.slug).then(reload), 'Checked.')}>{busy ? 'Checking…' : 'Check now'}</Button>}
    >
      <Stats items={[['As written', count('matches')], ['Different or not there', count('differs', 'missing')], ['Behind a proxy', count('proxied')], ['No answer yet', count('unknown', 'waiting')]]} />
      <Rows
        label="Records seen" head={['Host', 'Type', 'Written down', 'The internet says', 'State']}
        empty={live.items.length === 0 ? 'No record is written down yet.' : 'Nothing is wrong.'}
        rows={shown.map((i) => ({
          key: i.id,
          cells: [i.host, i.type.toUpperCase(), <Value key="w" text={i.value} />, <Value key="s" text={i.error ?? (i.seen.join('\n') || '—')} />, <Status key="t" value={i.state === 'unknown' ? 'unseen' : i.state} />],
        }))}
      />
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        {live.items.length > wrong.length && <Button color="inherit" onClick={() => setAll(!all)}>{all ? 'Show only what is wrong' : `Show all ${live.items.length}`}</Button>}
        {live.checkedAt && <Typography variant="caption" color="text.secondary">Looked up {formatDateTime(live.checkedAt)}</Typography>}
      </Stack>
    </Card>
  );
}

function Value({ text }: Readonly<{ text: string }>) {
  return <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', minWidth: 140 }}>{text}</Typography>;
}

const same = (r: DnsFound) => `${r.type} ${r.name} ${r.value}`;

function FindRecords() {
  const { org } = usePortal();
  const domains = useApi<Page>(modulePage(org.slug, 'domains')).data?.items ?? [];
  const { busy, act } = useAct();
  const [domain, setDomain] = useState('');
  const [found, setFound] = useState<DnsFound[] | null>(null);
  const [off, setOff] = useState<string[]>([]);
  const find = async () => {
    const answer = await findDns(org.slug, domain);
    setOff([]);
    setFound(answer.items);
  };
  const add = async (chosen: DnsFound[]) => {
    const { left } = await addDns(org.slug, domain, chosen);
    setFound(null);
    if (left.length > 0) notifyWarning(`Not added, as it is there already or does not fit: ${left.join(', ')}.`);
  };
  const table = (records: DnsFound[]) => {
    const chosen = records.filter((r) => !off.includes(same(r)));
    return (
      <>
        <Rows
          label="Found records" head={['Add', 'Type', 'Name', 'Value']} empty="Everything found is written down already."
          rows={records.map((r) => ({
            key: same(r),
            cells: [
              <Checkbox
                key="c" checked={chosen.includes(r)} slotProps={{ input: { 'aria-label': `Add ${same(r)}` } }}
                onChange={(_, on) => setOff((o) => (on ? o.filter((k) => k !== same(r)) : [...o, same(r)]))}
              />,
              r.type.toUpperCase(), r.name, <Value key="v" text={r.priority === null ? r.value : `${r.priority} ${r.value}`} />,
            ],
          }))}
        />
        {records.length > 0 && <Button variant="contained" color="inherit" disabled={busy || chosen.length === 0} onClick={() => void act(() => add(chosen), 'Written down.')}>Write down {chosen.length}</Button>}
        {records.length > 0 && <Alert severity="info" sx={{ mt: 1 }}>Only the usual names are looked at: a record at another name is not found.</Alert>}
      </>
    );
  };
  return (
    <Card title="Find records nobody wrote down">
      <Stack direction="row" spacing={1} sx={{ maxWidth: 560 }}>
        <TextField select label="Domain" value={domain} onChange={(e) => { setDomain(e.target.value); setFound(null); }} helperText="Looks at the usual names, such as www, api and mail." fullWidth>
          {domains.map((d) => <MenuItem key={d.id} value={d.id}>{str(d.values.domain)}</MenuItem>)}
        </TextField>
        <Button variant="outlined" color="inherit" disabled={busy || !domain} onClick={() => void act(find, 'Looked up.')} sx={{ alignSelf: 'flex-start' }}>Find</Button>
      </Stack>
      {found && table(found)}
    </Card>
  );
}
