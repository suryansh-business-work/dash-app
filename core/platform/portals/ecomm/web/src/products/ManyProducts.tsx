/** Changes to many products at once: filing the chosen ones and giving them a parcel size, and parcel sizes from a CSV file. */
import { FormDialog, FormField, FormRecordInput, FormText, notifySuccess, request, rules, ScrollBox, usePortal, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { BulkResult, ParcelResult } from '../api.ts';
import { count } from '../checks.ts';
import { Row, useShop } from '../common.tsx';
import { FormWarehouse } from '../shipping/warehouses.tsx';

/** The refusals of a change to many products, in one sentence; '' when all worked. */
export function refusals(results: readonly BulkResult[]): string {
  const failed = results.filter((r) => !r.ok);
  return failed.length ? `${failed.length} not changed. ${[...new Set(failed.map((r) => r.error))].join(' ')}` : '';
}

export const PARCEL = [['weight', 'Weight (g)'], ['length', 'Length (cm)'], ['width', 'Width (cm)'], ['height', 'Height (cm)']] as const;
const REFS = ['category', 'brand'];
const filingSchema = y.object({ category: rules.text(), brand: rules.text(), warehouse: rules.text(), weight: count(), length: count(), width: count(), height: count() });

/** Files the chosen products under a category or brand and gives every variant of them a parcel. What is left empty stays. */
export function FileProducts({ ids, onSaved, onClose }: Readonly<{ ids: string[]; onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const fields = usePortal().definition.modules.find((m) => m.id === 'products')!.fields.filter((f) => REFS.includes(f.key));
  const form = useSchemaForm(filingSchema, {
    defaultValues: { category: '', brand: '', warehouse: '', weight: '', length: '', width: '', height: '' },
    onSubmit: async ({ category, brand, warehouse, ...sides }) => {
      const typed = (values: Record<string, string>) => Object.entries(values).filter(([, value]) => value);
      const parcel = Object.fromEntries(typed(sides).map(([key, value]) => [key, Number(value)]));
      const { results } = await request<{ results: BulkResult[] }>(`${api}/products/bulk`, { method: 'POST', body: { ids, ...Object.fromEntries(typed({ category, brand, warehouse })), parcel } });
      onSaved();
      const problem = refusals(results);
      if (problem) throw new Error(problem);
      notifySuccess(`Changed: ${results.length}`);
      onClose();
    },
  });

  return (
    <FormDialog title={`Change ${ids.length} ${ids.length === 1 ? 'product' : 'products'}`} description="What you leave empty stays as it is." submitLabel="Change them" form={form} onClose={onClose}>
      {fields.map((f) => <FormRecordInput key={f.key} field={{ ...f, required: true }} />)}
      <FormWarehouse none="As it is" />
      <MoreFields title={t('Parcel sizes')}>
        <Stack spacing={2.5}>
          <Typography variant="subtitle2">The parcel of every variant</Typography>
          <Row>{PARCEL.map(([key, label]) => <FormText key={key} name={key} label={label} size="small" />)}</Row>
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Outcome({ result }: Readonly<{ result: ParcelResult }>) {
  const { changed, same, problems } = result;
  return (
    <>
      <Alert severity={problems.length ? 'warning' : 'success'}>{`Changed: ${changed}. Already so: ${same}. Left out: ${problems.length}.`}</Alert>
      {problems.length > 0 && (
        <ScrollBox label="Rows left out">
          <Table size="small" aria-label="Rows left out">
            <TableHead><TableRow><TableCell>Row</TableCell><TableCell>SKU</TableCell><TableCell>Why</TableCell></TableRow></TableHead>
            <TableBody>{problems.map((p) => <TableRow key={`${p.row}-${p.sku}`}><TableCell>{p.row}</TableCell><TableCell>{p.sku}</TableCell><TableCell>{p.problem}</TableCell></TableRow>)}</TableBody>
          </Table>
        </ScrollBox>
      )}
    </>
  );
}

const fileSchema = y.object({ csv: y.mixed<File>().nullable().required('Choose a file first.') });

/** The parcel of every variant as a CSV file: download it, fill it in, bring it back. */
export function ParcelFile({ onSaved, onClose }: Readonly<{ onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const [result, setResult] = useState<ParcelResult | null>(null);
  const form = useSchemaForm(fileSchema, {
    defaultValues: { csv: null as File | null },
    onSubmit: async ({ csv }) => {
      setResult(await request<ParcelResult>(`${api}/parcels`, { method: 'POST', body: { csv: await csv.text() } }));
      onSaved();
    },
  });
  return (
    <FormDialog title="Parcel sizes" submitLabel="Read the file" form={form} onClose={onClose}
      description="Weight and size of every variant, for shipping. Download the file, fill it in with any spreadsheet program and choose it here. An empty cell leaves what is there.">
      <Link href={`${api}/parcels`} download sx={{ alignSelf: 'flex-start' }}>Download the file</Link>
      <FormField<File | null> name="csv">
        {({ value, onChange, inputRef, error }) => (
          <>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Button component="label" variant="outlined" color="inherit">
                Choose a CSV file
                <input hidden type="file" accept=".csv,text/csv" aria-label="CSV file" ref={inputRef} onChange={(e) => {
                  onChange(e.target.files?.[0] ?? null);
                  setResult(null);
                }} />
              </Button>
              {value && <Typography variant="body2" noWrap>{value.name}</Typography>}
            </Stack>
            {error && <Typography variant="caption" color="error" role="alert">{error}</Typography>}
          </>
        )}
      </FormField>
      {result && <Outcome result={result} />}
    </FormDialog>
  );
}
