/** The Postal codes section: where the shop delivers, how many days it takes and whether people may pay at the door. Added one by one, from a file, or as the AI suggests. */
import { FormCheckboxes, FormDialog, FormSwitch, FormText, notifySuccess, request, rules, SectionHeader, StatusChip, useConfirm, useSchemaForm, y, type BulkAction, type DataColumn, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useRef, useState } from 'react';
import { linesOf, type Postcode, type PostcodeInput, type Postcodes } from '../api.ts';
import { COUNT, count, fitted } from '../checks.ts';
import { act, Row, useShop } from '../common.tsx';
import { Answers, Off, plain } from './Answers.tsx';

type Counted = { added: number; changed: number };
type DialogProps = Readonly<{ onSaved: () => void; onClose: () => void }>;
const said = ({ added, changed }: Counted) => `${added} added, ${changed} changed.`;

const placeSchema = y.object({
  codes: rules.text(100_000).required('Enter at least one postal code.'), area: rules.text(), city: rules.text(), region: rules.text(), days: count().required(COUNT), cod: y.boolean().defined(), active: y.boolean().defined(),
});
/** The server names a code by its place in the list. */
const inList = (key: string, message: string): [string, string] => {
  const [, at, name] = /^(?:list\.(\d+)\.)?(.+)$/.exec(key)!;
  return name === 'code' ? ['codes', at ? `Line ${Number(at) + 1}: ${message}` : message] : [name!, message];
};

/** Adds postal codes that share a place, or changes one. */
function PlaceDialog({ start, onSaved, onClose }: DialogProps & Readonly<{ start?: Postcode }>) {
  const { api } = useShop();
  const form = useSchemaForm(placeSchema, {
    defaultValues: { codes: start?.code ?? '', area: start?.area ?? '', city: start?.city ?? '', region: start?.region ?? '', days: String(start?.days ?? 0), cod: start?.cod ?? true, active: start?.active ?? true },
    onSubmit: async ({ codes, days, ...same }) => {
      const list: PostcodeInput[] = linesOf(codes).map((code) => ({ ...same, code, days: Number(days) }));
      notifySuccess(said(await fitted(request<Counted>(`${api}/postcodes`, { method: 'POST', body: { list } }), inList)));
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title={start ? `Change ${start.code}` : 'Add postal codes'} submitLabel="Save" form={form} onClose={onClose}>
      {!start && <FormText name="codes" label="Postal codes" size="small" hint="One per line. Codes that are known already are changed." required multiline minRows={2} />}
      <FormText name="days" label="Days until it arrives" size="small" hint="0: not said." />
      <MoreFields title={t('Place')}>
        <Stack spacing={2.5}>
          <FormText name="area" label="Area" size="small" />
          <FormText name="city" label="City" size="small" />
          <FormText name="region" label="State or region" size="small" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Delivery options')}>
        <Stack spacing={2.5}>
          <FormSwitch name="cod" label="People may pay when it arrives" />
          <FormSwitch name="active" label="The shop delivers there" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

type Imported = Counted & { problems: Array<{ row: number; code: string; problem: string }> };
const importSchema = y.object({ csv: y.string().defined().required('Choose a file or paste the rows.') });

function ImportDialog({ onSaved, onClose }: DialogProps) {
  const { api } = useShop();
  const [done, setDone] = useState<Imported | null>(null);
  const form = useSchemaForm(importSchema, {
    defaultValues: { csv: '' },
    onSubmit: async ({ csv }) => {
      if (done) return onClose();
      const result = await request<Imported>(`${api}/postcodes/import`, { method: 'POST', body: { csv } });
      notifySuccess(said(result));
      onSaved();
      return result.problems.length ? setDone(result) : onClose();
    },
  });
  return (
    <FormDialog title="Import postal codes" submitLabel={done ? 'Close' : 'Import'} form={form} onClose={onClose}
      description="A CSV file whose first row names its columns: Postal code, and if you like Area, City, Region, Days, COD and Active.">
      {done ? (
        <Alert severity="warning">
          These rows were left out:
          <ul>{done.problems.map((p) => <li key={p.row}>Row {p.row}, {p.code || 'no code'}: {p.problem}</li>)}</ul>
        </Alert>
      ) : (
        <>
          <Button component="label" variant="outlined" sx={{ alignSelf: 'flex-start' }}>
            Choose a file
            <input type="file" hidden accept=".csv,text/csv" aria-label="CSV file" onChange={(e) => void e.target.files?.[0]?.text().then((text) => form.setValue('csv', text))} />
          </Button>
          <FormText name="csv" label="Or paste the rows" size="small" multiline minRows={2} />
        </>
      )}
    </FormDialog>
  );
}

type Spot = PostcodeInput & { known: boolean };
const suggestSchema = y.object({ place: rules.text().required('Say where.'), codes: y.array(y.string().defined()).defined() });

/** The AI names the postal codes of a place; a person ticks the right ones. */
function SuggestDialog({ onSaved, onClose }: DialogProps) {
  const { api } = useShop();
  const [found, setFound] = useState<Spot[] | null>(null);
  const form = useSchemaForm(suggestSchema, {
    defaultValues: { place: '', codes: [] as string[] },
    onSubmit: async ({ place, codes }) => {
      if (!found) {
        const { items } = await request<{ items: Spot[] }>(`${api}/postcodes/suggest`, { method: 'POST', body: { place } });
        form.setValue('codes', items.filter((i) => !i.known).map((i) => i.code));
        return setFound(items);
      }
      const list = found.filter((i) => codes.includes(i.code)).map(({ known: _, ...spot }) => spot);
      if (list.length) {
        notifySuccess(said(await request<Counted>(`${api}/postcodes`, { method: 'POST', body: { list } })));
        onSaved();
      }
      return onClose();
    },
  });
  return (
    <FormDialog title="Let the AI suggest postal codes" submitLabel={found ? 'Add the ticked ones' : 'Suggest'} form={form} onClose={onClose}
      description={found ? 'The AI can be wrong. Keep only what you know to be right.' : undefined}>
      {found
        ? <FormCheckboxes name="codes" label="Suggested postal codes" row={false} options={found.map((i) => ({ value: i.code, label: `${[i.code, i.area, i.city].filter(Boolean).join(', ')}${i.known ? ' (in the list)' : ''}`, disabled: i.known }))} />
        : <FormText name="place" label="City or area, with the country" size="small" required />}
    </FormDialog>
  );
}

const COLUMNS: Array<DataColumn<Postcode>> = plain([
  { field: 'code', header: 'Postal code', hideable: false },
  { field: 'area', header: 'Area' },
  { field: 'city', header: 'City' },
  { field: 'region', header: 'State or region' },
  { field: 'days', header: 'Days', align: 'right', value: (p) => p.days || null },
  { field: 'cod', header: 'Pay on delivery', type: 'boolean' },
  { field: 'active', header: 'Delivers', render: (p) => <StatusChip label={p.active ? 'Yes' : 'No'} tone={p.active ? 'good' : 'neutral'} /> },
]);
const TABS = { active: 'Delivers', off: 'Does not deliver', 'no-cod': 'No pay on delivery' };

export function PostcodesPage({ title }: Readonly<{ title: string }>) {
  const { api, manager } = useShop();
  const confirm = useConfirm();
  const [answer, setAnswer] = useState<Postcodes | null>(null);
  const [open, setOpen] = useState<'add' | 'import' | 'suggest' | Postcode | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const bulk = useMemo<Array<BulkAction<Postcode>>>(() => (manager ? [{
    id: 'delete', label: 'Delete', scopes: ['rows'],
    run: async (selection) => {
      const codes = (selection as Extract<typeof selection, { kind: 'rows' }>).rows.map((r) => r.code);
      if (!await confirm({ title: `Delete ${codes.length} postal codes?`, message: 'To only stop delivering there for a while, change them instead.', confirmLabel: 'Delete', destructive: true })) return;
      if (await act(() => request(`${api}/postcodes/delete`, { method: 'POST', body: { codes } }), 'They were deleted.')) reload.current?.();
    },
  }] : []), [api, manager, confirm]);
  const dialog = { onSaved: () => reload.current?.(), onClose: () => setOpen(null) };
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Where the shop delivers, how long it takes, and where nobody can pay at the door. What it costs is under Shipping rates."
        actions={manager && <>
          <Button color="inherit" onClick={() => setOpen('suggest')}>Suggest with AI</Button>
          <Button color="inherit" onClick={() => setOpen('import')}>Import a file</Button>
          <Button variant="contained" color="inherit" onClick={() => setOpen('add')}>Add postal codes</Button>
        </>} />
      {answer && !answer.only && <Off>The shop also delivers to postal codes that are not listed here.</Off>}
      {!!answer?.cities.length && <Typography variant="body2" color="text.secondary">{answer.cities.map((c) => `${c.city || 'No city'}: ${c.count}`).join(' · ')}</Typography>}
      <Answers<Postcode, Postcodes> path="postcodes" label="Postal codes" columns={COLUMNS} tabs={TABS} onAnswer={setAnswer} reload={reload} bulk={bulk} rowLabel={(p) => p.code}
        onOpen={manager ? setOpen : undefined} search="Search code, area or city" empty="No postal codes here." />
      {open === 'add' && <PlaceDialog {...dialog} />}
      {open === 'import' && <ImportDialog {...dialog} />}
      {open === 'suggest' && <SuggestDialog {...dialog} />}
      {open && typeof open === 'object' && <PlaceDialog start={open} {...dialog} />}
    </Stack>
  );
}
