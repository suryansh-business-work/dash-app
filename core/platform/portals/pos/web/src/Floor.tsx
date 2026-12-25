/**
 * The floor plan: tables and rooms by area, where they stand (owners and admins drag them), their status, open orders,
 * calls from guests and each table's QR code that opens its order page.
 */
import {
  Card, FormDialog, FormNumber, FormSelect, FormText, moduleApi, notifySuccess, QrCode, request, rules, sectionPath, StatusChip, useApi, useChoices, usePolling,
  usePortal, useSchemaForm, y, type InferType,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState, type PointerEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import type { Floor, FloorTable } from './api.ts';
import { Line, Lines, Loaded, money, named, Page, Picker, send, Side, useDesk } from './common.tsx';
import { tone } from './food.ts';
import { Stickers } from './Stickers.tsx';

export const tableSchema = y.object({
  name: rules.text(60).required('Name the table.'),
  area: y.string().default(''),
  kind: y.string().required('Choose what it is.'),
  seats: y.number().typeError('Enter a number').integer('Use a whole number').min(0, 'Use 0 to 500').max(500, 'Use 0 to 500').required('Enter the seats.'),
});

const STATUSES = ['free', 'busy', 'reserved', 'cleaning'].map((s) => ({ value: s, label: s[0]!.toUpperCase() + s.slice(1) }));

function NewTable({ onClose, done }: Readonly<{ onClose: () => void; done: () => void }>) {
  const { org } = usePortal();
  const areas = useChoices('tables', 'area').options;
  const kinds = useChoices('tables', 'kind').options;
  const form = useSchemaForm(tableSchema, {
    defaultValues: { name: '', area: '', kind: 'table', seats: '4' },
    onSubmit: async (v: InferType<typeof tableSchema>) => {
      await request(moduleApi(org.slug, 'tables'), { method: 'POST', body: { values: { ...v, status: 'free', active: true, x: 5, y: 5 } } });
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="New table" submitLabel="Add" onClose={onClose}>
      <FormText name="name" label="Name" required hint="Like T1 or Garden 2" />
      <FormSelect name="area" label="Area" options={areas} />
      <FormSelect name="kind" label="It is a" options={kinds} required />
      <FormNumber name="seats" label="Seats" required />
    </FormDialog>
  );
}

function TablePanel({ table, done }: Readonly<{ table: FloorTable; done: () => void }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const navigate = useNavigate();
  const [qr, setQr] = useState<string>('');
  const status = async (to: string) => {
    await send('POST', desk.url(`tables/${table.id}/status`), { status: to });
    done();
  };
  const link = async (renew: boolean) => {
    const made = await send<{ url: string }>('POST', desk.url(`tables/${table.id}/qr`), { renew });
    setQr(made.url);
    if (renew) notifySuccess('A new QR is made; the old one no longer works.');
  };
  const answered = async (id: string) => {
    await send('POST', desk.url(`requests/${id}/done`));
    done();
  };
  return (
    <Card title={table.name}>
      <Stack spacing={1.5}>
        <Picker label="Status" value={table.status} options={STATUSES} onChange={(v) => void status(v)} />
        <Typography variant="body2">{table.seats} seats{table.due > 0 ? ` · ${money(table.due)} not billed` : ''}</Typography>
        {table.orders.map((o) => (
          <Button key={o.id} variant="outlined" onClick={() => void navigate(`${sectionPath(org.slug, 'orders')}/${o.id}`)}>{`${o.number} · ${o.status} · ${money(o.total)}`}</Button>
        ))}
        <Button onClick={() => void navigate(`${sectionPath(org.slug, 'orders')}?table=${table.id}`)}>Start an order here</Button>
        {table.calls.map((c) => <Line key={c.id} main={c.title} detail={c.note} end={<Button onClick={() => void answered(c.id)}>Done</Button>} />)}
        <Stack direction="row" spacing={1}>
          <Button onClick={() => void link(false)}>Show the QR</Button>
          {desk.boss && <Button color="warning" onClick={() => void link(true)}>Make a new QR</Button>}
        </Stack>
        {qr && (
          <Stack spacing={1} sx={{ alignItems: 'center' }}>
            <QrCode text={qr} size={220} label={`QR code of ${table.name}`} />
            <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{qr}</Typography>
            <Button onClick={() => window.print()}>Print</Button>
          </Stack>
        )}
      </Stack>
    </Card>
  );
}

const at = (n: number) => Math.min(95, Math.max(0, Math.round(n * 10) / 10));

function Plan({ floor, area, done }: Readonly<{ floor: Floor; area: string; done: () => void }>) {
  const desk = useDesk();
  const plan = useRef<HTMLDivElement>(null);
  const [chosen, setChosen] = useState('');
  const [drag, setDrag] = useState<{ id: string; x: number; y: number; moved: boolean } | null>(null);
  const tables = floor.tables.filter((t) => !area || t.area === area);
  const spot = (e: PointerEvent) => {
    const r = plan.current!.getBoundingClientRect();
    return { x: at(((e.clientX - r.left) / (r.width || 1)) * 100), y: at(((e.clientY - r.top) / (r.height || 1)) * 100) };
  };
  const move = (e: PointerEvent) => {
    if (drag) setDrag({ id: drag.id, ...spot(e), moved: true });
  };
  const drop = async (t: FloorTable) => {
    const was = drag;
    setDrag(null);
    if (!was?.moved) {
      setChosen(t.id);
      return;
    }
    await send('POST', desk.url(`tables/${t.id}/place`), { x: was.x, y: was.y });
    done();
  };
  const table = floor.tables.find((t) => t.id === chosen);
  return (
    <Side columns={table ? 2 : 1}>
      <Box ref={plan} aria-label="Floor plan" onPointerMove={move} sx={{ position: 'relative', height: 440, border: 1, borderColor: 'divider', borderRadius: 2, touchAction: 'none' }}>
        {tables.map((t) => {
          const here = drag?.id === t.id ? drag : t;
          return (
            <Button
              key={t.id} variant={t.id === chosen ? 'contained' : 'outlined'} aria-label={`${t.name} ${t.calls.length > 0 ? `${t.calls.length} calling` : t.status}`}
              onPointerDown={() => desk.boss && setDrag({ id: t.id, x: t.x, y: t.y, moved: false })}
              onPointerUp={() => void drop(t)}
              sx={{ position: 'absolute', left: `${here.x}%`, top: `${here.y}%`, flexDirection: 'column', minWidth: 72, borderRadius: t.kind === 'table' ? '50%' : 1 }}
            >
              <span>{t.name}</span>{' '}
              <StatusChip label={t.calls.length > 0 ? `${t.calls.length} calling` : t.status} tone={t.calls.length > 0 ? 'bad' : tone(t.status)} />
            </Button>
          );
        })}
      </Box>
      {table && <TablePanel key={table.id} table={table} done={done} />}
    </Side>
  );
}

export function FloorPage({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const [area, setArea] = useState('');
  const [adding, setAdding] = useState(false);
  const [printing, setPrinting] = useState(false);
  const floor = useApi<Floor>(desk.url('floor'));
  usePolling(floor.reload, { intervalMs: 20_000 });
  if (printing) return <Stickers onClose={() => setPrinting(false)} />;
  return (
    <Page title={title} description="Tap a table to see its orders, calls and QR. Owners and admins drag tables to where they stand.">
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Picker label="Area" value={area} options={[{ value: '', label: 'All areas' }, ...(floor.data?.areas ?? [])]} onChange={setArea} />
        {desk.boss && <Button onClick={() => setAdding(true)}>New table</Button>}
        <Button onClick={() => setPrinting(true)}>Print all QR codes</Button>
      </Stack>
      <Loaded state={floor}>
        {(f) => (
          <>
            <Plan floor={f} area={area} done={floor.reload} />
            <Lines title="Busy tables" empty="Every table is free.">
              {f.tables.filter((t) => t.status === 'busy').map((t) => (
                <Line key={t.id} main={t.name} detail={`${named(f.areas, t.area)} · ${t.orders.length} open · ${money(t.due)} not billed`} />
              ))}
            </Lines>
          </>
        )}
      </Loaded>
      {adding && <NewTable onClose={() => setAdding(false)} done={floor.reload} />}
    </Page>
  );
}
