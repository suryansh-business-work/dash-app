/** The Warehouses section: where products lie and couriers fetch them, which one is the main one, and whether the courier knows it. */
import { FormDialog, FormSwitch, FormText, Loading, notifySuccess, Problem, request, rules, SectionHeader, StatusChip, useApi, useConfirm, usePolling, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { NO_ADDRESS } from '../api.ts';
import { act, AddressText, FormAddress, Row, useShop } from '../common.tsx';
import { COURIER_LABELS, toneOf } from '../labels.ts';
import type { Warehouse, Warehouses } from './warehouses.tsx';

const FILL = 'Fill this in.';
const schema = y.object({
  name: rules.text(60).required('Name the warehouse.'), pickup: rules.text(60), email: rules.email(), main: y.boolean().defined(),
  address: y.object({
    name: rules.text().required('Say who hands the parcels over.'), line1: rules.text().required(FILL), line2: rules.text(), city: rules.text().required(FILL), region: rules.text().required(FILL), country: rules.text().required(FILL),
    phone: rules.text().test('digits', 'Use a phone number with at least 10 digits.', (value) => value.replace(/\D/g, '').length >= 10),
    postalCode: rules.text().test('length', 'Use 3 to 10 characters.', (value) => value.length >= 3 && value.length <= 10),
  }),
});

function WarehouseDialog({ start, first, onSaved, onClose }: Readonly<{ start?: Warehouse; first: boolean; onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const form = useSchemaForm(schema, {
    defaultValues: { name: start?.name ?? '', pickup: start?.pickup ?? '', email: start?.email ?? '', main: start?.main ?? first, address: { ...NO_ADDRESS, ...start?.address } },
    onSubmit: async (body) => {
      await request<Warehouse>(`${api}/warehouses${start ? `/${start.id}` : ''}`, { method: start ? 'PUT' : 'POST', body });
      notifySuccess(start ? 'The warehouse was changed.' : 'The warehouse was added.');
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title={start ? `Change ${start.name}` : 'Add a warehouse'} submitLabel="Save" form={form} onClose={onClose}>
      <FormText name="name" label="Name of the warehouse" size="small" required />
      <FormAddress name="address" group="Address" />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="pickup" label="What the courier calls it" size="small" hint="Left empty, the same name." />
          <FormText name="email" label="Email" size="small" hint="The courier writes there." />
          <FormSwitch name="main" label="The main warehouse" hint="Products that name no warehouse lie here. To change it, make another one the main one." disabled={first || start?.main} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

const many = (n: number) => `${n} ${n === 1 ? 'product lies' : 'products lie'} here`;

function Place({ of: w, onEdit, onChanged }: Readonly<{ of: Warehouse; onEdit: () => void; onChanged: () => void }>) {
  const { api, manager } = useShop();
  const confirm = useConfirm();
  const at = `${api}/warehouses/${w.id}`;
  const send = (path: string, method: 'DELETE' | 'POST', done: string) => act(() => request(`${at}${path}`, { method }), done).then((worked) => worked && onChanged());
  const remove = async () => {
    if (await confirm({ title: `Delete ${w.name}?`, message: 'Only a warehouse that no product and no open order uses can go. The courier keeps the address.', confirmLabel: 'Delete', destructive: true })) await send('', 'DELETE', 'The warehouse was deleted.');
  };
  return (
    <Paper component="li" variant="outlined" aria-label={w.name} sx={{ p: 2, display: 'flex', flexDirection: 'column', gap: 1 }}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="subtitle1" component="h3" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{w.name}</Typography>
        {w.main && <StatusChip label="Main" tone="info" />}
        {w.waiting ? <StatusChip label="Asking the courier" tone="warn" /> : <StatusChip label={COURIER_LABELS[w.courier] ?? w.courier} tone={toneOf(w.courier)} />}
      </Stack>
      <AddressText value={w.address} />
      <Typography variant="body2" color="text.secondary">{[many(w.products), w.pickup !== w.name && `The courier calls it ${w.pickup}`].filter(Boolean).join(' · ')}</Typography>
      {w.note && !w.waiting && <Typography variant="body2" color={w.courier === 'failed' ? 'error' : 'text.secondary'} sx={{ overflowWrap: 'anywhere' }}>{w.note}</Typography>}
      {manager && (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', mt: 'auto' }}>
          <Button size="small" variant="outlined" color="inherit" aria-label={`Change ${w.name}`} onClick={onEdit}>Change</Button>
          {!w.waiting && <Button size="small" variant="outlined" color="inherit" aria-label={`Register ${w.name}`} onClick={() => void send('/register', 'POST', 'The courier was asked.')}>{w.courier ? 'Register again' : 'Register at the courier'}</Button>}
          <Button size="small" color="error" aria-label={`Delete ${w.name}`} onClick={() => void remove()}>Delete</Button>
        </Stack>
      )}
    </Paper>
  );
}

export function WarehousesPage({ title }: Readonly<{ title: string }>) {
  const { api, manager } = useShop();
  const { data, error, reload } = useApi<Warehouses>(`${api}/warehouses`);
  const [open, setOpen] = useState<Warehouse | 'new' | null>(null);
  usePolling(async () => reload(), { intervalMs: 3000, enabled: !!data?.items.some((w) => w.waiting) });
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Where products lie and couriers fetch them. An order with products of two warehouses goes out in two parcels. Which product lies where is said on the product."
        actions={manager && data && <Button variant="contained" color="inherit" onClick={() => setOpen('new')}>Add a warehouse</Button>} />
      {error && !data && <Problem error={error} retry={reload} />}
      {!error && !data && <Loading />}
      {data?.items.length === 0 && <Typography color="text.secondary">No warehouse yet. Until there is one, couriers fetch everything at the address in Shop settings.</Typography>}
      {data && (
        <Box component="ul" aria-label="Warehouses" sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 320px), 1fr))' }}>
          {data.items.map((w) => <Place key={w.id} of={w} onEdit={() => setOpen(w)} onChanged={reload} />)}
        </Box>
      )}
      {open && <WarehouseDialog start={open === 'new' ? undefined : open} first={data!.items.length === 0} onSaved={reload} onClose={() => setOpen(null)} />}
    </Stack>
  );
}
