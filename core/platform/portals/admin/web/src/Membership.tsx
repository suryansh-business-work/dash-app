/**
 * Membership: the plans members can join (price, billing, a badge, a colour) and the benefits table that compares
 * them, one row per benefit and one column per plan. A plan's key names its column, so it cannot change later.
 */
import { Card, DataTable, formatMoney, FormDialog, FormSelect, FormSwitch, FormText, moneyLabel, SectionHeader, StatusChip, t, useApi, usePortal, useSchemaForm, type DataColumn, type PortalRecord, MoreFields } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { allPath, bool, createRecord, deleteRecord, jsonObject, num, str, updateRecord, type Page } from './api.ts';
import { Empty, Loading, Problem, ReadOnly, useManager } from './common.tsx';
import { benefitSchema, keyOf, planSchema } from './schemas.ts';

export const BILLING: Record<string, string> = { free: 'Free', monthly: 'Monthly', quarterly: 'Quarterly', yearly: 'Yearly', 'one-time': 'One time' };

/** What a plan's card says it costs: its own label, else the price and the billing. */
export function priceText(v: PortalRecord['values']): string {
  if (str(v.priceLabel)) return str(v.priceLabel);
  const billing = str(v.billing);
  const price = num(v.price);
  if (billing === 'free' || price === 0) return 'Free';
  if (price === null) return '—';
  const per = { monthly: ' / month', quarterly: ' / quarter', yearly: ' / year' }[billing] ?? '';
  return `${formatMoney(price)}${per}`;
}

const byOrder = (a: PortalRecord, b: PortalRecord) => (num(a.values.sortOrder) ?? 0) - (num(b.values.sortOrder) ?? 0) || str(a.values.name ?? a.values.label).localeCompare(str(b.values.name ?? b.values.label));

// ---- Plans ----

export function Plans({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const plans = useApi<Page>(allPath(org.slug, 'membership-plans', 'sortOrder'));
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [deleting, setDeleting] = useState<PortalRecord | null>(null);

  if (plans.loading && !plans.data) return <Loading />;
  if (plans.error && !plans.data) return <Problem error={plans.error} retry={plans.reload} />;
  const items = [...(plans.data?.items ?? [])].sort(byOrder);

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="The plans people can join, in the order they are shown."
        actions={manager && <Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New plan</Button>}
      />
      {!manager && <ReadOnly />}
      {items.length === 0 ? <Card><Empty>No plans yet.</Empty></Card> : (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, 1fr)', lg: 'repeat(3, 1fr)' } }}>
          {items.map((p) => (
            <Card
              key={p.id}
              title={str(p.values.name)}
              action={manager && (
                <Stack direction="row" spacing={0.5}>
                  <Button size="small" color="inherit" onClick={() => setEditing(p)} aria-label={`Edit ${str(p.values.name)}`}>Edit</Button>
                  <Button size="small" color="error" onClick={() => setDeleting(p)} aria-label={`Delete ${str(p.values.name)}`}>Delete</Button>
                </Stack>
              )}
            >
              <Stack spacing={1} sx={{ borderTop: 4, borderColor: str(p.values.accentColor) || 'divider', pt: 1 }}>
                <Stack direction="row" spacing={1}>
                  {str(p.values.badgeLabel) && <StatusChip label={str(p.values.badgeLabel)} tone="info" />}
                  {!bool(p.values.active) && <StatusChip label="Hidden" />}
                </Stack>
                <Typography variant="h2" component="p">{priceText(p.values)}</Typography>
                {str(p.values.priceNote) && <Typography variant="caption" color="text.secondary">{str(p.values.priceNote)}</Typography>}
                {str(p.values.tagline) && <Typography variant="body2">{str(p.values.tagline)}</Typography>}
                <Typography variant="caption" color="text.secondary">Key: {str(p.values.key)} · {BILLING[str(p.values.billing)] ?? 'Not set'}</Typography>
              </Stack>
            </Card>
          ))}
        </Box>
      )}
      {editing && (
        <PlanDialog
          plan={editing === 'new' ? null : editing}
          nextOrder={items.length}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            plans.reload();
          }}
        />
      )}
      {deleting && (
        <FormDialog
          title="Delete plan"
          description={`Delete “${str(deleting.values.name)}”? Its column leaves the benefits table; subscribers keep their records.`}
          submitLabel="Delete"
          busyLabel="Deleting…"
          danger
          onClose={() => setDeleting(null)}
          onSubmit={async () => {
            await deleteRecord(org.slug, 'membership-plans', deleting);
            setDeleting(null);
            plans.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
    </Stack>
  );
}

export function PlanDialog({ plan, nextOrder, onClose, onDone }: Readonly<{ plan: PortalRecord | null; nextOrder: number; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const v = plan?.values ?? {};
  const form = useSchemaForm(planSchema, {
    defaultValues: {
      name: str(v.name), key: str(v.key), tagline: str(v.tagline), priceLabel: str(v.priceLabel), priceNote: str(v.priceNote), price: String(num(v.price) ?? ''), billing: str(v.billing) || 'monthly',
      badgeLabel: str(v.badgeLabel), accentColor: str(v.accentColor), ctaLabel: str(v.ctaLabel), sortOrder: String(num(v.sortOrder) ?? nextOrder), active: plan ? bool(v.active) : true,
    },
    onSubmit: async (values) => {
      if (plan) await updateRecord(org.slug, 'membership-plans', plan, values);
      else await createRecord(org.slug, 'membership-plans', values);
      onDone();
    },
  });
  const [keyTouched, setKeyTouched] = useState(Boolean(plan));
  const pair = { direction: { xs: 'column', sm: 'row' }, spacing: { xs: 2.5, sm: 1 } } as const;

  return (
    <FormDialog title={plan ? 'Edit plan' : 'New plan'} submitLabel={plan ? 'Save' : 'Add plan'} form={form} onClose={onClose}>
      <FormText name="name" label="Name" onChange={(name) => !keyTouched && form.setValue('key', keyOf(name).slice(0, 40))} />
      <FormText name="key" label="Key" disabled={Boolean(plan)} hint="Names the plan’s column in the benefits table; it cannot change later." onChange={() => setKeyTouched(true)} />
      <Stack {...pair}>
        <FormText name="price" label={moneyLabel('Price ({currency})')} slotProps={{ htmlInput: { inputMode: 'decimal' } }} />
        <FormSelect name="billing" label="Billing" options={Object.entries(BILLING).map(([value, label]) => ({ value, label }))} />
      </Stack>
      <MoreFields title={t('How it is shown')}>
        <Stack spacing={2}>
          <FormText name="tagline" label="Tagline" />
          <FormText name="priceLabel" label="Price label" hint="Shown instead of the price, e.g. “499 a month”" />
          <FormText name="priceNote" label="Price note" />
          <Stack {...pair}>
            <FormText name="badgeLabel" label="Badge" />
            <FormText name="accentColor" label="Colour" placeholder="#5B3DF5" />
          </Stack>
          <FormText name="ctaLabel" label="Button text" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="sortOrder" label="Order" slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
          <FormSwitch name="active" label="Shown to people" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

// ---- Benefits ----

/** The benefit's cell for each plan key: "" when the plan does not include it. */
export const cellsOf = (b: PortalRecord): Record<string, string> => {
  const raw = jsonObject<Record<string, unknown>>(b.values.cells);
  return Object.fromEntries(Object.entries(raw).map(([k, v]) => [k, v === true ? '✓' : typeof v === 'string' ? v : '']));
};

const groupOf = (b: PortalRecord) => str(b.values.group) || 'Other';

/** Benefits by group, in order: the group order is that of each group's first benefit. */
export function grouped(benefits: PortalRecord[]): Array<[string, PortalRecord[]]> {
  const out = new Map<string, PortalRecord[]>();
  for (const b of [...benefits].sort(byOrder)) {
    const g = groupOf(b);
    out.set(g, [...(out.get(g) ?? []), b]);
  }
  return [...out.entries()];
}

export function Benefits({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const plans = useApi<Page>(allPath(org.slug, 'membership-plans', 'sortOrder'));
  const benefits = useApi<Page>(allPath(org.slug, 'membership-benefits', 'sortOrder'));
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [deleting, setDeleting] = useState<PortalRecord | null>(null);

  if ((plans.loading && !plans.data) || (benefits.loading && !benefits.data)) return <Loading />;
  if (plans.error && !plans.data) return <Problem error={plans.error} retry={plans.reload} />;
  if (benefits.error && !benefits.data) return <Problem error={benefits.error} retry={benefits.reload} />;
  const plansShown = [...(plans.data?.items ?? [])].sort(byOrder);
  const groups = grouped(benefits.data?.items ?? []);
  // One group after the other, until somebody sorts the table.
  const rows = groups.flatMap(([, items]) => items);
  const columns: DataColumn<PortalRecord>[] = [
    { field: 'label', header: t('Benefit'), value: (b) => b.values.label, hideable: false },
    { field: 'group', header: t('Group'), type: 'enum', options: groups.map(([g]) => ({ value: g, label: g })), value: groupOf },
    ...plansShown.map((p): DataColumn<PortalRecord> => {
      const cell = (b: PortalRecord) => cellsOf(b)[str(p.values.key)];
      return { field: `plan:${str(p.values.key)}`, header: str(p.values.name), align: 'center', value: cell, render: (b) => cell(b) || '—' };
    }),
    { field: 'active', header: t('Shown'), type: 'boolean', value: (b) => bool(b.values.active) },
    ...(manager ? [{
      field: 'do', header: t('Do'), type: 'actions' as const, hideable: false, render: (b: PortalRecord) => (
        <Stack direction="row" sx={{ whiteSpace: 'nowrap' }}>
          <Button size="small" color="inherit" onClick={() => setEditing(b)} aria-label={`Edit ${str(b.values.label)}`}>Edit</Button>
          <Button size="small" color="error" onClick={() => setDeleting(b)} aria-label={`Delete ${str(b.values.label)}`}>Delete</Button>
        </Stack>
      ),
    }] : []),
  ];

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="What each plan includes. Leave a cell empty when the plan does not include the benefit; write ✓ or a short note when it does."
        actions={manager && <Button variant="contained" color="inherit" disabled={plansShown.length === 0} onClick={() => setEditing('new')}>New benefit</Button>}
      />
      {!manager && <ReadOnly />}
      {plansShown.length === 0 ? <Card><Empty>Add a plan first: each plan is a column here.</Empty></Card> : (
        <DataTable<PortalRecord>
          tableId="admin-benefits"
          ariaLabel={t('Benefits')}
          columns={columns}
          rows={rows}
          getRowId={(b) => b.id}
          searchPlaceholder={t('Search benefits')}
          emptyText={t('No benefits yet.')}
        />
      )}
      {editing && (
        <BenefitDialog
          benefit={editing === 'new' ? null : editing}
          plans={plansShown}
          groups={groups.map(([g]) => g)}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            benefits.reload();
          }}
        />
      )}
      {deleting && (
        <FormDialog
          title="Delete benefit"
          description={`Delete “${str(deleting.values.label)}” from every plan?`}
          submitLabel="Delete"
          busyLabel="Deleting…"
          danger
          onClose={() => setDeleting(null)}
          onSubmit={async () => {
            await deleteRecord(org.slug, 'membership-benefits', deleting);
            setDeleting(null);
            benefits.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
    </Stack>
  );
}

export function BenefitDialog({ benefit, plans, groups, onClose, onDone }: Readonly<{
  benefit: PortalRecord | null;
  plans: PortalRecord[];
  groups: string[];
  onClose: () => void;
  onDone: () => void;
}>) {
  const { org } = usePortal();
  const v = benefit?.values ?? {};
  const stored = benefit ? cellsOf(benefit) : {};
  const form = useSchemaForm(benefitSchema, {
    defaultValues: {
      label: str(v.label), group: str(v.group) || groups[0] || '', sortOrder: String(num(v.sortOrder) ?? 0), active: benefit ? bool(v.active) : true,
      cells: plans.map((p) => ({ plan: str(p.values.key), text: stored[str(p.values.key)] ?? '' })),
    },
    onSubmit: async ({ cells, ...rest }) => {
      const values = { ...rest, cells: JSON.stringify(Object.fromEntries(cells.filter((c) => c.text).map((c) => [c.plan, c.text]))) };
      if (benefit) await updateRecord(org.slug, 'membership-benefits', benefit, values);
      else await createRecord(org.slug, 'membership-benefits', values);
      onDone();
    },
  });

  return (
    <FormDialog title={benefit ? 'Edit benefit' : 'New benefit'} submitLabel={benefit ? 'Save' : 'Add benefit'} form={form} onClose={onClose}>
      <FormText name="label" label="Benefit" />
      <FormText name="group" label="Group" hint={groups.length ? `Existing: ${groups.join(', ')}` : undefined} />
      <FormText name="sortOrder" label="Order" slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
      <Typography variant="subtitle2">What each plan gets</Typography>
      {plans.map((p, index) => <FormText key={p.id} name={`cells.${index}.text`} label={str(p.values.name)} hint="Empty: not included" />)}
      <FormSwitch name="active" label="Shown in the table" />
    </FormDialog>
  );
}
