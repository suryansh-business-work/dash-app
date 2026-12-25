/** Tables: who sits where, what guests ask for, and the QR code of each to print. */
import { act, Card, clock, Empty, formatMoney, Loaded, Page, Picker, QrCode, send, StatusChip, useApi, useChoices, useConfirm, usePolling } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Floor as FloorPage, FloorTable } from './api.ts';
import { Choice, useBranch } from './common.tsx';

const grid = { display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(240px, 1fr))' };

type Set = (table: FloorTable, set: string, done: string) => Promise<void>;

function One({ t, set, onOrder }: Readonly<{ t: FloorTable; set: Set; onOrder: (to: string) => void }>) {
  const { label } = useChoices('tables', 'call');
  return (
    <Card title={t.name} action={<Choice module="tables" value={t.status} />}>
      <Stack spacing={1}>
        <Typography variant="body2" color="text.secondary">{t.seats} seats</Typography>
        {t.call && (
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            <StatusChip label={`${label(t.call)} since ${clock(t.calledAt)}`} tone="bad" /><Button size="small" onClick={() => void set(t, 'answered', 'Answered.')}>Done</Button>
          </Stack>
        )}
        {t.orders.map((o) => <Button key={o.id} color="inherit" variant="outlined" onClick={() => onOrder(`/${o.id}`)}>{o.number}, {formatMoney(o.total)}</Button>)}
        {t.next && <Typography variant="body2">{t.next.name} at {clock(t.next.startsAt)}, {t.next.guests} guests</Typography>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <Button size="small" variant="contained" onClick={() => onOrder(`/new?branch=${t.branch}&table=${t.id}`)}>New order</Button>
          {t.status !== 'free' && t.orders.length === 0 && <Button size="small" color="inherit" onClick={() => void set(t, 'free', 'The table is free.')}>It is free</Button>}
        </Stack>
      </Stack>
    </Card>
  );
}

/** The QR codes on paper: each opens the menu for its table. */
function Codes({ tables, org, renew }: Readonly<{ tables: FloorTable[]; org: string; renew: ((t: FloorTable) => void) | null }>) {
  return (
    <Box sx={{ ...grid, gridTemplateColumns: 'repeat(auto-fill, minmax(200px, 1fr))' }}>
      {tables.map((t) => {
        const link = `${window.location.origin}/t/${org}/${t.code}`;
        return (
          <Stack key={t.id} role="group" aria-label={t.name} spacing={1} sx={{ alignItems: 'center', textAlign: 'center', p: 2, border: 1, borderColor: 'divider', borderRadius: 1, breakInside: 'avoid' }}>
            <Typography variant="h5" component="h2">{t.name}</Typography><QrCode text={link} size={160} label={`QR code of ${t.name}`} /><Typography>Scan to see the menu and order</Typography>
            {renew && <Button size="small" color="inherit" onClick={() => renew(t)} sx={{ '@media print': { display: 'none' } }}>New code</Button>}
          </Stack>
        );
      })}
    </Box>
  );
}

export function Floor({ title }: Readonly<{ title: string }>) {
  const { api, boss, branch, go, open, org, parts, picker, query } = useBranch('floor');
  const areas = useChoices('tables', 'area').options;
  const confirm = useConfirm();
  const area = query.get('area') ?? '';
  const state = useApi<FloorPage>(api('floor', { branch }));
  usePolling(state.reload, { intervalMs: 10_000 });
  const set: Set = async (t, to, done) => { if (await act(() => send('POST', api(`tables/${t.id}`), { set: to }), done)) state.reload(); };
  const renew = async (t: FloorTable) => {
    if (await confirm({ title: `Make a new code for ${t.name}?`, message: 'The printed one stops working.', confirmLabel: 'Make it', destructive: true })) await set(t, 'renew', 'Print the new code.');
  };
  const codes = parts[0] === 'codes';
  const here = branch && `?branch=${branch}`;
  const where = (a: string) => `?${new URLSearchParams(Object.entries({ branch, area: a }).filter(([, v]) => v)).toString()}`;
  return (
    <Page
      title={codes ? 'QR codes' : title} description={codes ? 'Print them and put one on each table.' : 'What guests ask for shows here by itself.'}
      actions={codes
        ? <><Button color="inherit" onClick={() => go(here)}>Back to the tables</Button><Button variant="contained" onClick={() => window.print()}>Print</Button></>
        : <>{picker}<Picker label="Area" value={area} none="Every area" options={areas} onChange={(a) => go(where(a))} /><Button variant="outlined" color="inherit" onClick={() => go(`/codes${here}`)}>QR codes</Button></>}
    >
      <Loaded state={state}>
        {({ tables }) => {
          if (tables.length === 0) return <Empty>No tables yet. Add them under Tables in the records.</Empty>;
          if (codes) return <Codes tables={tables} org={org} renew={boss ? (t) => void renew(t) : null} />;
          return <Box sx={grid}>{tables.filter((t) => !area || t.area === area).map((t) => <One key={t.id} t={t} set={set} onOrder={(to) => open('orders', to)} />)}</Box>;
        }}
      </Loaded>
    </Page>
  );
}
