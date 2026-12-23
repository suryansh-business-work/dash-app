/** The lead page's Bookings tab: the meetings and appointments booked with the lead's email addresses, latest first, with the result written after each. */
import { Card, Empty, formatDateTime, Loading, Problem, Stat, StatusChip, useApi, usePortal, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { visitsPath, type Visit } from './api.ts';

const STATUS: Record<string, Tone> = { confirmed: 'good', pending: 'info', completed: 'good', cancelled: 'bad' };
const RESULT: Record<string, Tone> = { approved: 'good', denied: 'bad' };

const words = (s: string) => s.charAt(0).toUpperCase() + s.slice(1).replace(/-/g, ' ');

function Booking({ v }: Readonly<{ v: Visit }>) {
  return (
    <Card title={v.what || 'Booking'} action={<StatusChip label={words(v.status)} tone={STATUS[v.status] ?? 'neutral'} />}>
      <Stack spacing={0.75}>
        <Typography variant="body2">{v.startsAt ? formatDateTime(v.startsAt) : 'No time'} · {v.guests === 1 ? '1 person' : `${v.guests} people`} · {v.number}</Typography>
        {v.result && (
          <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <StatusChip label={`Result: ${words(v.result)}`} tone={RESULT[v.result] ?? 'neutral'} />
            {v.decidedBy && <Typography variant="caption" color="text.secondary">By {v.decidedBy}</Typography>}
            {v.resultNote && <Typography variant="body2">{v.resultNote}</Typography>}
          </Stack>
        )}
      </Stack>
    </Card>
  );
}

export function BookingsTab({ leadId }: Readonly<{ leadId: string }>) {
  const { org } = usePortal();
  const data = useApi<{ items: Visit[]; total: number; upcoming: number }>(visitsPath(org.slug, leadId));
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const d = data.data!;
  if (d.items.length === 0) return <Empty>No bookings yet. Meetings booked with this lead&apos;s email address show here.</Empty>;
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(3, 1fr)' }, gap: 1.5 }}>
        <Stat label="Bookings" value={d.total} />
        <Stat label="Still to come" value={d.upcoming} />
      </Box>
      {d.items.map((v) => <Booking key={v.id} v={v} />)}
    </Stack>
  );
}
