/**
 * Lead import, export and "Fill with AI": a file (.xlsx, .xls or .csv) is read on the server, its columns are matched
 * to the import fields
 * (the person can change them; required fields must be mapped), each row is created like the lead form creates one,
 * and the result lists an error per row. The template and the export download as Excel; Fill with AI reads pasted
 * text into rows to fix in a grid and create at once.
 */
import { Loaded, orgApi, request, ScrollBox, SectionHeader, UrlTabs, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { crmPath } from '../../api.ts';
import { Loading, Problem } from '../../common.tsx';

export type ImportField = { key: string; label: string; required: boolean; aliases: string[] };
export type Sheet = { sheet: string; headers: string[]; rows: string[][]; total: number; truncated: boolean };
export type ImportResult = { inserted: number; updated?: number; failed: number; errors: Array<{ row: number; message: string }>; ids: string[] };
type Row = Record<string, string>;

const norm = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

/** Matches each header to a field by its key, label or another usual name; each field once. */
export function autoMap(headers: string[], fields: ImportField[]): Record<number, string> {
  const out: Record<number, string> = {};
  const used = new Set<string>();
  headers.forEach((h, i) => {
    const n = norm(h);
    const f = fields.find((x) => !used.has(x.key) && (norm(x.key) === n || norm(x.label) === n || x.aliases.some((a) => norm(a) === n)));
    if (n && f) {
      out[i] = f.key;
      used.add(f.key);
    }
  });
  return out;
}

/** The required fields no column fills. */
export const missingRequired = (map: Record<number, string>, fields: ImportField[]) =>
  fields.filter((f) => f.required && !Object.values(map).includes(f.key)).map((f) => f.label);

export const mappedRows = (sheet: Sheet, map: Record<number, string>): Row[] =>
  sheet.rows.map((r) => Object.fromEntries(Object.entries(map).filter(([, f]) => f).map(([i, f]) => [f, r[Number(i)] ?? ''])));

type Mode = 'create' | 'update' | 'both';
const MODES: Record<Mode, string> = { create: 'Add new ones only', update: 'Change the ones that are here', both: 'Add new ones and change the ones here' };
/** How a row finds the record it changes. */
const FOUND_BY: Record<string, string> = { leads: 'phone, email or website', contacts: 'email', companies: 'website or name', deals: 'name and company' };

const importRows = (org: string, rows: Row[], firstRow = 2, module = 'leads', mode: Mode = 'create') => request<ImportResult>(`${crmPath(org)}/${module === 'leads' ? 'leads/import' : `import/${module}`}`, { method: 'POST', body: { rows, firstRow, ...(mode === 'create' ? {} : { mode }) } });

async function inspect(org: string, file: File): Promise<Sheet> {
  const body = new FormData();
  body.append('file', file);
  const res = await fetch(`${orgApi(org)}/sheets/inspect`, { method: 'POST', body, headers: { 'x-portal-request': '1', accept: 'application/json' } });
  const data = (await res.json().catch(() => ({}))) as Sheet & { error?: string; fields?: Record<string, string> };
  if (!res.ok) throw new Error(data.fields?.file ?? data.error ?? 'The file could not be read.');
  return data;
}

function Result({ r, onAgain, what = 'leads' }: Readonly<{ r: ImportResult; onAgain: () => void; what?: string }>) {
  return (
    <Stack spacing={1} aria-label="Import result">
      <Alert severity={r.failed === 0 ? 'success' : r.inserted + (r.updated ?? 0) === 0 ? 'error' : 'warning'}>Imported {r.inserted} {what}.{r.updated ? ` ${r.updated} changed.` : ''} {r.failed} rows failed.</Alert>
      {r.errors.length > 0 && (
        <ScrollBox label="Row errors">
          <Table size="small" aria-label="Row errors">
            <TableHead><TableRow><TableCell>Row</TableCell><TableCell>Problem</TableCell></TableRow></TableHead>
            <TableBody>{r.errors.map((e) => <TableRow key={`${e.row}-${e.message}`}><TableCell>{e.row}</TableCell><TableCell>{e.message}</TableCell></TableRow>)}</TableBody>
          </Table>
        </ScrollBox>
      )}
      <Button onClick={onAgain} sx={{ alignSelf: 'flex-start' }}>Import another</Button>
    </Stack>
  );
}

/** `module`: what the rows become; leads can also be taken out again here. */
export function FileImport({ fields, module = 'leads', onSaved }: Readonly<{ fields: ImportField[]; module?: string; onSaved?: () => void }>) {
  const { org } = usePortal();
  const [step, setStep] = useState<'file' | 'map' | 'done'>('file');
  const [sheet, setSheet] = useState<Sheet | null>(null);
  const [map, setMap] = useState<Record<number, string>>({});
  const [mode, setMode] = useState<Mode>('create');
  const [result, setResult] = useState<ImportResult | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const base = `${crmPath(org.slug)}/leads`;
  const leads = module === 'leads';

  const pickFile = async (file: File | undefined) => {
    if (!file) return;
    if (!/\.(xlsx|xls|csv)$/i.test(file.name)) { setError('Use an .xlsx, .xls or .csv file.'); return; }
    setBusy(true);
    setError('');
    try {
      const s = await inspect(org.slug, file);
      if (s.rows.length === 0) throw new Error('The file has no rows to import.');
      setSheet(s);
      setMap(autoMap(s.headers, fields));
      setStep('map');
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  // A row that only changes a record may leave out what the record has.
  const missing = mode === 'update' ? [] : missingRequired(map, fields);
  const run = async () => {
    setBusy(true);
    setError('');
    try {
      setResult(await importRows(org.slug, mappedRows(sheet!, map), 2, module, mode));
      onSaved?.();
      setStep('done');
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Stack spacing={2}>
      <Typography variant="overline">Step {step === 'file' ? 1 : step === 'map' ? 2 : 3} of 3: {step === 'file' ? 'File' : step === 'map' ? 'Match columns' : 'Done'}</Typography>
      {error && <Alert severity="error">{error}</Alert>}
      {step === 'file' && (
        <Stack spacing={1} direction={{ xs: 'column', sm: 'row' }}>
          <Button variant="contained" component="label" disabled={busy}>
            {busy ? 'Reading…' : 'Choose a file'}
            <input hidden type="file" accept=".xlsx,.xls,.csv" aria-label={leads ? 'Lead file' : 'File'} onChange={(e) => void pickFile(e.target.files?.[0])} />
          </Button>
          <Button href={leads ? `${base}/import-template` : `${crmPath(org.slug)}/import/${module}/template`}>Download template</Button>
          {leads && <Button href={`${base}/export?format=xlsx`}>Export leads to Excel</Button>}
          {leads && <Button href={`${base}/export?format=csv`}>Export as CSV</Button>}
        </Stack>
      )}
      {step === 'map' && sheet && (
        <Stack spacing={1}>
          <Typography>{sheet.rows.length} rows in “{sheet.sheet}”.{sheet.truncated ? ' Only the first rows were read.' : ''}</Typography>
          <ScrollBox label="Column matches">
            <Table size="small" aria-label="Column matches">
              <TableHead><TableRow><TableCell>Column</TableCell><TableCell>First value</TableCell><TableCell>Fills</TableCell></TableRow></TableHead>
              <TableBody>
                {sheet.headers.map((h, i) => (
                  <TableRow key={`${h}-${i}`}>
                    <TableCell>{h || `Column ${i + 1}`}</TableCell>
                    <TableCell>{sheet.rows[0]?.[i] ?? ''}</TableCell>
                    <TableCell>
                      <TextField select size="small" label={`Field for ${h || `column ${i + 1}`}`} value={map[i] ?? ''} sx={{ minWidth: 200 }}
                        onChange={(e) => setMap((m) => { const next = { ...m }; if (e.target.value) next[i] = e.target.value; else delete next[i]; return next; })}>
                        <MenuItem value="">Skip this column</MenuItem>
                        {fields.map((f) => <MenuItem key={f.key} value={f.key} disabled={Object.entries(map).some(([j, k]) => k === f.key && Number(j) !== i)}>{f.label}{f.required ? ' *' : ''}</MenuItem>)}
                      </TextField>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
          <TextField select size="small" label="What to do" value={mode} onChange={(e) => setMode(e.target.value as Mode)} sx={{ maxWidth: 420 }}
            helperText={mode === 'create' ? undefined : `Found by ${FOUND_BY[module]}. Empty cells change nothing.`}>
            {Object.entries(MODES).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
          </TextField>
          {missing.length > 0 && <Alert severity="warning">Match a column to {missing.join(', ')} first.</Alert>}
          <Stack direction="row" spacing={1}>
            <Button onClick={() => { setStep('file'); setSheet(null); }}>Back</Button>
            <Button variant="contained" disabled={busy || missing.length > 0} onClick={() => void run()}>{busy ? 'Importing…' : `Import ${sheet.rows.length} rows`}</Button>
          </Stack>
        </Stack>
      )}
      {step === 'done' && result && <Result r={result} what={module} onAgain={() => { setStep('file'); setSheet(null); setResult(null); }} />}
    </Stack>
  );
}

const GRID = ['name', 'company', 'contactName', 'phone', 'email', 'city', 'leadType'] as const;

export function FillWithAi({ fields, onSaved }: Readonly<{ fields: ImportField[]; onSaved?: () => void }>) {
  const { org } = usePortal();
  const [text, setText] = useState('');
  const [rows, setRows] = useState<Row[] | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const label = (k: string) => fields.find((f) => f.key === k)?.label ?? k;
  const read = async () => {
    setBusy(true);
    setError('');
    setResult(null);
    try {
      const r = await request<{ records: Row[] }>(`${crmPath(org.slug)}/leads/parse`, { method: 'POST', body: { text } });
      setRows(r.records);
      if (r.records.length === 0) setError('The AI found no leads in this text.');
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  const create = async () => {
    setBusy(true);
    try {
      setResult(await importRows(org.slug, rows!, 1));
      onSaved?.();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Stack spacing={2}>
      <TextField label="Paste text" helperText="A list, a page or notes. The AI picks out the leads; nothing is saved until you create them." multiline minRows={5} value={text} onChange={(e) => setText(e.target.value)} slotProps={{ htmlInput: { maxLength: 20000 } }} />
      <Button variant="contained" sx={{ alignSelf: 'flex-start' }} disabled={busy || !text.trim()} onClick={() => void read()}>{busy && !rows ? 'Reading…' : 'Read with AI'}</Button>
      {error && <Alert severity="error">{error}</Alert>}
      {rows && rows.length > 0 && !result && (
        <Stack spacing={1}>
          <ScrollBox label="AI rows">
            <Table size="small" aria-label="AI rows">
              <TableHead><TableRow><TableCell>#</TableCell>{GRID.map((k) => <TableCell key={k}>{label(k)}</TableCell>)}<TableCell /></TableRow></TableHead>
              <TableBody>
                {rows.map((r, i) => (
                  <TableRow key={i}>
                    <TableCell>{i + 1}</TableCell>
                    {GRID.map((k) => (
                      <TableCell key={k}>
                        <TextField size="small" variant="standard" value={r[k] ?? ''} slotProps={{ htmlInput: { 'aria-label': `${label(k)} ${i + 1}` } }}
                          onChange={(e) => setRows((all) => all!.map((x, j) => (j === i ? { ...x, [k]: e.target.value } : x)))} />
                      </TableCell>
                    ))}
                    <TableCell><Button size="small" onClick={() => setRows((all) => all!.filter((_, j) => j !== i))}>Remove</Button></TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
          <Button variant="contained" sx={{ alignSelf: 'flex-start' }} disabled={busy} onClick={() => void create()}>Create {rows.length} leads</Button>
        </Stack>
      )}
      {result && <Result r={result} onAgain={() => { setRows(null); setResult(null); setText(''); }} />}
    </Stack>
  );
}

/** The import fields (the template's columns). */
export function useImportFields() {
  const { org } = usePortal();
  return useApi<{ fields: ImportField[]; maxRows: number }>(`${crmPath(org.slug)}/leads/import-fields`);
}

/** Companies, contacts or deals from a file. */
function RecordImport({ module }: Readonly<{ module: string }>) {
  const { org } = usePortal();
  const state = useApi<{ fields: ImportField[] }>(`${crmPath(org.slug)}/import/${module}`);
  return <Loaded state={state}>{(f) => <FileImport fields={f.fields} module={module} />}</Loaded>;
}

export function ImportPage({ title }: Readonly<{ title: string }>) {
  const f = useImportFields();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Bring leads, companies, contacts and deals in from a spreadsheet, or leads from text, and take leads out to Excel." />
      {f.error && !f.data && <Problem error={f.error} retry={f.reload} />}
      {f.loading && !f.data && <Loading />}
      {f.data && (
        <UrlTabs
          label="Import"
          items={[
            { value: 'file', label: 'Leads from a file', content: <FileImport fields={f.data.fields} /> },
            { value: 'ai', label: 'Fill with AI', content: <FillWithAi fields={f.data.fields} /> },
            ...[['companies', 'Companies'], ['contacts', 'Contacts'], ['deals', 'Deals']].map(([value, label]) => ({ value: value!, label: label!, content: <RecordImport key={value} module={value!} /> })),
          ]}
        />
      )}
    </Stack>
  );
}
