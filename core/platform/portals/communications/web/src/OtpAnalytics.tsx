/** OTP analytics: sign-in code traffic per day over a window (newest day first) and the window's totals. */
import { dates, Form, FormDate, FormSubmit, ScrollBox, SectionHeader, Stat, TrendChart, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import { useState } from 'react';
import { otpPath, type OtpAnalytics as Analytics, type OtpDay } from './api.ts';
import { count, Empty, Loading, Problem } from './common.tsx';
import { OTP_MAX_DAYS, otpWindowSchema } from './schemas.ts';

const COLUMNS: Array<[keyof OtpDay, string]> = [
  ['total', 'Requests'], ['verified', 'Verified'], ['failed', 'Failed'], ['expired', 'Expired'], ['retries', 'Retries'],
  ['sms', 'SMS'], ['whatsapp', 'WhatsApp'], ['email', 'Email'], ['voice', 'Voice'],
];

function Row({ day, label }: Readonly<{ day: OtpDay; label: string }>) {
  return (
    <TableRow>
      <TableCell sx={{ fontWeight: day.date === 'total' ? 700 : undefined }}>{label}</TableCell>
      {COLUMNS.map(([k]) => <TableCell key={k} align="right">{count(day[k] as number)}</TableCell>)}
    </TableRow>
  );
}

export function OtpAnalytics({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const today = dates.todayKey();
  const [range, setRange] = useState({ start: dates.addDays(today, -6), end: today });
  const form = useSchemaForm(otpWindowSchema(today), { defaultValues: range, onSubmit: setRange });
  const { data, error, loading, reload } = useApi<Analytics>(otpPath(org.slug, range.start, range.end, today));

  // The table shows the newest day first; the chart reads left to right.
  const days = [...(data?.days ?? [])].reverse();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={`Sign-in codes asked for each day, how they went out and how many were verified: up to ${OTP_MAX_DAYS} days at a time.`} />
      <Form form={form} spacing={0}>
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'flex-start' }}>
          <FormDate name="start" label="From" size="small" fullWidth={false} />
          <FormDate name="end" label="To" size="small" fullWidth={false} />
          <FormSubmit color="primary">Load</FormSubmit>
        </Stack>
      </Form>
      {error && <Problem error={error} retry={reload} />}
      {loading && !data && <Loading />}
      {data && (
        <>
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
            <Stat label="Requests" value={count(data.total.total)} />
            <Stat label="Verified" value={count(data.total.verified)} hint={data.verify_rate === null ? 'No requests' : `${data.verify_rate}% of requests`} />
            <Stat label="Failed or expired" value={count(data.total.failed + data.total.expired)} hint={`${count(data.total.retries)} sent again`} />
            <Stat label="SMS sent" value={count(data.total.sms)} hint={`WhatsApp ${count(data.total.whatsapp)} · Email ${count(data.total.email)} · Voice ${count(data.total.voice)}`} />
          </Box>
          {data.total.total > 0 && (
            <TrendChart
              title="Codes per day" labels={days.map((d) => d.date)}
              series={[{ key: 'total', label: 'Requests', data: days.map((d) => d.total) }, { key: 'verified', label: 'Verified', data: days.map((d) => d.verified) }, { key: 'lost', label: 'Failed or expired', data: days.map((d) => d.failed + d.expired) }]}
            />
          )}
          {data.total.total === 0 ? (
            <Empty>No code was asked for between {range.start} and {range.end}.</Empty>
          ) : (
            <ScrollBox label="OTP requests per day">
              <Table size="small" aria-label="OTP requests per day">
                <TableHead>
                  <TableRow>
                    <TableCell>Date</TableCell>
                    {COLUMNS.map(([k, l]) => <TableCell key={k} align="right">{l}</TableCell>)}
                  </TableRow>
                </TableHead>
                <TableBody>
                  {data.days.map((d) => <Row key={d.date} day={d} label={d.date} />)}
                  <Row day={data.total} label="Total" />
                </TableBody>
              </Table>
            </ScrollBox>
          )}
        </>
      )}
    </Stack>
  );
}
