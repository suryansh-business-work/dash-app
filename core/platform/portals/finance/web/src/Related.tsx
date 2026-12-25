/**
 * What an expense was spent on: a customer or deal of the CRM, a project of the Client portal, or a name typed in. The
 * records are found while the person types; a linked expense follows the name its record has and adds up under it.
 */
import { formatMoney, KeyValues, useApi, useDebounced, useFormField, useFormScope, usePortal } from '@dashapp/platform-ui';
import Autocomplete from '@mui/material/Autocomplete';
import TextField from '@mui/material/TextField';
import { ledgerRecordsPath, type LedgerNames, type LedgerRecord } from './api.ts';

/** The related types that have records of their own, and what those are called. */
export const RECORDS: Record<string, string> = { CLIENT: 'Customer in the CRM', DEAL: 'Deal in the CRM', PROJECT: 'Project in the Client portal' };
const soFar = (r: { count: number; net: number }) => `${r.count} ${r.count === 1 ? 'expense' : 'expenses'} so far, ${formatMoney(r.net)}`;

export function RelatedField({ names }: Readonly<{ names: LedgerNames | null }>) {
  const { org } = usePortal();
  const form = useFormScope();
  const { value, onChange, onBlur, inputRef, error } = useFormField<string>('relatedTo');
  const type = form.watch('relatedType') as string;
  const record = form.watch('relatedRecord') as string;
  const words = useDebounced(value.trim());
  const found = useApi<{ records: LedgerRecord[] }>(RECORDS[type] ? ledgerRecordsPath(org.slug, { relatedType: type, q: words }) : null);
  const records = RECORDS[type] ? (found.data?.records ?? []) : [];
  const used = (names?.related ?? []).filter((r) => !type || r.type === type);
  // A name the ledger already uses is offered too, so one project does not end up under two spellings.
  const typed = [...new Map(used.map((r) => [r.name, { record: '', name: r.name, detail: '', count: r.count, net: r.net }])).values()]
    .filter((r) => r.name.toLowerCase().includes(value.trim().toLowerCase()) && !records.some((f) => f.name === r.name));
  const linked = records.find((r) => r.record === record);
  const one = linked ?? used.find((r) => r.name === value.trim() && r.type === type);
  const choose = (name: string, next: string) => {
    onChange(name);
    form.setValue('relatedRecord', next);
  };
  return (
    <Autocomplete<LedgerRecord, false, false, true>
      freeSolo fullWidth options={[...records, ...typed]} filterOptions={(all) => all} value={null} inputValue={value} onBlur={onBlur}
      getOptionLabel={(o) => (typeof o === 'string' ? o : o.name)} getOptionKey={(o) => (o as LedgerRecord).record || (o as LedgerRecord).name}
      renderOption={({ key, ...props }, o) => <li key={key} {...props}>{o.detail ? `${o.name}, ${o.detail}` : o.name}</li>}
      onInputChange={(_, next, reason) => { if (reason === 'input' || reason === 'clear') choose(next, ''); }}
      onChange={(_, next) => { if (next && typeof next !== 'string') choose(next.name, next.record); }}
      renderInput={(params) => (
        <TextField {...params} name="relatedTo" inputRef={inputRef} label="Which one" error={Boolean(error)} helperText={error ?? [record && RECORDS[type], one && soFar(one)].filter(Boolean).join('. ')} />
      )}
    />
  );
}

/** The record an expense is linked to, with everything spent on it. */
export function LinkedRecord({ type, record }: Readonly<{ type: string; record: string }>) {
  const { org } = usePortal();
  const found = useApi<{ records: LedgerRecord[] }>(ledgerRecordsPath(org.slug, { record }));
  const one = found.data?.records[0];
  return <KeyValues items={[['Linked to', RECORDS[type]], ['Company', one?.detail], ['Spent on it', one && soFar(one)]]} />;
}
