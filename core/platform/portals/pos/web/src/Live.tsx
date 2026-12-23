/** The live desk: busy tables, today's bills and takings by hour, orders waiting in the kitchen and guests calling. */
import { Stat, StatusChip, useApi, usePolling } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import type { Live as LiveData } from './api.ts';
import { Line, Lines, Loaded, money, Page, useDesk } from './common.tsx';
import { since } from './food.ts';

function Desk({ live }: Readonly<{ live: LiveData }>) {
  const o = live.orders;
  return (
    <>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(5, 1fr)' } }}>
        <Stat label="Busy tables" value={`${live.tables.busy.length} of ${live.tables.count}`} />
        <Stat label="Bills today" value={String(live.sales.bills)} />
        <Stat label="Takings today" value={money(live.sales.takings)} />
        <Stat label="In the kitchen" value={String(live.kitchen.length)} />
        <Stat label="Open orders" value={String(o.open)} hint={`${o.orders} today`} />
      </Box>
      <Lines title="Guests calling" empty="Nobody is calling.">
        {live.calls.map((c) => <Line key={c.id} main={`${c.table} · ${c.title}`} detail={c.note} end={<StatusChip label={c.kind} tone="bad" />} />)}
      </Lines>
      <Lines title="Waiting in the kitchen" empty="The kitchen is clear.">
        {live.kitchen.map((t) => <Line key={t.id} main={`${t.number}${t.table ? ` · ${t.table}` : ''}`} detail={t.items.join(', ')} end={<StatusChip label={since(t.minutes)} tone={t.minutes >= 15 ? 'bad' : 'neutral'} />} />)}
      </Lines>
      <Lines title="Busy tables" empty="Every table is free.">
        {live.tables.busy.map((t) => <Line key={t.id} main={t.name} detail={`${t.orders.length} open · ${money(t.due)} not billed`} />)}
      </Lines>
      <Lines title="Takings by hour" empty="Nothing is sold yet today.">
        {live.sales.byHour.map((h) => <Line key={h.hour} main={`${String(h.hour).padStart(2, '0')}:00`} end={money(h.takings)} />)}
      </Lines>
    </>
  );
}

export function Live({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const live = useApi<LiveData>(desk.url('live'));
  usePolling(live.reload, { intervalMs: 15_000 });
  return (
    <Page title={title} description="What is going on now. It refreshes by itself.">
      <Loaded state={live}>{(l) => <Desk live={l} />}</Loaded>
    </Page>
  );
}
