/** Coverage: what AI apps can do in each portal, and which tools or portals still fall short. For owners and admins. */
import { Card, Empty, formatDateTime, Loading, numberText, Problem, ScrollBox, SectionHeader, Stat, StatusChip, t, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { api, type CoveredPortal, type CoverageReport } from './api.ts';

function state(p: CoveredPortal) {
  if (!p.at) return <StatusChip label={t('Has not told its tools')} tone="bad" />;
  if (p.tools === 0) return <StatusChip label={t('Only the common tools')} tone="warn" />;
  if (p.unclear.length > 0) return <StatusChip label={t('{{count}} not explained', { count: p.unclear.length })} tone="warn" />;
  return <StatusChip label={t('Complete')} tone="good" />;
}

export function Coverage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<CoverageReport>(api(org.slug, 'coverage'));
  const portals = data?.portals ?? [];
  const sum = (of: (p: CoveredPortal) => number) => numberText(portals.reduce((n, p) => n + of(p), 0));
  const unclear = portals.flatMap((p) => p.unclear.map((u) => ({ ...u, place: p.name, key: `${p.id}.${u.tool}` })));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={t('What AI apps can do in each portal, next to the tools every portal has, and where something is missing.')}
        actions={<Button variant="outlined" color="inherit" onClick={reload}>{t('Look again')}</Button>} />
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : (
        <>
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
            <Stat label={t('Tools every portal has')} value={numberText(data.common)} />
            <Stat label={t('Tools of the portals')} value={sum((p) => p.tools)} />
            <Stat label={t('Portals with their own tools')} value={`${sum((p) => Math.min(p.tools, 1))} / ${numberText(portals.length)}`} />
            <Stat label={t('Switched off')} value={sum((p) => p.off)} />
          </Box>
          <Card title={t('Portals')}>
            <ScrollBox label={t('Portals')}>
              <Table size="small" aria-label={t('Portals')}>
                <TableHead>
                  <TableRow>
                    <TableCell>{t('Portal')}</TableCell><TableCell>{t('State')}</TableCell><TableCell align="right">{t('Read')}</TableCell><TableCell align="right">{t('Change')}</TableCell>
                    <TableCell align="right">{t('Ask first')}</TableCell><TableCell align="right">{t('Owners and admins only')}</TableCell><TableCell>{t('Told')}</TableCell>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {portals.map((p) => (
                    <TableRow key={p.id}>
                      <TableCell>{p.name}</TableCell>
                      <TableCell>{state(p)}</TableCell>
                      {[p.read, p.write, p.confirm, p.managers].map((n, i) => <TableCell key={i} align="right">{numberText(n)}</TableCell>)}
                      <TableCell sx={{ whiteSpace: 'nowrap' }}>{p.at ? formatDateTime(p.at) : t('Never')}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
          </Card>
          <Card title={t('Tools that do not explain themselves')}>
            {unclear.length === 0 ? <Empty>{t('Every tool says what it does and what it needs.')}</Empty> : (
              <Stack spacing={1}>
                <Typography variant="body2" color="text.secondary">{t('An AI app has to guess here, so it may use the tool wrongly. DashApp fixes these.')}</Typography>
                {unclear.map((u) => (
                  <Box key={u.key}>
                    <Typography variant="body2"><Box component="span" sx={{ fontFamily: 'monospace', overflowWrap: 'anywhere' }}>{u.tool}</Box> ({u.place})</Typography>
                    {!u.explained && <Typography variant="caption" color="text.secondary" component="div">{t('It does not say what it does.')}</Typography>}
                    {u.values.length > 0 && <Typography variant="caption" color="text.secondary" component="div">{t('Not explained: {{names}}', { names: u.values.join(', ') })}</Typography>}
                  </Box>
                ))}
              </Stack>
            )}
          </Card>
        </>
      )}
    </Stack>
  );
}
