/** What the pages of the Counter POS portal share: where their calls go, money, and a bar of choices. */
import { canManage, formatMoney, listQuery, moduleApi, orgApi, request, useApi, usePortal, withQuery, type FormOption, type RecordPage } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import { DIETS } from './food.ts';

export { act, Line, Lines, Loaded, Page, Side } from '@dashapp/platform-ui';

/** The organization a page is open in: whether the person runs it, and the address of its counter API. */
export function useDesk() {
  const { org, session } = usePortal();
  return { slug: org.slug, boss: canManage(session, org), url: (path: string) => `${orgApi(org.slug)}/pos/${path}` };
}

export const send = <T,>(method: 'POST' | 'PUT', path: string, body: unknown = {}): Promise<T> => request<T>(path, { method, body });

export const money = (amount: number): string => formatMoney(amount);

/** A list to choose one thing from, outside a form. */
export function Picker({ label, value, options, onChange }: Readonly<{ label: string; value: string; options: FormOption[]; onChange: (v: string) => void }>) {
  return (
    <TextField select size="small" label={label} value={value} onChange={(e) => onChange(e.target.value)} sx={{ minWidth: 200 }}>
      {options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
}

/** The mark of what an item is made of: a dot in a square, as menus print it. Nothing when it is not set. */
export function DietMark({ diet }: Readonly<{ diet?: string }>) {
  const mark = DIETS[diet ?? ''];
  if (!mark) return null;
  return (
    <Box component="span" role="img" aria-label={mark.label} title={mark.label} sx={{ display: 'inline-grid', placeItems: 'center', width: 14, height: 14, border: 1.5, borderColor: mark.tone, flex: 'none' }}>
      <Box component="span" sx={{ width: 6, height: 6, borderRadius: '50%', bgcolor: mark.tone }} />
    </Box>
  );
}

/** A value of an option list as the organization names it, or the value itself. */
export const named = (options: FormOption[], value: string): string => options.find((o) => o.value === value)?.label ?? value;

/** Records of a module as choices, named by their `label` field. Nothing is asked until `on`. */
export function useOptions(module: string, label = 'name', on = true): FormOption[] {
  const { org } = usePortal();
  const { data } = useApi<RecordPage>(on ? withQuery(moduleApi(org.slug, module), listQuery({ filters: {}, pageSize: 100 })) : null);
  return (data?.items ?? []).map((r) => ({ value: r.id, label: String(r.values[label]) }));
}
