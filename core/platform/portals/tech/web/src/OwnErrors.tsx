/** What goes wrong inside dashapp's own portals, from the errors that Logs reports, for the platform team. */
import { Card, DayBars, formatDate, formatDateTime } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { ownErrorsPath, type OwnErrors as Report } from './api.ts';
import { Empty, Loaded, Rows } from './common.tsx';

const SPANS = [[1, 'Today'], [7, 'Last 7 days'], [30, 'Last 30 days']] as const;

export function OwnErrors({ org }: Readonly<{ org: string }>) {
  const [span, setSpan] = useState(7);
  return (
    <Card
      title="DashApp's own portals"
      action={
        <TextField select label="Days" value={span} onChange={(e) => setSpan(Number(e.target.value))} size="small" sx={{ minWidth: 150 }}>
          {SPANS.map(([n, label]) => <MenuItem key={n} value={n}>{label}</MenuItem>)}
        </TextField>
      }
    >
      <Loaded<Report> key={span} path={ownErrorsPath(org, span)}>
        {({ total, days, portals, top }) => (total === 0 ? <Empty>No portal reported an error in these days.</Empty> : (
          <Stack spacing={2}>
            <DayBars
              label="Errors per day" height={80}
              bars={days.map((d) => ({ key: d.day, text: `${formatDate(d.day)}: ${d.count === 1 ? '1 error' : `${d.count} errors`}`, parts: [{ value: d.count, color: 'error.light' }] }))}
            />
            <Rows
              label="By portal" head={['Portal', 'In the page', 'On the server']} empty="None."
              rows={portals.map((p) => ({ key: p.name, cells: [p.name, p.page, p.server] }))}
            />
            <Box>
              <Rows
                label="Most frequent" head={['Error', 'Portal', 'Version', 'Times', 'Last']} empty="None."
                rows={top.map((e) => ({
                  key: e.id,
                  cells: [
                    <div key="e">{e.name}: {e.message}<Typography variant="caption" color="text.secondary" component="div">{e.page}</Typography></div>,
                    `${e.portal}, ${e.side}`, e.release || '—', e.count, formatDateTime(e.last),
                  ],
                }))}
              />
              <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 1 }}>The Logs portal has every report with its stack.</Typography>
            </Box>
          </Stack>
        ))}
      </Loaded>
    </Card>
  );
}
