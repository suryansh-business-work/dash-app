/**
 * Sales → Deal forecast: what the open deals may bring (value times chance) by month, sentences about what stands
 * out, who wins the most, and a score for each open deal with what it is made of.
 */
import { Card, Empty, formatDate, formatMoney, Loading, Problem, SectionHeader, sectionPath, Stat, StatusChip, TrendChart, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { forecastPath, type Forecast, type Hint, type ScoredDeal } from './api.ts';

const money = (n: number) => formatMoney(n);
const tone = (score: number) => (score >= 60 ? 'good' : score >= 35 ? 'warn' : 'bad');
const TONES = { good: 'Good news', warn: 'Look at it', bad: 'Act now' };

function Deal({ deal }: Readonly<{ deal: ScoredDeal }>) {
  const { org } = usePortal();
  const [open, setOpen] = useState(false);
  const about = [deal.company, deal.stage, deal.owner, deal.expectedClose && `closes ${formatDate(deal.expectedClose)}`].filter(Boolean).join(' · ');
  return (
    <Box component="li" sx={{ py: 1, borderBottom: 1, borderColor: 'divider' }}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Box sx={{ flexGrow: 1, minWidth: 0 }}>
          <Link component={RouterLink} to={`${sectionPath(org.slug, 'deals')}/${deal.id}`} sx={{ overflowWrap: 'anywhere' }}>{deal.name}</Link>
          <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{about}</Typography>
          <Typography variant="body2">{money(deal.value)}, {Math.round(deal.chance)}% likely: {money(deal.weighted)}</Typography>
        </Box>
        <StatusChip label={`Score ${deal.score}`} tone={tone(deal.score)} />
        <Button size="small" color="inherit" aria-expanded={open} aria-label={`Why ${deal.score} for ${deal.name}`} onClick={() => setOpen(!open)}>Why</Button>
      </Stack>
      {open && (
        <Box component="ul" aria-label={`Reasons for ${deal.name}`} sx={{ m: 0, mt: 1, pl: 2.5 }}>
          {deal.reasons.map((r) => <Typography key={r.text} component="li" variant="body2">{r.text} ({r.points} of {r.of})</Typography>)}
        </Box>
      )}
    </Box>
  );
}

export function ForecastPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Forecast>(forecastPath(org.slug));
  const [only, setOnly] = useState<Hint | null>(null);
  const deals = data?.deals.filter((d) => !only || only.deals.includes(d.id)) ?? [];
  const dated = data?.months.filter((m) => m.month) ?? [];
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What your open deals may bring, and which of them need you now." />
      {!data && !error && <Loading />}
      {error && !data && <Problem error={error} retry={reload} />}
      {data && (
        <>
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))' }}>
            <Stat label="Expected income" value={money(data.totals.weighted)} hint="Value times the chance of winning" />
            <Stat label="Open deals" value={money(data.totals.value)} hint={`${data.totals.open} deals`} />
            <Stat label="Won" value={money(data.totals.won)} />
          </Box>
          {data.hints.length > 0 && (
            <Card title="What stands out">
              <Stack component="ul" spacing={1} aria-label="What stands out" sx={{ m: 0, p: 0, listStyle: 'none' }}>
                {data.hints.map((h) => (
                  <Stack key={h.text} component="li" direction="row" useFlexGap spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                    <StatusChip label={TONES[h.tone]} tone={h.tone} />
                    <Typography variant="body2">{h.text}{h.value ? ` (${money(h.value)})` : ''}</Typography>
                    {h.deals.length > 0 && <Button size="small" aria-pressed={only === h} onClick={() => setOnly(only === h ? null : h)}>{only === h ? 'Show all deals' : 'Show them'}</Button>}
                  </Stack>
                ))}
              </Stack>
            </Card>
          )}
          {dated.length > 0 && (
            <TrendChart
              title="Expected income by month" type="bar" axis="category" format="currency" labels={dated.map((m) => m.month)}
              series={[{ key: 'weighted', label: 'Expected', data: dated.map((m) => m.weighted) }, { key: 'value', label: 'If all are won', data: dated.map((m) => m.value) }]}
            />
          )}
          {data.owners.length > 0 && (
            <Card title="Owners">
              <Stack component="ul" spacing={0.5} aria-label="Owners" sx={{ m: 0, p: 0, listStyle: 'none' }}>
                {data.owners.map((o) => <Typography key={o.owner} component="li" variant="body2">{o.owner}: {money(o.won)} won in {o.deals} deals, {money(o.open)} open</Typography>)}
              </Stack>
            </Card>
          )}
          <Card title="Open deals by score">
            {deals.length === 0 ? <Empty>No open deals.</Empty> : <Box component="ul" aria-label="Open deals" sx={{ m: 0, p: 0, listStyle: 'none' }}>{deals.map((d) => <Deal key={d.id} deal={d} />)}</Box>}
          </Card>
        </>
      )}
    </Stack>
  );
}
