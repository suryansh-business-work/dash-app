import { Card, ScrollBox, SectionHeader, Stat, usePolling, usePortal, useApi } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type LiveAnswer } from './api.ts';
import { describeEvent, originLabel, personLabel, when } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { CountList, grid, halves, Loaded, Truncated } from './Shared.tsx';

const REFRESH_MS = 10_000;
const NOBODY = 'Nobody is here right now.';

/** "29 min ago" to "Now": the chart's half hour. */
const minutes = (count: number) => Array.from({ length: count }, (_, i) => (i === count - 1 ? 'Now' : `${count - 1 - i} min ago`));

/** Live: who is on the website and in the apps this minute, refreshed by itself. */
export function Live({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [running, setRunning] = useState(true);
  const state = useApi<LiveAnswer>(analyticsApi(org.slug, 'live'));
  usePolling(state.reload, { intervalMs: REFRESH_MS, enabled: running });
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="People active in the last 5 minutes. Refreshes every 10 seconds."
        actions={<Button variant="outlined" color="inherit" onClick={() => setRunning(!running)}>{running ? 'Pause' : 'Resume'}</Button>}
      />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            <Truncated truncated={d.truncated} />
            <Box sx={grid}>
              <Stat label="Active now" value={d.activeNow.toLocaleString()} />
              <Stat label="Signed in" value={d.signedIn.toLocaleString()} />
              <Stat label="Open visits" value={d.sessions.toLocaleString()} />
            </Box>
            <PageChart title="People per minute" description="The last half hour" type="bar" axis="category" labels={minutes(d.perMinute.length)} series={[{ key: 'people', label: 'People', data: d.perMinute }]} />
            <Box sx={halves}>
              <CountList title="Pages open now" counts={d.screens} empty={NOBODY} />
              <CountList title="Where they came from" counts={d.channels} empty={NOBODY} label={(k) => originLabel('channel', k)} />
              <CountList title="Countries" counts={d.countries} empty={NOBODY} label={(k) => originLabel('country', k)} />
              <CountList title="Devices" counts={d.devices} empty={NOBODY} label={(k) => originLabel('device', k)} />
            </Box>
            <Card title="Latest activity">
              {d.feed.length === 0 ? (
                <Typography variant="body2" color="text.secondary">Nothing happened in the last half hour.</Typography>
              ) : (
                <ScrollBox label="Latest activity">
                  <Table size="small" aria-label="Latest activity">
                    <TableBody>
                      {d.feed.map((e, i) => (
                        <TableRow key={`${e.at}-${i}`}>
                          <TableCell sx={{ whiteSpace: 'nowrap' }}>{when(e.at)}</TableCell>
                          <TableCell>{personLabel(e.actor)}</TableCell>
                          <TableCell>{describeEvent(e)}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </ScrollBox>
              )}
            </Card>
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
