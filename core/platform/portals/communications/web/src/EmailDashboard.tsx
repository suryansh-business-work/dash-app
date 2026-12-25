/** Email dashboard: delivery across every email the organization tried to send, including the attempts that never left. */
import { Card, formatDateTime, ScrollBox, SectionHeader, Stat, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import { useState } from 'react';
import { checkSendingDomain, dashboardPath, type EmailDashboard as Dashboard, sendingDomainsPath } from './api.ts';
import { AlertsCard } from './Traffic.tsx';
import type { Domains } from './warmupApi.ts';
import { DomainCard } from './WarmupDomains.tsx';
import { BucketBars, count, DaysPicker, Empty, Loading, Problem } from './common.tsx';

/** A message sent without a template is raw HTML from code or a person. */
export const templateName = (slug: string) => (slug ? slug : 'Raw HTML send');

/** The domains email goes out from, each checked once a day. The numbers above stand without them. */
function SendingDomains({ org }: Readonly<{ org: string }>) {
  const { data, error, reload } = useApi<Domains>(sendingDomainsPath(org));
  return (
    <Box component="section" aria-label="Sending domains" sx={{ display: 'grid', gap: 1.5 }}>
      <SectionHeader level={2} title="Sending domains" description="The domains your email connections send from, scored out of 100 once a day. Owners and admins get an email when a score goes down." />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data?.items.length === 0 && <Empty>No email connection sends from a domain of your own.</Empty>}
      {data && data.items.length > 0 && (
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5 }}>
          {data.items.map((d) => <DomainCard key={d.domain} domain={d} check={(name) => checkSendingDomain(org, name)} onDone={reload} />)}
        </Box>
      )}
    </Box>
  );
}

export function EmailDashboard({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [days, setDays] = useState(7);
  const { data, error, loading, reload } = useApi<Dashboard>(dashboardPath(org.slug, days));

  return (
    <Box sx={{ display: 'grid', gap: 2 }}>
      <SectionHeader
        title={title}
        description="Delivery across every email the organization tried to send, including the attempts that never left."
        actions={<DaysPicker value={days} options={[1, 7, 30]} onChange={setDays} />}
      />
      {error && <Problem error={error} retry={reload} />}
      {loading && !data && <Loading />}
      {data && (
        <>
          <AlertsCard items={data.alerts} />
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(5, 1fr)' }, gap: 1.5 }}>
            <Stat label="Attempts (log rows)" value={count(data.attempts)} hint="Sent, skipped and failed; still queued is not an attempt yet" />
            <Stat label="Recipients addressed" value={count(data.recipients)} />
            <Stat label="Sent" value={count(data.sent)} />
            <Stat label="Skipped" value={count(data.skipped)} hint="Not sent on purpose: an opt-out or a switched-off template" />
            <Stat label="Failed" value={count(data.failed)} hint={data.partially_refused ? `${count(data.partially_refused)} partly refused` : undefined} />
          </Box>
          {data.attempts === 0 && <Empty>No email was attempted in the last {data.range_days === 1 ? 'day' : `${data.range_days} days`}.</Empty>}
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5 }}>
            <Card title="Why nothing went out">
              {data.not_delivered_reasons.length ? <BucketBars items={data.not_delivered_reasons} label="Why nothing went out" /> : <Empty>Everything attempted went out.</Empty>}
            </Card>
            <Card title="Templates that did not deliver">
              {data.not_delivered_templates.length ? (
                <BucketBars items={data.not_delivered_templates} label="Templates that did not deliver" name={templateName} />
              ) : (
                <Empty>Every template delivered.</Empty>
              )}
            </Card>
          </Box>
          <Card title="Addresses failing again and again">
            {data.repeat_failures.length ? (
              <ScrollBox label="Repeat failures">
                <Table size="small" aria-label="Repeat failures">
                  <TableHead>
                    <TableRow>
                      <TableCell>Address</TableCell>
                      <TableCell align="right">Failures</TableCell>
                      <TableCell>Last reason</TableCell>
                      <TableCell>Last failed</TableCell>
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {data.repeat_failures.map((f) => (
                      <TableRow key={f.address}>
                        <TableCell sx={{ overflowWrap: 'anywhere' }}>{f.address}</TableCell>
                        <TableCell align="right">{count(f.failures)}</TableCell>
                        <TableCell>{f.last_reason || '—'}</TableCell>
                        <TableCell>{f.last_failed_at ? formatDateTime(f.last_failed_at) : '—'}</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            ) : (
              <Empty>No address failed more than once.</Empty>
            )}
          </Card>
        </>
      )}
      <SendingDomains org={org.slug} />
    </Box>
  );
}
