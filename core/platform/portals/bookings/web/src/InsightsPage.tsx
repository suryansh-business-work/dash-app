/** How often the pages of events and services are opened, how many book, and how visits are rated. */
import { Card, Empty, ScrollBox, Stat, TrendChart, useApi } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Insights } from './api.ts';
import { Loaded, Page, ratings, Side, stars, useDesk } from './common.tsx';

const DAYS = [7, 30, 90, 365];
const COLUMNS = ['Page', 'Kind', 'Views', 'Bookings', 'Rating'];

function Pages({ items, onPick }: Readonly<{ items: Insights['items']; onPick: (id: string) => void }>) {
  return (
    <Card title="Page by page">
      {items.length === 0 ? <Empty>No page was opened or booked in these days.</Empty> : (
        <ScrollBox label="Page by page">
          <Table aria-label="Page by page">
            <TableHead><TableRow>{COLUMNS.map((c) => <TableCell key={c}>{c}</TableCell>)}</TableRow></TableHead>
            <TableBody>
              {items.map((i) => (
                <TableRow key={i.id}>
                  <TableCell sx={{ overflowWrap: 'anywhere' }}><Link component="button" onClick={() => onPick(i.id)}>{i.name || 'Deleted'}</Link></TableCell>
                  <TableCell>{i.kind === 'event' ? 'Event' : 'Service'}</TableCell>
                  <TableCell>{i.views}</TableCell>
                  <TableCell>{i.bookings}</TableCell>
                  <TableCell>{i.rating.count > 0 ? `${stars(i.rating)} (${i.rating.count})` : stars(i.rating)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

function Report({ d, onPick }: Readonly<{ d: Insights; onPick: (id: string) => void }>) {
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))' }}>
        <Stat label="Page views" value={d.total.views} />
        <Stat label="Bookings on the page and in the app" value={d.total.bookings} />
        <Stat label="Average rating" value={stars(d.rating)} hint={`${ratings(d.rating.count)}, of all time`} />
      </Box>
      <Card title="Day by day">
        <TrendChart title="Views and bookings" labels={d.days} series={[{ key: 'views', label: 'Views', data: d.views }, { key: 'bookings', label: 'Bookings', data: d.bookings }]} />
      </Card>
      <Pages items={d.items} onPick={onPick} />
      <Typography variant="body2" color="text.secondary">Only numbers are counted: nothing about the person, their device or their country is kept.</Typography>
    </Stack>
  );
}

export function InsightsPage({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk();
  const [days, setDays] = useState(30);
  const [item, setItem] = useState('');
  const all = useApi<Insights>(api('insights', { days }));
  const one = useApi<Insights>(item ? api('insights', { days, item }) : null);
  const pages = all.data?.items ?? [];
  return (
    <Page title={title} description="How often the pages of your events and services are opened, and how many people book.">
      <Stack spacing={2}>
        <Side>
          <TextField select label="Days" value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {DAYS.map((n) => <MenuItem key={n} value={n}>{`The last ${n} days`}</MenuItem>)}
          </TextField>
          <TextField select label="Event or service" value={pages.some((p) => p.id === item) ? item : ''} onChange={(e) => setItem(e.target.value)} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
            <MenuItem value="">All</MenuItem>
            {pages.map((p) => <MenuItem key={p.id} value={p.id}>{p.name || 'Deleted'}</MenuItem>)}
          </TextField>
        </Side>
        <Loaded state={item ? one : all}>{(d) => <Report d={d} onPick={setItem} />}</Loaded>
      </Stack>
    </Page>
  );
}
