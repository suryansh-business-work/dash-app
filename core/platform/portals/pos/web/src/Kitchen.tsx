/**
 * The kitchen screen: tickets of a station, oldest first, with how long each has waited; a bump moves a ticket on
 * (new, being made, ready, done) and a recall brings a ready or done one back. Staff open it here; a paired kitchen
 * display opens the same board at `/kitchen`.
 */
import { Card, StatusChip, useApi, usePolling, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Board as BoardData, Ticket } from './api.ts';
import { Line, Lines, Loaded, Page, Picker, send, useDesk } from './common.tsx';
import { since } from './food.ts';

const NEXT: Readonly<Record<string, string>> = { new: 'Start', preparing: 'Ready', ready: 'Done' };

/** How a waiting ticket looks: late ones (over 15 minutes) stand out. */
const late = (t: Ticket): Tone => (t.minutes >= 15 ? 'bad' : t.minutes >= 8 ? 'warn' : 'neutral');

/** The board itself, for the staff's page and the paired screen alike. */
export function Board({ board, act, station, choose }: Readonly<{
  board: BoardData; act: (ticket: string, what: 'bump' | 'recall') => Promise<void>; station: string; choose?: (s: string) => void;
}>) {
  return (
    <Stack spacing={2}>
      {choose && <Picker label="Station" value={station} options={[{ value: '', label: 'Every station' }, ...board.stations]} onChange={choose} />}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(240px, 1fr))' }}>
        {board.tickets.map((t) => (
          <Card key={t.id} title={`${t.number}${t.table ? ` · ${t.table}` : ''}`} action={<StatusChip label={since(t.minutes)} tone={late(t)} />}>
            <Stack spacing={1}>
              <Typography variant="caption">{t.status}{t.recalled ? ' · recalled' : ''}</Typography>
              {t.items.map((line) => <Typography key={line}>{line}</Typography>)}
              {t.note && <Typography color="warning.main">{`Note: ${t.note}`}</Typography>}
              <Button variant="contained" onClick={() => void act(t.id, 'bump')}>{NEXT[t.status]}</Button>
            </Stack>
          </Card>
        ))}
      </Box>
      {board.tickets.length === 0 && <Typography color="text.secondary">Nothing is waiting.</Typography>}
      <Lines title="Done lately" empty="Nothing is done yet.">
        {board.done.map((t) => <Line key={t.id} main={`${t.number}${t.table ? ` · ${t.table}` : ''}`} detail={t.items.join(', ')} end={<Button onClick={() => void act(t.id, 'recall')}>Recall</Button>} />)}
      </Lines>
    </Stack>
  );
}

export function Kitchen({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const [station, setStation] = useState(() => localStorage.getItem(`pos.station.${desk.slug}`) ?? '');
  const board = useApi<BoardData>(desk.url(`kitchen?station=${encodeURIComponent(station)}`));
  usePolling(board.reload, { intervalMs: 10_000 });
  const choose = (s: string) => { localStorage.setItem(`pos.station.${desk.slug}`, s); setStation(s); };
  const act = async (id: string, what: 'bump' | 'recall') => {
    await send('POST', desk.url(`tickets/${id}/${what}`));
    board.reload();
  };
  return (
    <Page title={title} description="Tickets come here when an order is sent. Bump a ticket when it is started, ready and picked up.">
      <Loaded state={board}>{(b) => <Board board={b} act={act} station={station} choose={choose} />}</Loaded>
    </Page>
  );
}
