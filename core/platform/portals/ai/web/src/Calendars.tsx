/** The calendars whose meetings the note taker joins: whose they are, how many meetings the next day has and what is wrong with one. */
import { Card, formatDateTime, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, Problem, useAct } from './common.tsx';
import { calendarsPath, readCalendars, type CalendarAccount, type Calendars as Read } from './notetakerApi.ts';

function lineOf(c: CalendarAccount): string {
  if (c.problem) return c.problem;
  const count = c.meetings === 1 ? '1 meeting' : `${c.meetings} meetings`;
  return `${count} in the next 24 hours, for ${c.owner}`;
}

export function Calendars() {
  const { org } = usePortal();
  const act = useAct();
  const [busy, setBusy] = useState(false);
  const { data, error, reload } = useApi<Read>(calendarsPath(org.slug));
  const read = async () => {
    setBusy(true);
    if (await act(() => readCalendars(org.slug), 'The calendars were read.')) reload();
    setBusy(false);
  };
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  return (
    <Card
      title="Connected calendars"
      action={(
        <Stack direction="row" spacing={1}>
          <Button size="small" onClick={() => void read()} disabled={busy}>Read them now</Button>
          <Button size="small" href={data.setup}>Connect a calendar</Button>
        </Stack>
      )}
    >
      <Stack spacing={1.5}>
        {data.error && <Alert severity="warning">{data.error}</Alert>}
        {data.accounts.length === 0 && !data.error && <Empty>No calendar is connected yet, or it has not been read. Each person connects their own Google Calendar in Integrations.</Empty>}
        <Stack component="ul" aria-label="Connected calendars" spacing={1.5} sx={{ listStyle: 'none', m: 0, p: 0 }}>
          {data.accounts.map((c) => (
            <Box component="li" key={c.id}>
              <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>
                {c.name} <StatusChip label={c.problem ? 'Needs attention' : 'Read'} tone={c.problem ? 'bad' : 'good'} />
              </Typography>
              <Typography variant="caption" color="text.secondary">{lineOf(c)}</Typography>
            </Box>
          ))}
        </Stack>
        {data.at && <Typography variant="caption" color="text.secondary">Last read {formatDateTime(data.at)}. They are read every five minutes.</Typography>}
      </Stack>
    </Card>
  );
}
