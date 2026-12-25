/** Coupons: the list, adding and changing a coupon, its usage, and trying a code on an order. */
import {
  Form, formatDate, formatDateTime, formatMoney, FormDate, FormDialog, FormMoney, FormNumber, FormSubmit, FormSwitch, FormText, listQuery, moduleApi, OpenRow, SectionHeader, Stat, useApi, useDebounced, usePortal,
  useSchemaForm, withQuery, ScrollBox, type PortalRecord, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { couponUsagePath, createRecord, deleteRecord, num, quoteCoupon, str, updateRecord, type CouponUsage, type Page, type Quote } from './api.ts';
import { Empty, Loading, Problem } from './common.tsx';
import { couponSchema, quoteSchema } from './schemas.ts';

const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } } as const;
const validity = (v: PortalRecord['values']): string => {
  const from = str(v.validFrom);
  const until = str(v.validUntil);
  if (!from && !until) return 'Always';
  if (!until) return `From ${formatDate(from)}`;
  if (!from) return `Until ${formatDate(until)}`;
  return `${formatDate(from)} – ${formatDate(until)}`;
};

export function Coupons({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const search = useDebounced(q, 300);
  const coupons = useApi<Page>(withQuery(moduleApi(org.slug, 'coupons'), listQuery({ q: search, pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [removing, setRemoving] = useState<PortalRecord | null>(null);
  const [open, setOpen] = useState<PortalRecord | null>(null);

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Discount codes for campaigns: a percentage off, within dates, a minimum order and usage limits." actions={<Button variant="contained" onClick={() => setEditing('new')}>New coupon</Button>} />
      <TryCode />
      <TextField label="Search code or description" value={q} onChange={(e) => setQ(e.target.value)} size="small" />
      {coupons.loading && !coupons.data && <Loading />}
      {coupons.error && !coupons.data && <Problem error={coupons.error} retry={coupons.reload} />}
      {coupons.data && coupons.data.items.length === 0 && <Empty>No coupons yet.</Empty>}
      {coupons.data && coupons.data.items.length > 0 && (
        <Paper variant="outlined">
          <ScrollBox label="Coupons">
            <Table size="small" aria-label="Coupons">
              <TableHead>
                <TableRow>
                  <TableCell>Code</TableCell>
                  <TableCell align="right">Discount</TableCell>
                  <TableCell>Validity</TableCell>
                  <TableCell align="right">Used</TableCell>
                  <TableCell />
                </TableRow>
              </TableHead>
              <TableBody>
                {coupons.data.items.map((c) => {
                  const v = c.values;
                  const max = num(v.maxUses);
                  return (
                    <OpenRow key={c.id} selected={open?.id === c.id} onOpen={() => setOpen(c)}>
                      <TableCell>
                        <Typography variant="body2" sx={{ fontWeight: 600 }}>{str(v.code)}{v.active === false ? ' (off)' : ''}</Typography>
                        {str(v.description) && <Typography variant="caption" color="text.secondary">{str(v.description)}</Typography>}
                      </TableCell>
                      <TableCell align="right">{num(v.discountPct) ?? 0}%</TableCell>
                      <TableCell>{validity(v)}</TableCell>
                      <TableCell align="right">{num(v.usedCount) ?? 0} / {max ?? '∞'}</TableCell>
                      <TableCell align="right" onClick={(e) => e.stopPropagation()}>
                        <Button size="small" onClick={() => setEditing(c)}>Edit</Button>
                        <Button size="small" color="error" onClick={() => setRemoving(c)}>Delete</Button>
                      </TableCell>
                    </OpenRow>
                  );
                })}
              </TableBody>
            </Table>
          </ScrollBox>
        </Paper>
      )}
      {open && <Usage coupon={open} />}
      {editing && (
        <CouponDialog
          coupon={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            coupons.reload();
          }}
        />
      )}
      {removing && (
        <FormDialog
          title={`Delete coupon "${str(removing.values.code)}"?`}
          description="The code stops working at once. Its redemptions stay in the records."
          submitLabel="Delete"
          busyLabel="Deleting…"
          danger
          onClose={() => setRemoving(null)}
          onSubmit={async () => {
            await deleteRecord(org.slug, 'coupons', removing);
            setRemoving(null);
            if (open?.id === removing.id) setOpen(null);
            coupons.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
    </Stack>
  );
}

export function CouponDialog({ coupon, onClose, onDone }: Readonly<{ coupon: PortalRecord | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const v = coupon?.values ?? {};
  const text = (x: unknown) => String(x ?? '');
  const form = useSchemaForm(couponSchema, {
    defaultValues: {
      code: text(v.code), description: text(v.description), discountPct: text(v.discountPct ?? 10), minOrder: text(v.minOrder), maxUses: text(v.maxUses), perUserLimit: text(v.perUserLimit),
      validFrom: text(v.validFrom), validUntil: text(v.validUntil), active: v.active !== false,
    },
    onSubmit: async (values) => {
      if (coupon) await updateRecord(org.slug, 'coupons', coupon, values);
      else await createRecord(org.slug, 'coupons', { ...values, usedCount: 0 });
      onDone();
    },
  });
  return (
    <FormDialog title={coupon ? `Edit ${str(v.code)}` : 'New coupon'} submitLabel={coupon ? 'Save' : 'Create coupon'} onClose={onClose} form={form}>
      <FormText name="code" label="Code" />
      <FormNumber name="discountPct" label="Discount (%)" />
      <MoreFields title={t('Limits')}>
        <Stack spacing={2.5}>
          <FormMoney name="minOrder" label="Minimum order" />
          <Box sx={two}>
            <FormNumber name="maxUses" label="Uses in all" />
            <FormNumber name="perUserLimit" label="Uses per person" />
          </Box>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Dates')}>
        <Box sx={two}>
          <FormDate name="validFrom" label="Valid from" />
          <FormDate name="validUntil" label="Valid until" />
        </Box>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="description" label="Description" />
          <FormSwitch name="active" label="Active" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Usage({ coupon }: Readonly<{ coupon: PortalRecord }>) {
  const { org } = usePortal();
  const usage = useApi<CouponUsage>(couponUsagePath(org.slug, coupon.id));
  if (usage.loading && !usage.data) return <Loading />;
  if (usage.error && !usage.data) return <Problem error={usage.error} retry={usage.reload} />;
  const u = usage.data;
  if (!u) return null;
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Stack spacing={2}>
        <Typography variant="h3" component="h2">{str(coupon.values.code)}</Typography>
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
          <Stat label="Discount" value={`${num(coupon.values.discountPct) ?? 0}%`} />
          <Stat label="Redeemed" value={u.maxUses === null ? u.redeemed : `${u.redeemed} of ${u.maxUses}`} hint={u.left === null ? 'No usage cap' : `${u.left} left`} />
          <Stat label="Members" value={u.members} hint="Different people" />
          <Stat label="Discount given" value={formatMoney(u.discountGiven)} />
        </Box>
        {u.redemptions.length === 0 ? <Empty>Nobody has used this coupon yet.</Empty> : (
          <ScrollBox label="Redemptions">
            <Table size="small" aria-label="Redemptions">
              <TableHead>
                <TableRow><TableCell>When</TableCell><TableCell>Who</TableCell><TableCell>Order</TableCell><TableCell align="right">Order value</TableCell><TableCell align="right">Discount</TableCell></TableRow>
              </TableHead>
              <TableBody>
                {u.redemptions.map((r) => (
                  <TableRow key={`${r.at}-${r.reference}`}>
                    <TableCell>{formatDateTime(r.at)}</TableCell><TableCell>{r.email || '—'}</TableCell><TableCell>{r.reference || '—'}</TableCell>
                    <TableCell align="right">{formatMoney(r.original)}</TableCell><TableCell align="right">{formatMoney(r.discount)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Stack>
    </Paper>
  );
}

export function TryCode() {
  const { org } = usePortal();
  const [quote, setQuote] = useState<Quote | null>(null);
  const form = useSchemaForm(quoteSchema, {
    defaultValues: { code: '', amount: '' },
    onSubmit: async ({ code, amount }) => {
      setQuote(null);
      setQuote(await quoteCoupon(org.slug, code, amount));
    },
  });
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Form form={form} label="Try a code">
        <Box sx={{ ...two, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr auto' }, alignItems: 'start' }}>
          <FormText name="code" label="Coupon code" />
          <FormMoney name="amount" label="Order amount" />
          <FormSubmit variant="outlined" busyLabel="Checking…">Check</FormSubmit>
        </Box>
        {quote && <Alert severity="success">{quote.code}: {formatMoney(quote.discount)} off, {formatMoney(quote.total)} to pay.</Alert>}
      </Form>
    </Paper>
  );
}
