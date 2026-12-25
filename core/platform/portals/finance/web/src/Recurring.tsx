/**
 * Invoices that come again: a retainer or a rent. On each day of the plan Finance makes a draft; a person looks at it and
 * issues it like any other.
 */
import { Card, dates, formatDate, formatMoney, FormDate, FormDialog, FormSelect, SectionHeader, useApi, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { DocSettingsAnswer, InvoiceDraft } from './billing.ts';
import { plansPath, runPlan, savePlan, setPlan, type Plan } from './books.ts';
import { attempt, Loaded, Rows, Status, WriteButton, type Cell } from './common.tsx';
import { Two } from './Dialogs.tsx';
import { Comes, draftFrom, InvoiceFields, rateChoices, useDocSettings } from './InvoiceEditor.tsx';
import { planSchema } from './schemas.ts';

const EVERY = [{ value: 'weekly', label: 'Every week' }, { value: 'monthly', label: 'Every month' }, { value: 'quarterly', label: 'Every 3 months' }, { value: 'yearly', label: 'Every year' }];

/** A plan's invoice as the form types it. */
function typed(plan: Plan | null, inclusive: boolean): InvoiceDraft {
  if (!plan) return draftFrom(null, inclusive);
  const { lines, ...invoice } = plan.invoice;
  return {
    ...invoice,
    items: lines.map((l) => ({ description: l.description, unit: l.unit ?? '', quantity: String(l.quantity), unitPrice: String(l.unitPrice), discountPct: String(l.discountPct ?? 0), tax: l.tax ?? '', hsn: l.hsn ?? '' })),
  };
}

export function Recurring({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const plans = useApi<{ plans: Plan[] }>(plansPath(org.slug));
  const settings = useDocSettings();
  const confirm = useConfirm();
  const [editing, setEditing] = useState<Plan | 'new' | null>(null);
  const move = (plan: Plan, status: Plan['status'], done: string) => attempt(() => setPlan(org.slug, plan.id, status), done, plans.reload);
  const end = async (plan: Plan) => {
    if (await confirm({ title: `End the invoices for ${plan.customer}?`, message: 'No more drafts are made. The ones already made stay.', confirmLabel: 'End', destructive: true })) await move(plan, 'ended', 'It is ended.');
  };
  const columns: Array<Cell<Plan>> = [
    { label: 'Customer', value: (p) => p.customer },
    { label: 'Comes', value: (p) => EVERY.find((e) => e.value === p.every)?.label },
    { label: 'Next', value: (p) => (p.status === 'active' ? formatDate(p.next) : '—') },
    { label: 'Made', value: (p) => (p.lastDraft ? <>{p.made}, <Link href={`/o/${org.slug}/invoices?invoice=${encodeURIComponent(p.lastDraft)}`}>last on {formatDate(p.lastDay)}</Link></> : p.made) },
    { label: 'Status', value: (p) => <><Status value={p.status} />{p.error && <Typography variant="caption" component="div" color="error">{p.error}</Typography>}</> },
    { label: 'Amount', value: (p) => formatMoney(p.amount), align: 'right' },
  ];
  const actions = (p: Plan) => p.status !== 'ended' && (
    <Stack direction="row" spacing={0.5} sx={{ justifyContent: 'flex-end' }}>
      <WriteButton disabled={!settings} aria-label={`Change the invoices for ${p.customer}`} onClick={() => setEditing(p)}>Change</WriteButton>
      {p.status === 'active' ? (
        <>
          <WriteButton aria-label={`Make the next draft for ${p.customer} now`} onClick={() => void attempt(() => runPlan(org.slug, p), 'The draft is under Invoices.', plans.reload)}>Make now</WriteButton>
          <WriteButton aria-label={`Pause the invoices for ${p.customer}`} onClick={() => void move(p, 'paused', 'It is paused.')}>Pause</WriteButton>
        </>
      ) : <WriteButton aria-label={`Go on with the invoices for ${p.customer}`} onClick={() => void move(p, 'active', 'It goes on.')}>Go on</WriteButton>}
      <WriteButton color="error" aria-label={`End the invoices for ${p.customer}`} onClick={() => void end(p)}>End</WriteButton>
    </Stack>
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="On each day a draft is made. Look at it and issue it like any other invoice." actions={<WriteButton variant="contained" size="medium" disabled={!settings} onClick={() => setEditing('new')}>New recurring invoice</WriteButton>} />
      <Card><Loaded from={plans}>{(d) => <Rows label={title} rows={d.plans} columns={columns} keyOf={(p) => p.id} empty="No invoice repeats yet." action={actions} />}</Loaded></Card>
      {editing && settings && <PlanDialog plan={editing === 'new' ? null : editing} settings={settings} onClose={() => setEditing(null)} onDone={() => { setEditing(null); plans.reload(); }} />}
    </Stack>
  );
}

function PlanDialog({ plan, settings, onClose, onDone }: Readonly<{ plan: Plan | null; settings: DocSettingsAnswer; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(planSchema, {
    defaultValues: { ...typed(plan, settings.settings.taxInclusive), every: plan?.every ?? 'monthly', startDate: plan?.startDate ?? dates.todayKey(), endDate: plan?.endDate ?? '' },
    onSubmit: async ({ every, startDate, endDate, ...invoice }) => {
      await savePlan(org.slug, plan?.id ?? null, { every, startDate, endDate, invoice });
      onDone();
    },
  });
  const { every: _every, startDate: _start, endDate: _end, ...draft } = form.watch();
  return (
    <FormDialog form={form} title={plan ? 'Change the recurring invoice' : 'New recurring invoice'} submitLabel="Save" maxWidth="md" onClose={onClose}>
      <Two>
        <FormSelect name="every" label="How often" options={EVERY} />
        <FormDate name="startDate" label="First invoice on" />
        <FormDate name="endDate" label="Last day" hint="Empty: until you end it." />
      </Two>
      <InvoiceFields settings={settings} rates={rateChoices(settings.rates, null)} lineHint="{month} becomes the month of the invoice." />
      <Comes to={draft} />
    </FormDialog>
  );
}
