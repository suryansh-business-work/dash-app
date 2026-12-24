/** How the pool is doing: health, status of each mailbox, the last week, a chart per day and the sending domains. */
import { Card, DayBars, StatusChip, Stat, useApi, usePortal, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { BucketBars, count, DaysPicker, Empty, Loading, Problem } from './common.tsx';
import { dashboardPath, STATUS, type Dashboard, type Domain, type Status } from './warmupApi.ts';

/** How good a percentage is: 90 and more is good, 70 and more is fair. */
export function toneOf(score: number | null): Tone {
  if (score === null) return 'neutral';
  if (score >= 90) return 'good';
  return score >= 70 ? 'warn' : 'bad';
}

export const percent = (n: number | null) => (n === null ? '—' : `${n}%`);

const LANDED: Array<[keyof Dashboard['week'], string]> = [
  ['inbox', 'In the inbox'], ['promotions', 'In Promotions'], ['otherTab', 'In another tab'], ['spam', 'In spam'], ['notFound', 'Never arrived'], ['waiting', 'Not looked for yet'],
];

export function DomainScore({ domain }: Readonly<{ domain: Domain }>) {
  return <StatusChip label={domain.score === null ? 'Not checked yet' : `${domain.score} / 100`} tone={domain.score === null ? 'neutral' : toneOf(domain.score)} />;
}

export function WarmupDashboard() {
  const { org } = usePortal();
  const [days, setDays] = useState(14);
  const { data, error, reload } = useApi<Dashboard>(dashboardPath(org.slug, days));
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const { mailboxes: pool, week, chart, domains } = data;
  const bars = chart.map((d) => ({
    key: d.date,
    text: `${d.date}: ${d.sent} sent, ${d.replies} answers, ${d.spam} in spam`,
    parts: [{ value: d.sent - d.spam, color: 'primary.main' }, { value: d.spam, color: 'error.main' }, { value: d.replies, color: 'success.main' }],
  }));
  return (
    <Stack spacing={2}>
      {pool.total === 0 && <Empty>No mailbox is in the pool yet. Add one under Mailboxes, set the plan, and switch it on.</Empty>}
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(5, 1fr)' }, gap: 1.5 }}>
        <Stat label="Average health" value={percent(pool.averageHealth)} hint="Share of the last 7 days of mail that reached an inbox" />
        <Stat label="Mailboxes" value={`${pool.enabled} / ${pool.total}`} hint={`Warming up, of the ${pool.most} the pool holds`} />
        <Stat label="Sent, 7 days" value={count(week.sent)} />
        <Stat label="Answered, 7 days" value={count(week.replies)} />
        <Stat label="Did not go, 7 days" value={count(week.failed + week.skipped)} hint={`${count(week.failed)} failed · ${count(week.skipped)} skipped`} />
      </Box>
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5 }}>
        <Card title="Mailboxes by status">
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            {(Object.keys(STATUS) as Status[]).map((s) => <StatusChip key={s} label={`${STATUS[s][0]}: ${pool.byStatus[s]}`} tone={pool.byStatus[s] ? STATUS[s][1] : 'neutral'} />)}
          </Stack>
        </Card>
        <Card title="Where the last 7 days of mail landed">
          <BucketBars label="Where mail landed" items={LANDED.map(([key, label]) => ({ key: label, count: week[key] }))} />
        </Card>
      </Box>
      <Card title="Each day" action={<DaysPicker value={days} options={[7, 14, 30]} onChange={setDays} />}>
        <DayBars label="Mail each day" bars={bars} />
        <Typography variant="caption" color="text.secondary">Blue went to a mailbox, red landed in spam, green are answers.</Typography>
      </Card>
      <Card title="Sending domains">
        {domains.length === 0 && <Empty>The domains of the mailboxes show here once there is a mailbox.</Empty>}
        <Stack spacing={1}>
          {domains.map((d) => (
            <Stack key={d.domain} direction="row" sx={{ justifyContent: 'space-between', gap: 1 }}>
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{d.domain}</Typography>
              <DomainScore domain={d} />
            </Stack>
          ))}
        </Stack>
      </Card>
    </Stack>
  );
}
