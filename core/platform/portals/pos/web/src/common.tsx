/** What the pages of the Counter POS portal share: where their calls go, money, and a bar of choices. */
import { canManage, formatMoney, listQuery, moduleApi, orgApi, request, useApi, usePortal, withQuery, type FormOption, type RecordPage } from '@dashapp/platform-ui';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';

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

/** A value of an option list as the organization names it, or the value itself. */
export const named = (options: FormOption[], value: string): string => options.find((o) => o.value === value)?.label ?? value;

/** Records of a module as choices, named by their `label` field. Nothing is asked until `on`. */
export function useOptions(module: string, label = 'name', on = true): FormOption[] {
  const { org } = usePortal();
  const { data } = useApi<RecordPage>(on ? withQuery(moduleApi(org.slug, module), listQuery({ filters: {}, pageSize: 100 })) : null);
  return (data?.items ?? []).map((r) => ({ value: r.id, label: String(r.values[label]) }));
}
