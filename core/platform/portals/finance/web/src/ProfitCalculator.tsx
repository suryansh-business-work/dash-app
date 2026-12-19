/**
 * The profit calculator: for one offering or several, what the customers pay, the tax inside it, the business's fee,
 * the channel's cut, the supplier's and the partner's shares, the expenses each side bears, and what each is left
 * with, per batch and over all batches. It starts from the default deductions; a scenario can be saved, opened again
 * and changed, and reported as charts, a PDF or an email.
 */
import {
  Card, Form, formatDateTime, formatMoney, FormMoney, FormNumber, FormRows, FormSelect, FormText, moneyLabel, notifySuccess, ScrollBox, SectionHeader, useApi, useChoices, usePortal, useSchemaForm,
  type FormOption, type PortalRecord,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { calculateProfit, jsonList, listPath, num, saveScenario, settingsPath, str, updateScenario, type ProfitEntry, type ProfitResult, type ProfitTotals, type RecordPage, type SettingsAnswer } from './api.ts';
import { Loaded, Log, Rows, WriteButton, type Cell } from './common.tsx';
import { ProfitReport } from './ProfitReport.tsx';
import { profitSchema } from './schemas.ts';

type NumberKey = Exclude<keyof ProfitEntry, 'label' | 'expenses' | 'priceIncludes'>;
const NUMBERS: Array<[NumberKey, string]> = [
  ['unitPrice', 'Price per unit ({currency})'], ['units', 'Units sold'], ['freeUnits', 'Free units'], ['batches', 'Batches'],
  ['taxPct', 'Tax (%)'], ['platformFeePct', 'Our fee (%)'], ['channelCutPct', 'Channel cut (%)'],
  ['supplierAmount', 'Supplier fixed amount ({currency})'], ['supplierCommissionPct', 'Supplier commission (%)'], ['partnerCommissionPct', 'Partner commission (%)'],
];

export function newEntry(settings: Record<string, unknown> | null, n = 1): ProfitEntry {
  const s = (key: string, fallback: number) => num(settings?.[key]) ?? fallback;
  return {
    label: `Offering ${n}`, unitPrice: 1000, priceIncludes: (settings?.priceIncludes ?? 'both') as ProfitEntry['priceIncludes'], units: 30, freeUnits: 0, batches: 1, taxPct: s('gstPct', 18), platformFeePct: s('platformFeePct', 5),
    channelCutPct: s('channelCutPct', 3), supplierAmount: 400, supplierCommissionPct: s('supplierCommissionPct', 10),
    partnerCommissionPct: s('partnerCommissionPct', 10), expenses: [],
  };
}

/** A saved scenario's offerings; a part an older one lacks is filled from a new offering. */
export const entriesOf = (r: PortalRecord): ProfitEntry[] => jsonList<Partial<ProfitEntry>>(r.values.entries).map((e, i) => ({ ...newEntry(null, i + 1), ...e }));

const BEARERS: FormOption[] = [{ value: 'business', label: 'The business' }, { value: 'partner', label: 'The partner' }, { value: 'supplier', label: 'The supplier' }];
const SAVED: Array<Cell<PortalRecord>> = [
  { label: 'Name', value: (r) => str(r.values.name) },
  { label: 'Saved', value: (r) => formatDateTime(r.updatedAt) },
  { label: 'Offerings', value: (r) => entriesOf(r).length, align: 'right' },
  { label: 'Business keeps', value: (r) => formatMoney(num(r.values.businessNet)), align: 'right' },
];

type Answer = { results: ProfitResult[]; totals: ProfitTotals; entries: ProfitEntry[]; of: string };
/** An offering as the form holds it: figures as text. */
const typedEntry = ({ expenses, ...e }: ProfitEntry) => ({
  ...Object.fromEntries(Object.entries(e).map(([key, value]) => [key, String(value)])) as Record<Exclude<keyof ProfitEntry, 'expenses'>, string>,
  expenses: expenses.map((x) => ({ label: x.label, amount: String(x.amount), borneBy: x.borneBy as string })),
});

export function ProfitCalculator({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const settings = useApi<SettingsAnswer>(settingsPath(org.slug));
  if (!settings.data && !settings.error) return null;
  return <Calculator title={title} defaults={settings.data?.settings ?? null} />;
}

type Wish = 'calculate' | 'new' | 'changes';

function Calculator({ title, defaults }: Readonly<{ title: string; defaults: Record<string, unknown> | null }>) {
  const { org } = usePortal();
  const includes = useChoices('settings', 'priceIncludes');
  const saved = useApi<RecordPage>(listPath(org.slug, 'profit-scenarios', {}, 'updatedAt'));
  const [opened, setOpened] = useState<PortalRecord | null>(null);
  const [answer, setAnswer] = useState<Answer | null>(null);
  const wish = useRef<Wish>('calculate');
  const form = useSchemaForm(profitSchema, {
    defaultValues: { name: '', entries: [typedEntry(newEntry(defaults))] },
    onSubmit: async (values) => {
      const entries = values.entries.map((e) => ({ ...e, expenses: e.expenses.map((x) => ({ ...x, key: x.label })) })) as ProfitEntry[];
      if (wish.current !== 'calculate') {
        if (!values.name) {
          form.setError('name', { message: 'Name the scenario to save it.' });
          return;
        }
        const body = { name: values.name, entries, notes: str(opened?.values.notes) };
        const { record } = wish.current === 'changes' ? await updateScenario(org.slug, opened!, body) : await saveScenario(org.slug, body);
        setOpened(record);
        saved.reload();
        notifySuccess('Scenario saved.');
      }
      setAnswer({ ...(await calculateProfit(org.slug, entries)), entries, of: JSON.stringify(form.getValues('entries')) });
    },
  });
  const now = form.watch();
  const send = (what: Wish) => {
    wish.current = what;
    void form.submit();
  };
  const open = (r: PortalRecord) => {
    setOpened(r);
    form.reset({ name: str(r.values.name), entries: entriesOf(r).map(typedEntry) });
  };
  // What was worked out counts only for the figures it was worked out from.
  const shown = answer?.of === JSON.stringify(now.entries) ? answer : null;

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Who keeps what from a sale, per batch and in total." />
      <Form form={form} label="Offerings">
        <FormRows
          name="entries" label="Offerings" min={1} max={20} addLabel="Add offering" newRow={() => typedEntry(newEntry(defaults, now.entries.length + 1))} rowTitle={(e, i) => e.label || `Offering ${i + 1}`}
        >
          {(nameOf, i) => <Offering nameOf={nameOf} includes={includes.offered(now.entries[i]?.priceIncludes)} />}
        </FormRows>
        <Stack direction="row" useFlexGap spacing={1} sx={{ alignItems: 'flex-start', flexWrap: 'wrap' }}>
          <Button type="submit" variant="contained" color="inherit" disabled={form.busy} onClick={() => { wish.current = 'calculate'; }}>Calculate</Button>
          <FormText name="name" label="Scenario name" fullWidth={false} />
          {opened && <WriteButton size="medium" color="primary" disabled={form.busy} onClick={() => send('changes')}>Save changes</WriteButton>}
          <WriteButton size="medium" color="primary" disabled={form.busy} onClick={() => send('new')}>{opened ? 'Save as new' : 'Save scenario'}</WriteButton>
        </Stack>
      </Form>
      {shown && <Results entries={shown.entries} answer={shown} />}
      {shown && <ProfitReport name={now.name} entries={shown.entries} notes={str(opened?.values.notes)} answer={shown} saved={opened} />}
      <Card title="Open a scenario">
        <Loaded from={saved}>{(d) => <Rows label="Scenarios to open" rows={d.items} columns={SAVED} keyOf={(r) => r.id} empty="No scenario saved yet." action={(r) => <Button size="small" color="inherit" aria-label={`Open ${str(r.values.name)}`} onClick={() => open(r)}>Open</Button>} />}</Loaded>
      </Card>
      <Log module="profit-scenarios" title="Saved scenarios" />
    </Stack>
  );
}

/** One offering: its figures and the expenses each batch has. */
function Offering({ nameOf, includes }: Readonly<{ nameOf: (field: string) => string; includes: FormOption[] }>) {
  return (
    <Stack spacing={2}>
      <FormText name={nameOf('label')} label="Name" />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'repeat(2, minmax(0, 1fr))', md: 'repeat(4, minmax(0, 1fr))' } }}>
        {NUMBERS.map(([key, label]) => <FormNumber key={key} name={nameOf(key)} label={moneyLabel(label)} />)}
        <FormSelect name={nameOf('priceIncludes')} label="The price includes" options={includes} />
      </Box>
      <FormRows name={nameOf('expenses')} label="Expenses per batch" newRow={() => ({ label: '', amount: '', borneBy: 'business' })} addLabel="Add expense" rowTitle={(x, i) => x.label || `Expense ${i + 1}`}>
        {(expense) => (
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
            <FormText name={expense('label')} label="What" />
            <FormMoney name={expense('amount')} label="Amount" />
            <FormSelect name={expense('borneBy')} label="Paid by" options={BEARERS} />
          </Stack>
        )}
      </FormRows>
    </Stack>
  );
}

export function Results({ entries, answer }: Readonly<{ entries: ProfitEntry[]; answer: { results: ProfitResult[]; totals: ProfitTotals } }>) {
  const rows: Array<[string, (r: ProfitResult) => number | string]> = [
    ['Paying units', (r) => r.payableUnits],
    ['Collected', (r) => formatMoney(r.collectionTotal)],
    ['Tax in it', (r) => formatMoney(r.taxAmount)],
    ['Our fee', (r) => formatMoney(r.platformFeeAmount)],
    ['Channel cut', (r) => formatMoney(r.channelCutAmount)],
    ['Supplier receives', (r) => formatMoney(r.supplierReceives)],
    ['Partner receives', (r) => formatMoney(r.partnerReceives)],
    ['Business revenue', (r) => formatMoney(r.businessRevenue)],
    ['Expenses', (r) => formatMoney(r.expenseTotal)],
    ['Business keeps', (r) => formatMoney(r.businessNet)],
    ['Partner keeps', (r) => formatMoney(r.partnerNet)],
    ['Supplier keeps', (r) => formatMoney(r.supplierNet)],
    ['Partner share of the sale', (r) => `${r.partnerNetPercent}%`],
    ['Business keeps, all batches', (r) => formatMoney(r.scaled.businessNet)],
  ];
  return (
    <Card title="Results">
      <ScrollBox label="Results">
        <Table size="small" aria-label="Results">
          <TableHead>
            <TableRow>
              <TableCell />
              {entries.map((e, i) => <TableCell key={i} align="right">{e.label}</TableCell>)}
            </TableRow>
          </TableHead>
          <TableBody>
            {rows.map(([label, value]) => (
              <TableRow key={label}>
                <TableCell>{label}</TableCell>
                {answer.results.map((r, i) => <TableCell key={i} align="right">{value(r)}</TableCell>)}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </ScrollBox>
      {answer.results.length > 1 && (
        <Typography variant="body2" sx={{ mt: 1.5 }}>
          {`All offerings, ${answer.totals.batches} batches: collected ${formatMoney(answer.totals.collectionTotal)}, the business keeps ${formatMoney(answer.totals.businessNet)}, partners ${formatMoney(answer.totals.partnerNet)}, suppliers ${formatMoney(answer.totals.supplierNet)}.`}
        </Typography>
      )}
    </Card>
  );
}
