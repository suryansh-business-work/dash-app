/** The Coupons section: the codes made in Marketing, what each brought, and what the shop lets it count for. */
import { Empty, FormDialog, FormMoney, formatDate, formatMoney, FormSwitch, KeyValues, Loading, ModuleDataTable, notifySuccess, Problem, request, rules, SectionHeader, useApi, usePortal, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import { useRef, useState } from 'react';
import { num, text, type Coupon } from './api.ts';
import { FormRecords, useShop, type Named } from './common.tsx';

type Scope = keyof Coupon['rules'];
const SCOPES: Array<[Scope, string]> = [['products', 'Products'], ['categories', 'Categories, with everything inside them'], ['brands', 'Brands'], ['collections', 'Collections']];

const named = () => y.array(y.mixed<Named>().required()).max(200, 'Choose at most 200.').defined();
export const couponSchema = y.object({
  products: named(), categories: named(), brands: named(), collections: named(), mostOff: rules.money(), firstOrder: y.boolean().defined(),
});

function Brought({ coupon }: Readonly<{ coupon: Coupon }>) {
  const { record } = coupon;
  const days = [text(record, 'validFrom') && `from ${formatDate(text(record, 'validFrom'))}`, text(record, 'validUntil') && `until ${formatDate(text(record, 'validUntil'))}`].filter(Boolean).join(' ');
  const most = num(record, 'maxUses');
  return (
    <KeyValues columns={2} items={[
      ['Discount', `${num(record, 'discountPct')}%`], ['Valid', days || 'Any day'],
      ['Orders with it', most ? `${coupon.orders} of ${most}` : coupon.orders], ['Their sales', formatMoney(coupon.sales)],
      ['Taken off', formatMoney(coupon.given)], ['From an order of', formatMoney(num(record, 'minOrder'))],
    ]} />
  );
}

function Rules({ coupon, onSaved, onClose }: Readonly<{ coupon: Coupon; onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const form = useSchemaForm(couponSchema, {
    defaultValues: { ...coupon.rules, mostOff: coupon.mostOff ? String(coupon.mostOff) : '', firstOrder: coupon.firstOrder },
    onSubmit: async ({ mostOff, firstOrder, ...scopes }) => {
      const ids = Object.fromEntries(Object.entries(scopes).map(([key, list]) => [key, list.map((r) => r.id)]));
      await request(`${api}/coupons/${coupon.record.id}`, { method: 'PUT', body: { ...ids, mostOff: String(mostOff ?? 0), firstOrder } });
      notifySuccess('The coupon was changed.');
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title={`Coupon ${text(coupon.record, 'code')}`} submitLabel="Save" form={form} onClose={onClose} maxWidth="md"
      description="The code, its discount and its days are changed in Marketing. Here you choose what it counts for. Orders that have it keep their discount.">
      <Brought coupon={coupon} />
      {SCOPES.map(([key, label], i) => <FormRecords key={key} name={key} module={key} label={label} hint={i === 0 ? 'Leave all four empty and it counts for every product.' : undefined} />)}
      <MoreFields title={t('Limits')}>
        <Stack spacing={2.5}>
          <FormMoney name="mostOff" label="Takes off at most" size="small" hint="Left empty, no limit." />
          <FormSwitch name="firstOrder" label="Only for a customer’s first order" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

/** What a coupon counts for, for those who may not change it. */
function Reading({ coupon, onClose }: Readonly<{ coupon: Coupon; onClose: () => void }>) {
  const limits = SCOPES.filter(([key]) => coupon.rules[key].length).map(([key, label]) => [label, coupon.rules[key].map((r) => r.name).join(', ')] as [string, string]);
  return (
    <Dialog open onClose={onClose} maxWidth="sm" fullWidth aria-labelledby="coupon-title">
      <DialogTitle id="coupon-title">{`Coupon ${text(coupon.record, 'code')}`}</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          <Brought coupon={coupon} />
          {coupon.forAll ? <Empty>It counts for every product.</Empty> : <KeyValues columns={1} items={limits} />}
          <KeyValues columns={2} items={[['Takes off at most', coupon.mostOff ? formatMoney(coupon.mostOff) : 'No limit'], ['Only for a first order', coupon.firstOrder ? 'Yes' : 'No']]} />
        </Stack>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

function Opened({ id, onSaved, onClose }: Readonly<{ id: string; onSaved: () => void; onClose: () => void }>) {
  const { api, manager } = useShop();
  const state = useApi<Coupon>(`${api}/coupons/${encodeURIComponent(id)}`);
  if (state.data) return manager ? <Rules coupon={state.data} onSaved={onSaved} onClose={onClose} /> : <Reading coupon={state.data} onClose={onClose} />;
  return (
    <Dialog open onClose={onClose} maxWidth="sm" fullWidth aria-label="Coupon">
      <DialogContent>{state.error ? <Problem error={state.error} retry={state.reload} /> : <Loading />}</DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

export function CouponsPage({ title }: Readonly<{ title: string }>) {
  const module = usePortal().definition.modules.find((m) => m.id === 'coupons')!;
  const refetch = useRef<(() => void) | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description={`${module.description} Open one to see what it brought and to choose what it counts for.`} />
      <ModuleDataTable module={module} tableId="ecomm-coupons" refetchRef={refetch} onRowClick={(r) => setOpen(r.id)} searchPlaceholder="Search codes" emptyText="No coupons yet. Make one in Marketing." />
      {open && <Opened id={open} onSaved={() => refetch.current?.()} onClose={() => setOpen(null)} />}
    </Stack>
  );
}
