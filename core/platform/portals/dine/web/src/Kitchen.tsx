/** The kitchen screen: the tickets of a station, the oldest first. A tap moves one on: being made, ready, handed over. */
import { act, Card, Empty, Loaded, Page, Picker, send, StatusChip, useApi, useChoices, usePolling, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Tickets } from './api.ts';
import { Choice, useBranch } from './common.tsx';

const NEXT: Readonly<Record<string, string>> = { new: 'Start', preparing: 'It is ready', ready: 'Handed over' };

/** Minutes since a moment. */
export const waited = (iso: string, now = Date.now()): number => Math.max(0, Math.floor((now - new Date(iso).getTime()) / 60_000));
/** Tickets that wait long stand out. */
export function hurry(minutes: number): Tone {
  if (minutes >= 20) return 'bad';
  return minutes >= 10 ? 'warn' : 'neutral';
}

export function Kitchen({ title }: Readonly<{ title: string }>) {
  const { api, branch, go, picker, query } = useBranch('kitchen');
  const stations = useChoices('tickets', 'station').options;
  const station = query.get('station') ?? '';
  const state = useApi<Tickets>(api('kitchen', { branch, station }));
  usePolling(state.reload, { intervalMs: 5000 });
  const work = async (id: string, what: 'bump' | 'recall') => { if (await act(() => send('POST', api(`tickets/${id}/${what}`)), 'Saved.')) state.reload(); };
  const show = (s: string) => go(`?${new URLSearchParams(Object.entries({ branch, station: s }).filter(([, v]) => v)).toString()}`);
  return (
    <Page title={title} description="Leave this open on a screen in the kitchen." actions={<>{picker}<Picker label="Station" value={station} none="Every station" options={stations} onChange={show} /></>}>
      <Loaded state={state}>
        {({ tickets }) => (tickets.length === 0 ? <Empty>Nothing to make.</Empty> : (
          <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(260px, 1fr))' }}>
            {tickets.map(({ id, values: v }) => {
              const minutes = waited(String(v.sentAt));
              return (
                <Card key={id} title={`${String(v.number)} ${String(v.place)}`} action={<StatusChip label={`${minutes} min`} tone={hurry(minutes)} />}>
                  <Stack spacing={1}>
                    <Stack direction="row" spacing={1}><Choice module="tickets" value={v.status} />{v.recalled ? <StatusChip label="Make it again" tone="bad" /> : null}</Stack>
                    <Typography sx={{ whiteSpace: 'pre-line', fontSize: '1.125rem' }}>{String(v.items)}</Typography>
                    {v.note ? <Typography variant="body2">{String(v.note)}</Typography> : null}
                    <Stack direction="row" spacing={1}>
                      <Button variant="contained" onClick={() => void work(id, 'bump')}>{NEXT[String(v.status)]}</Button>
                      {v.status === 'ready' && <Button color="inherit" onClick={() => void work(id, 'recall')}>Not right yet</Button>}
                    </Stack>
                  </Stack>
                </Card>
              );
            })}
          </Box>
        ))}
      </Loaded>
    </Page>
  );
}
