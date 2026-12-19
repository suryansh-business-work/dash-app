/** Overview: how much AI apps are used, by whom, for what, and what fails. */
import { Card, Empty, formatMoney, Loading, numberText, Problem, ScrollBox, SectionHeader, sectionPath, Stat, t, TrendChart, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { api, portalName, type ConnectInfo, type ConnectionPage, type Named, type Usage } from './api.ts';
import { took } from './parts.tsx';

function Counts({ title, what, rows }: Readonly<{ title: string; what: string; rows: Named[] }>) {
  return (
    <Card title={title}>
      <ScrollBox label={title}>
        <Table size="small" aria-label={title}>
          <TableHead>
            <TableRow><TableCell>{what}</TableCell><TableCell align="right">{t('Calls')}</TableCell><TableCell align="right">{t('Failed')}</TableCell><TableCell align="right">{t('Took')}</TableCell></TableRow>
          </TableHead>
          <TableBody>
            {rows.map((r) => (
              <TableRow key={r.name}>
                <TableCell sx={{ overflowWrap: 'anywhere' }}>{r.name}</TableCell>
                <TableCell align="right">{numberText(r.calls)}</TableCell>
                <TableCell align="right">{numberText(r.failed)}</TableCell>
                <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>{took(r.ms)}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </ScrollBox>
    </Card>
  );
}

export function Overview({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [days, setDays] = useState(30);
  const usage = useApi<Usage>(api(org.slug, 'usage', { days }));
  const active = useApi<ConnectionPage>(api(org.slug, 'connections', { 'f.status': 'active', pageSize: 10 })).data;
  const connect = useApi<ConnectInfo>(api(org.slug, 'connect')).data;
  const u = usage.data;
  const name = (id: string) => portalName(connect?.portals, id);
  const problem = connect?.portals.length && connect.portals.every((p) => p.problem) ? connect.portals[0]!.problem : null;
  const go = (section: string) => ({ component: RouterLink, to: sectionPath(org.slug, section) });
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description={u?.all === false ? t('How your AI apps use the portals.') : t('How AI apps use the portals of {{org}}.', { org: org.name })}
        actions={(
          <>
            <ToggleButtonGroup size="small" exclusive value={days} onChange={(_, next: number | null) => next && setDays(next)} aria-label={t('Days')}>
              {[7, 30, 90].map((d) => <ToggleButton key={d} value={d}>{t('{{days}} days', { days: d })}</ToggleButton>)}
            </ToggleButtonGroup>
            <Button variant="contained" color="inherit" {...go('connect')}>{t('Connect an AI app')}</Button>
          </>
        )}
      />
      {problem && <Alert severity="info">{problem}</Alert>}
      {usage.loading && !u && <Loading />}
      {usage.error && <Problem error={usage.error} retry={usage.reload} />}
      {u && (
        <>
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
            <Stat label={t('Calls')} value={numberText(u.total.calls)} />
            <Stat label={t('Failed')} value={numberText(u.total.failed)} hint={u.total.calls ? t('{{percent}}% of the calls', { percent: Math.round((u.total.failed / u.total.calls) * 100) }) : undefined} />
            <Stat label={t('A call takes')} value={took(u.total.ms)} />
            {u.all && <Stat label={t('People')} value={numberText(u.total.people)} />}
            {u.total.cost !== null && u.total.measured > 0 && (
              <Stat
                label={t('Cost of the AI tokens')} value={u.total.cost > 0 && u.total.cost < 0.01 ? t('Under {{amount}}', { amount: formatMoney(0.01, u.currency) }) : formatMoney(u.total.cost, u.currency)}
                hint={t('An estimate: about {{read}} tokens read and {{written}} written', { read: numberText(u.total.read), written: numberText(u.total.written) })}
              />
            )}
            <Stat label={t('Working connections')} value={active ? numberText(active.total) : '—'} />
          </Box>
          {u.total.calls === 0 ? (
            <Empty>{t('No AI app has used a portal in this time.')} <Link {...go('connect')}>{t('Connect one')}</Link></Empty>
          ) : (
            <>
              <TrendChart
                title={t('Calls per day')} labels={u.perDay.map((d) => d.day)}
                series={[{ key: 'worked', label: t('Worked'), data: u.perDay.map((d) => d.calls - d.failed) }, { key: 'failed', label: t('Failed'), data: u.perDay.map((d) => d.failed) }]}
              />
              <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' } }}>
                <Counts title={t('Most used tools')} what={t('Tool')} rows={u.tools.map((r) => ({ ...r, name: `${r.name} (${name(r.portal)})` }))} />
                <Counts title={t('AI apps')} what={t('AI app')} rows={u.clients} />
                <Counts title={t('Portals')} what={t('Portal')} rows={u.portals.map((r) => ({ ...r, name: name(r.name) }))} />
                {u.all && <Counts title={t('People')} what={t('Person')} rows={u.people} />}
              </Box>
              <Box><Link {...go('calls')}>{t('See every call')}</Link></Box>
            </>
          )}
        </>
      )}
    </Stack>
  );
}
