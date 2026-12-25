/** The numbers of a partner's bookings: coming, done and called off, month by month, and the next ones. Never who booked. */
import { Card, dates, formatDateTime, Stat, StatusChip, t, tn, TrendChart } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Bookings } from './api.ts';

export function BookingsCard({ all }: Readonly<{ all: Bookings }>) {
  const { months, done, cancelled } = all.trend;
  return (
    <Card title={t('Your bookings')}>
      <Stack spacing={2}>
        <Typography variant="body2" color="text.secondary">{t('The last 12 months, and what is still to come.')}</Typography>
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
          <Stat label={t('Coming')} value={all.coming} />
          <Stat label={t('Done')} value={all.done} hint={tn(all.guests, '{{count}} guest', '{{count}} guests')} />
          <Stat label={t('Called off')} value={all.cancelled} />
          <Stat label={t('Did not come')} value={all.missed} />
        </Box>
        <TrendChart
          title={t('Your bookings, month by month')} type="bar" labels={months.map((m) => dates.formatMonth(m.slice(0, 7)))}
          series={[{ key: 'done', label: t('Done'), data: done }, { key: 'cancelled', label: t('Called off'), data: cancelled }]}
        />
        {all.next.length > 0 && (
          <>
            <Typography variant="h3">{t('Next')}</Typography>
            <Stack component="ul" aria-label={t('Next bookings')} spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
              {all.next.map((b, i) => (
                <Stack component="li" key={`${b.at}-${i}`} direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
                  <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{b.what}</Typography>
                  <Typography variant="body2" color="text.secondary">{formatDateTime(b.at)} · {tn(b.guests, '{{count}} guest', '{{count}} guests')}</Typography>
                  {b.status === 'pending' && <StatusChip label={t('Not confirmed yet')} tone="warn" />}
                </Stack>
              ))}
            </Stack>
          </>
        )}
      </Stack>
    </Card>
  );
}
