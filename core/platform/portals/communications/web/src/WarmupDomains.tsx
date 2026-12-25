/** Whether the domains of the pool are set up to be trusted: SPF, DKIM, DMARC, MX and three blocklists, with what to fix. */
import { Card, errorMessage, formatDateTime, SectionHeader, StatusChip, useApi, usePortal, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, Problem } from './common.tsx';
import { DomainScore } from './WarmupDashboard.tsx';
import { checkDomain, domainsPath, type Domain, type Domains } from './warmupApi.ts';

type Check = [string, string, Tone];

/** One line per check; nothing is shown for a domain that was never checked. */
export function checksOf(d: Domain): Check[] {
  if (!d.spf || !d.dkim || !d.dmarc || !d.mx) return [];
  const lists = d.blocklists ?? [];
  const listed = lists.filter((l) => l.listed).map((l) => l.name);
  const looked = lists.filter((l) => l.checked).length;
  const lines: Check[] = [
    ['SPF', d.spf.ok ? 'Found' : 'Missing', d.spf.ok ? 'good' : 'bad'],
    ['DKIM', d.dkim.ok ? `Found (${d.dkim.selector})` : 'Not found', d.dkim.ok ? 'good' : 'bad'],
    ['DMARC', d.dmarc.ok ? (d.dmarc.policy ? `Found, policy ${d.dmarc.policy}` : 'Found') : 'Missing', d.dmarc.ok ? (d.dmarc.policy === 'none' ? 'warn' : 'good') : 'bad'],
    ['MX', d.mx.ok ? `${d.mx.hosts.length} mail ${d.mx.hosts.length === 1 ? 'server' : 'servers'}` : 'No mail server', d.mx.ok ? 'good' : 'bad'],
  ];
  if (listed.length) lines.push(['Blocklists', `Listed on ${listed.join(', ')}`, 'bad']);
  else lines.push(['Blocklists', looked === 0 ? 'Could not be checked' : `Clean on ${looked} of ${lists.length}`, looked === 0 ? 'warn' : 'good']);
  return lines;
}

/** One domain with what was found, and a button to look again (`check`). */
export function DomainCard({ domain: d, check: look, onDone }: Readonly<{ domain: Domain; check: (domain: string) => Promise<unknown>; onDone: () => void }>) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const check = async () => {
    setBusy(true);
    setProblem(null);
    try {
      await look(d.domain);
      onDone();
    } catch (e) {
      setProblem(errorMessage(e));
    }
    setBusy(false);
  };
  const lines = checksOf(d);
  return (
    <Card title={d.domain} action={<DomainScore domain={d} />}>
      <Stack spacing={1.25}>
        <Typography variant="body2" color="text.secondary">{d.checkedAt ? `Checked ${formatDateTime(d.checkedAt)}. It is checked again every day.${typeof d.before === 'number' && d.before !== d.score ? ` It had ${d.before} before.` : ''}` : 'Not checked yet. It is checked within a few minutes, or press the button.'}</Typography>
        {lines.map(([name, text, tone]) => (
          <Stack key={name} direction="row" sx={{ justifyContent: 'space-between', gap: 1, alignItems: 'center' }}>
            <Typography variant="body2">{name}</Typography>
            <StatusChip label={text} tone={tone} />
          </Stack>
        ))}
        {d.fixes.length > 0 && (
          <Alert severity="warning">
            <Typography variant="body2" sx={{ fontWeight: 600 }}>What to fix</Typography>
            <ul style={{ margin: 0, paddingLeft: 20 }}>{d.fixes.map((f) => <li key={f}>{f}</li>)}</ul>
          </Alert>
        )}
        {problem && <Alert severity="error">{problem}</Alert>}
        <div><Button variant="outlined" disabled={busy} onClick={() => void check()} aria-label={`${d.checkedAt ? 'Check again' : 'Check now'}: ${d.domain}`}>{busy ? 'Checking…' : d.checkedAt ? 'Check again' : 'Check now'}</Button></div>
      </Stack>
    </Card>
  );
}

export function WarmupDomains() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Domains>(domainsPath(org.slug));
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  return (
    <Stack spacing={2}>
      <SectionHeader title="Sending domains" description="Providers trust a domain that proves who sends for it. Each domain of the pool is scored out of 100." />
      {data.items.length === 0 && <Empty>No domain yet. The domains of the mailboxes show here once there is a mailbox.</Empty>}
      {data.items.map((d) => <DomainCard key={d.domain} domain={d} check={(name) => checkDomain(org.slug, name)} onDone={reload} />)}
    </Stack>
  );
}
