/** The ledger's filters, shared by its list and the expense dashboard: the period, the option lists, who or what it was for and whether the bill is missing. */
import { dates } from '@dashapp/platform-ui';
import Autocomplete from '@mui/material/Autocomplete';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import type { LedgerFilter, LedgerNames, Options } from './api.ts';
import { RangePicker } from './common.tsx';
import { Field } from './Field.tsx';

export const NO_FILTER: LedgerFilter = { category: '', paymentMethod: '', status: '', relatedType: '', relatedTo: '', paidBy: '', costCentre: '', missingBill: '', from: '', to: '' };
export const STATUSES: ReadonlyArray<{ value: string; label: string }> = [
  { value: 'pending', label: 'Not paid back' }, { value: 'partial', label: 'Partly paid back' }, { value: 'full', label: 'Paid back' }, { value: 'rejected', label: 'Will not be paid back' },
];

/** Active options of a kind, plus the one a record already holds (even if it was switched off since). */
export function choices(options: Options | null, kind: string, current = ''): Array<{ key: string; label: string }> {
  const list = (options?.[kind] ?? []).filter((o) => o.active || o.key === current).map((o) => ({ key: o.key, label: o.label }));
  return current && !list.some((o) => o.key === current) ? [...list, { key: current, label: current }] : list;
}
export const labelOf = (options: Options | null, kind: string, key: string): string => options?.[kind]?.find((o) => o.key === key)?.label ?? key;

/** The period words people use, as a first and last day. */
export function periods(today = dates.todayKey()): Array<{ label: string; from: string; to: string }> {
  const month = today.slice(0, 7);
  const before = dates.addDays(`${month}-01`, -1);
  return [
    { label: 'This month', from: `${month}-01`, to: today },
    { label: 'Last month', from: `${before.slice(0, 7)}-01`, to: before },
    { label: 'Last 90 days', from: dates.addDays(today, -89), to: today },
    { label: 'All time', from: '', to: '' },
  ];
}

export function LedgerFilters({ value, onChange, options, names }: Readonly<{ value: LedgerFilter; onChange: (next: LedgerFilter) => void; options: Options | null; names: LedgerNames | null }>) {
  const set = (patch: Partial<LedgerFilter>) => onChange({ ...value, ...patch });
  // Every option is offered, also those switched off since: old expenses still hold them.
  const list = (kind: string) => [{ value: '', label: 'All' }, ...(options?.[kind] ?? []).map((o) => ({ value: o.key, label: o.label }))];
  const related = (names?.related ?? []).filter((r) => !value.relatedType || r.type === value.relatedType).map((r) => r.name);
  const pick = (label: string, key: 'relatedTo' | 'paidBy', offered: string[]) => (
    <Autocomplete
      size="small" options={[...new Set(offered)]} value={value[key] || null} onChange={(_, next) => set({ [key]: next ?? '' })}
      renderInput={(params) => <TextField {...params} label={label} />}
    />
  );
  return (
    <Stack spacing={1.5}>
      <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
        <RangePicker from={value.from} to={value.to} onChange={set} />
        {periods().map((p) => (
          <Button key={p.label} size="small" color="inherit" aria-pressed={p.from === value.from && p.to === value.to} variant={p.from === value.from && p.to === value.to ? 'outlined' : 'text'} onClick={() => set({ from: p.from, to: p.to })}>{p.label}</Button>
        ))}
      </Stack>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))' }}>
        <Field label="Category" value={value.category} onChange={(category) => set({ category })} options={list('category')} />
        <Field label="Paid with" value={value.paymentMethod} onChange={(paymentMethod) => set({ paymentMethod })} options={list('payment-method')} />
        <Field label="Paid back" value={value.status} onChange={(status) => set({ status })} options={[{ value: '', label: 'All' }, ...STATUSES]} />
        <Field label="Spent on a" value={value.relatedType} onChange={(relatedType) => set({ relatedType, relatedTo: '' })} options={list('related-type')} />
        <Field label="Cost centre" value={value.costCentre} onChange={(costCentre) => set({ costCentre })} options={list('cost-centre')} />
        {pick('Which one', 'relatedTo', related)}
        {pick('Paid by', 'paidBy', names?.people ?? [])}
      </Box>
      <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
        <FormControlLabel control={<Switch checked={value.missingBill === 'yes'} onChange={(e) => set({ missingBill: e.target.checked ? 'yes' : '' })} />} label="Only without a bill" />
        {Object.entries(value).some(([k, v]) => v && k !== 'from' && k !== 'to') && <Button size="small" color="inherit" onClick={() => onChange({ ...NO_FILTER, from: value.from, to: value.to })}>Clear filters</Button>}
      </Stack>
    </Stack>
  );
}
