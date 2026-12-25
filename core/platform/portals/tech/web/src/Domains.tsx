/**
 * Domains and hosts: which hosts production answers for that staging does not (and syncing staging to match), where
 * each host's traffic goes, when registrations and certificates run out, and what the internet itself says about them.
 */
import { Card, DetailDrawer, formatDateTime, KeyValues, PanelSection, ScrollBox, SectionHeader, Stat, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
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
import { useState } from 'react';
import { checkCertificates, checkDomains, expiryPath, routesPath, stagingPath, syncAllStaging, syncStaging, type CertificateCheck, type Expiry, type ExpiryRow, type Pair, type Route, type Staging } from './api.ts';
import { EmbeddedModule, Empty, Loaded, Loading, message, Problem, Rows, Status, useAct } from './common.tsx';

export function StagingHosts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [domain, setDomain] = useState('');
  const data = useApi<Staging>(stagingPath(org.slug, domain));
  const [notice, setNotice] = useState<{ tone: 'success' | 'error'; text: string } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const domains = data.data!.domains;
  const c = domain ? data.data!.compare : null;

  const run = async (what: string, change: () => Promise<string>) => {
    setBusy(what);
    try {
      setNotice({ tone: 'success', text: await change() });
    } catch (e) {
      setNotice({ tone: 'error', text: message(e) });
    } finally {
      setBusy(null);
    }
    data.reload();
  };
  const sync = (p: Pair) => run(p.id, async () => {
    const r = await syncStaging(org.slug, { domain, type: p.type, name: p.name });
    return `${p.stagingHost} now matches production (${r.updated} changed, ${r.created} added, ${r.removed} removed).`;
  });
  const syncAll = () => run('all', async () => `${(await syncAllStaging(org.slug, domain)).hosts} hosts now match production.`);
  const behind = c ? c.pairs.filter((p) => p.state !== 'matched' && p.fixable).length : 0;

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Staging sits one label deeper than production: app is answered by app and its staging copy by staging.app. Syncing copies production onto staging, never the other way." />
      <TextField select label="Domain" value={domain} onChange={(e) => setDomain(e.target.value)} size="small" sx={{ maxWidth: 360 }}>
        <MenuItem value="">Pick a domain</MenuItem>
        {domains.map((d) => <MenuItem key={d.id} value={d.id}>{d.domain}</MenuItem>)}
      </TextField>
      {domains.length === 0 && <Empty>Add a domain and its DNS records first.</Empty>}
      {notice && <Alert severity={notice.tone} onClose={() => setNotice(null)}>{notice.text}</Alert>}
      {c && (
        <>
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
            <Stat label="In sync" value={c.matched} />
            <Stat label="No staging" value={c.missingStaging} />
            <Stat label="No production" value={c.missingProduction} />
            <Stat label="Values differ" value={c.differs} />
          </Box>
          {c.inSync && <Alert severity="success">Staging matches production for every {c.pairedTypes.join(', ')} host.</Alert>}
          <Card title="Hosts" action={behind > 1 && <Button variant="outlined" color="inherit" disabled={busy !== null} onClick={() => void syncAll()}>Sync all {behind}</Button>}>
            {c.pairs.length === 0 ? <Empty>This domain has no {c.pairedTypes.join(', ')} records.</Empty> : (
              <ScrollBox label="Hosts">
                <Table size="small" aria-label="Hosts">
                  <TableHead>
                    <TableRow>
                      <TableCell>Type</TableCell>
                      <TableCell>Production</TableCell>
                      <TableCell>Staging</TableCell>
                      <TableCell>State</TableCell>
                      <TableCell align="right">Change</TableCell>
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {c.pairs.map((p) => (
                      <TableRow key={p.id}>
                        <TableCell>{p.type}</TableCell>
                        <TableCell>{p.host}<Box component="div" sx={{ color: 'text.secondary', fontSize: '0.8125rem' }}>{p.productionValues.join(', ') || '—'}</Box></TableCell>
                        <TableCell>{p.stagingHost}<Box component="div" sx={{ color: 'text.secondary', fontSize: '0.8125rem' }}>{p.stagingValues.join(', ') || '—'}</Box></TableCell>
                        <TableCell><Status value={p.state} /></TableCell>
                        <TableCell align="right">
                          {p.state !== 'matched' && p.fixable && (
                            <Button size="small" color="inherit" disabled={busy !== null} onClick={() => void sync(p)}>Sync staging</Button>
                          )}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            )}
          </Card>
        </>
      )}
    </Stack>
  );
}

/** Domain and location on the left, the address it goes to on the right, grouped by domain. */
export function PortMapping({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const data = useApi<{ routes: Route[] }>(routesPath(org.slug));
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const routes = data.data!.routes;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Every DNS record with a proxy target: the host people open and the address the web server sends it to." />
      <Card>
        {routes.length === 0 ? <Empty>No DNS record has a proxy target yet.</Empty> : (
          <ScrollBox label="Port mapping">
            <Table size="small" aria-label="Port mapping">
              <TableHead>
                <TableRow>
                  <TableCell>Domain</TableCell>
                  <TableCell>Location</TableCell>
                  <TableCell>Goes to</TableCell>
                  <TableCell>Port</TableCell>
                  <TableCell>TLS</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {routes.map((r) => (
                  <TableRow key={r.id}>
                    <TableCell>{r.domain}</TableCell>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{r.location}</TableCell>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{r.target}</TableCell>
                    <TableCell>{r.port ?? '—'}</TableCell>
                    <TableCell>{r.tls ? <StatusChip label="TLS" tone="good" /> : <StatusChip label="Plain" />}</TableCell>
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

/** Each domain as the internet sees it: whether it answers, its certificate and its registration, beside the records. */
export function Domains({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const [opened, setOpened] = useState('');
  const cells = (d: ExpiryRow) => {
    const { live } = d;
    const c = live?.certificate;
    const registration = <div key="r">{daysText(d)}<Box component="div" sx={{ color: 'text.secondary', fontSize: '0.8125rem' }}>{d.expiresOn ?? live?.registryError}</Box></div>;
    if (!live) return [d.name, <Status key="s" value="waiting" />, '—', registration, '—', '—', '—', ''];
    const r = live.registration;
    return [
      d.name,
      live.status ? `Answers ${live.status}` : live.error,
      c ? <div key="c">{c.daysLeft} days left<Box component="div" sx={{ color: 'text.secondary', fontSize: '0.8125rem' }}>{c.issuer}</Box></div> : 'None seen',
      registration, live.registrar ?? '—',
      r ? <StatusChip key="l" label={r.transferProtected ? 'Locked' : 'Not locked'} tone={r.transferProtected ? 'good' : 'warn'} /> : '—',
      formatDateTime(live.checkedAt),
      r && <Button key="d" size="small" color="inherit" aria-label={`Registration of ${d.name}`} onClick={() => setOpened(d.id)}>Details</Button>,
    ];
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Every domain is looked up once a day: does it answer, how long is its certificate good, and when does its registration end." />
      <Loaded<Expiry> path={expiryPath(org.slug)} live={LIVE}>
        {({ domains }, reload) => (
          <Card
            title="Seen from the internet"
            action={<Button variant="outlined" color="inherit" disabled={busy || domains.length === 0} onClick={() => void act(() => checkDomains(org.slug).then(reload), 'Checked.')}>{busy ? 'Checking…' : 'Check now'}</Button>}
          >
            <Rows
              label="Seen from the internet" head={['Domain', 'Website', 'Certificate', 'Registration', 'Registrar', 'Transfer', 'Looked up', '']} empty="No domain yet. Add the first one below."
              rows={domains.map((d) => ({ key: d.id, cells: cells(d) }))}
            />
            <Registered row={domains.find((d) => d.id === opened)} onClose={() => setOpened('')} />
          </Card>
        )}
      </Loaded>
      <EmbeddedModule module="domains" title="All domains" />
    </Stack>
  );
}

/** What the registry says about one domain: who it belongs to and how safe it is from being moved away. */
function Registered({ row, onClose }: Readonly<{ row: ExpiryRow | undefined; onClose: () => void }>) {
  const live = row?.live;
  const r = live?.registration;
  const yes = (on: boolean) => <StatusChip label={on ? 'On' : 'Off'} tone={on ? 'good' : 'warn'} />;
  return (
    <DetailDrawer open={Boolean(r)} onClose={onClose} title={row?.name ?? ''} subtitle={live?.registrar ?? ''} width="md">
      {row && r && (
        <>
          {r.after && <Alert severity="warning" sx={{ mb: 2 }}>{r.after}</Alert>}
          {!r.transferProtected && <Alert severity="info" sx={{ mb: 2 }}>Nothing stops a move to another registrar. Turn on the transfer lock at the registrar.</Alert>}
          <PanelSection title="Registration">
            <KeyValues
              items={[
                ['Renew by', live!.registryEnds && `${live!.registryEnds} (${daysText(row)})`], ['Registered on', r.registeredOn], ['Last changed', r.changedOn],
                ['Lock of the registrar', yes(r.locked)], ['Protected from a transfer', yes(r.transferProtected)], ['Protected from deletion', yes(r.deleteProtected)],
                ['Owner hidden from the public', r.private === null ? 'The registry names nobody' : yes(r.private)], ['Signed (DNSSEC)', r.signed === null ? null : yes(r.signed)],
                ['Name servers', r.nameservers.join(', ')], ['State at the registry', r.states.join(', ')],
              ]}
            />
          </PanelSection>
          {r.contacts.map((c) => (
            <PanelSection key={c.role} title={`${c.role} contact`}>
              {c.name || c.company || c.email || c.phone || c.address
                ? <KeyValues items={[['Name', c.name], ['Company', c.company], ['Email', c.email], ['Phone', c.phone], ['Address', c.address]]} />
                : <Empty>Hidden from the public.</Empty>}
            </PanelSection>
          ))}
          {r.contacts.length === 0 && <PanelSection title="Contacts"><Empty>The registry does not name them. The registrar shows them after signing in there.</Empty></PanelSection>}
        </>
      )}
    </DetailDrawer>
  );
}

const LIVE = ['domains'];
const daysText = (r: ExpiryRow) =>
  r.daysLeft === null ? 'No date' : r.daysLeft < 0 ? `Expired ${-r.daysLeft} days ago` : r.daysLeft === 0 ? 'Expires today' : `${r.daysLeft} days left`;

function ExpiryTable({ rows, label }: Readonly<{ rows: ExpiryRow[]; label: string }>) {
  if (rows.length === 0) return <Empty>Nothing to track yet.</Empty>;
  return (
    <ScrollBox label={label}>
      <Table size="small" aria-label={label}>
        <TableHead>
          <TableRow>
            <TableCell>Name</TableCell>
            <TableCell>Expires on</TableCell>
            <TableCell>Left</TableCell>
            <TableCell>State</TableCell>
            <TableCell>Auto-renew</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {rows.map((r) => (
            <TableRow key={r.id}>
              <TableCell>{r.name}</TableCell>
              <TableCell>{r.expiresOn ?? '—'}</TableCell>
              <TableCell>{daysText(r)}</TableCell>
              <TableCell><Status value={r.level} /></TableCell>
              <TableCell>{r.renewWarning ? <StatusChip label="Off: renew by hand" tone="bad" /> : r.autoRenew ? 'On' : 'Off'}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/** Opens the hosts themselves: the dates and the issuer come from the certificate each one shows. */
function LiveCertificates({ reload }: Readonly<{ reload: () => void }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const [seen, setSeen] = useState<CertificateCheck | null>(null);
  const look = (find: boolean) => act(async () => {
    setSeen(await checkCertificates(org.slug, find));
    reload();
  }, 'Checked.');
  return (
    <Card title="Look at the hosts">
      <Stack spacing={1.5}>
        <span>Each host is opened once a day, and its certificate written down here. A wildcard is kept by hand.</span>
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void look(false)}>Check now</Button>
          <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void look(true)}>Find hosts from DNS</Button>
        </Stack>
        {seen && <Alert severity={seen.failed.length > 0 ? 'warning' : 'success'}>{seen.checked} hosts opened, {seen.changed} certificates changed, {seen.skipped} wildcards left as they are.</Alert>}
        {seen && seen.failed.length > 0 && <Rows label="Without a certificate" head={['Host', 'Why']} empty="" rows={seen.failed.map((f) => ({ key: f.host, cells: [f.host, f.why] }))} />}
      </Stack>
    </Card>
  );
}

/** Certificates and domain registrations by days left, then the certificate records themselves. */
export function Certificates({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const data = useApi<Expiry>(expiryPath(org.slug));
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const e = data.data!;
  const urgent = [...e.certificates, ...e.domains].filter((r) => r.level === 'expired' || r.level === 'critical').length;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Certificates need renewing inside 30 days and urgently inside 14; domains inside 90 and 30." />
      {urgent > 0 && <Alert severity="error">{urgent === 1 ? '1 certificate or domain needs' : `${urgent} certificates or domains need`} renewing now.</Alert>}
      <LiveCertificates reload={data.reload} />
      <Card title="Certificates"><ExpiryTable rows={e.certificates} label="Certificates" /></Card>
      <Card title="Domain registrations"><ExpiryTable rows={e.domains} label="Domains" /></Card>
      <EmbeddedModule module="ssl-certificates" />
    </Stack>
  );
}
