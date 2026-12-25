/**
 * Any list from a CSV or Excel file (core/platform/README.md, "Importing a list"): the file is read on the server, the
 * person matches its columns to the fields, and a background job makes or changes a record per row. What could not go
 * in downloads from the job in the header.
 */
import UploadFile from '@mui/icons-material/UploadFileOutlined';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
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
import { ApiError, errorMessage, moduleApi, orgApi, request } from '../api.ts';
import { usePortal } from '../context.ts';
import { jobStarted } from '../engine/happened.ts';
import type { Job } from '../engine/jobs.ts';
import { notifySuccess } from '../feedback/notify.tsx';
import { numberText } from '../i18n/formats.ts';
import { t } from '../i18n/texts.ts';
import { FormDialog } from '../kit/FormDialog.tsx';
import { ScrollBox } from '../kit/ScrollBox.tsx';
import type { Field, Module } from '../types.ts';

type Sheet = { headers: string[]; rows: string[][]; total: number; truncated: boolean };
type Mode = 'create' | 'update' | 'both';
type Matches = Readonly<Record<number, string>>;

const plain = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
/** Other headers a column of this kind often has. */
const USUAL: Partial<Record<Field['type'], string[]>> = { email: ['mail', 'emailaddress'], phone: ['mobile', 'phonenumber', 'mobilenumber', 'contactnumber'], url: ['website', 'link'] };
const APART: ReadonlyArray<Field['type']> = ['text', 'email', 'phone', 'url', 'number'];

const fillable = (module: Module) => module.fields.filter((f) => f.type !== 'file');
const needed = (module: Module, f: Field) => !!f.required && (f.defaultValue ?? null) === null && f.key !== module.owner;

/** Matches each header to a field by its label, its key or a usual name; each field once. */
export function matchColumns(headers: readonly string[], fields: readonly Field[]): Matches {
  const out: Record<number, string> = {};
  const names = [(f: Field) => [f.label, f.key], (f: Field) => USUAL[f.type] ?? []];
  for (const of of names) {
    headers.forEach((header, i) => {
      const name = plain(header);
      const taken = Object.values(out);
      const field = name && !out[i] && fields.find((f) => !taken.includes(f.key) && of(f).some((n) => plain(n) === name));
      if (field) out[i] = field.key;
    });
  }
  return out;
}

/** The field that most likely says which record a row is: one no two records may share. */
const likely = (module: Module, matched: readonly string[]) =>
  (module.unique ?? []).find((set) => set.length === 1 && matched.includes(set[0]!))?.[0] ?? '';

function form(parts: Record<string, string | File>): FormData {
  const all = new FormData();
  for (const [name, part] of Object.entries(parts)) all.append(name, part);
  return all;
}

/** What the server says of the file itself, else of the call. */
const said = (e: unknown) => (e instanceof ApiError && e.fields.file) || errorMessage(e);

function ImportDialog({ module, onClose }: Readonly<{ module: Module; onClose: () => void }>) {
  const { org } = usePortal();
  const [file, setFile] = useState<File | null>(null);
  const [sheet, setSheet] = useState<Sheet | null>(null);
  const [problem, setProblem] = useState('');
  const [reading, setReading] = useState(false);
  const [match, setMatch] = useState<Matches>({});
  const [by, setBy] = useState('');
  const [mode, setMode] = useState<Mode>('both');
  const fields = fillable(module);
  const matched = Object.values(match);
  const key = matched.includes(by) ? by : '';
  const doing = key ? mode : 'create';
  const missing = doing === 'update' ? [] : fields.filter((f) => needed(module, f) && !matched.includes(f.key));
  const base = moduleApi(org.slug, module.id);
  const names = module.name.toLowerCase();
  const one = module.singular.toLowerCase();

  const pick = async (chosen: File | undefined) => {
    if (!chosen) return;
    setReading(true);
    setProblem('');
    setSheet(null);
    try {
      const read = await request<Sheet>(`${orgApi(org.slug)}/sheets/inspect?rows=3`, { method: 'POST', body: form({ file: chosen }) });
      if (read.total === 0) throw new Error(t('The file has no rows to import.'));
      const found = matchColumns(read.headers, fields);
      setFile(chosen);
      setSheet(read);
      setMatch(found);
      setBy(likely(module, Object.values(found)));
    } catch (e) {
      setProblem(said(e));
    } finally {
      setReading(false);
    }
  };

  const send = async () => {
    const how = JSON.stringify({ mode: doing, by: key, columns: match });
    const job = await request<Job>(`${base}/import`, { method: 'POST', body: form({ how, file: file! }) }).catch((e: unknown) => { throw new Error(said(e)); });
    jobStarted(job);
    notifySuccess(t('The import has started. It goes on when you leave this page; the header shows how far it is.'));
    onClose();
  };
  const fill = (column: number, field: string) => setMatch(({ [column]: _, ...rest }) => (field ? { ...rest, [column]: field } : rest));

  return (
    <FormDialog
      title={t('Import {{name}}', { name: names })} maxWidth="md" onClose={onClose} onSubmit={send}
      submitLabel={sheet ? t('Import {{count}} rows', { count: numberText(sheet.total) }) : t('Import')} busyLabel={t('Sending…')}
      disabled={!sheet || sheet.truncated || matched.length === 0 || missing.length > 0}
    >
      <Typography variant="body2" color="text.secondary">
        {t('Use an Excel or CSV file with one row for each {{record}} and the names of the columns in the first row.', { record: one })}{' '}
        <Link href={`${base}/import-sample`}>{t('Download a sample file')}</Link>
      </Typography>
      <Stack direction="row" sx={{ gap: 1.5, alignItems: 'center', flexWrap: 'wrap' }}>
        <Button component="label" variant={sheet ? 'outlined' : 'contained'} color="inherit" startIcon={<UploadFile />} disabled={reading}>
          {reading ? t('Reading…') : sheet ? t('Choose another file') : t('Choose a file')}
          <input hidden type="file" accept=".xlsx,.xls,.ods,.csv" aria-label={t('File to import')} onChange={(e) => { void pick(e.target.files?.[0]); e.target.value = ''; }} />
        </Button>
        {sheet && <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{t('{{file}}, {{count}} rows', { file: file!.name, count: numberText(sheet.total) })}</Typography>}
      </Stack>
      {problem && <Alert severity="error">{problem}</Alert>}
      {sheet?.truncated && <Alert severity="error">{t('Import at most {{count}} rows at once. Split the file.', { count: numberText(sheet.total) })}</Alert>}
      {sheet && (
        <>
          <ScrollBox label={t('Columns of the file')}>
            <Table size="small" aria-label={t('Columns of the file')}>
              <TableHead><TableRow><TableCell>{t('Column')}</TableCell><TableCell>{t('First value')}</TableCell><TableCell>{t('Fills')}</TableCell></TableRow></TableHead>
              <TableBody>
                {sheet.headers.map((header, i) => {
                  const name = header || t('Column {{number}}', { number: i + 1 });
                  return (
                    <TableRow key={i}>
                      <TableCell>{name}</TableCell>
                      <TableCell sx={{ maxWidth: 220, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{sheet.rows[0]?.[i]}</TableCell>
                      <TableCell>
                        <TextField select fullWidth value={match[i] ?? ''} onChange={(e) => fill(i, e.target.value)} sx={{ minWidth: 180 }} slotProps={{ select: { displayEmpty: true, SelectDisplayProps: { 'aria-label': t('What {{column}} fills', { column: name }) } } }}>
                          <MenuItem value="">{t('Leave this column out')}</MenuItem>
                          {fields.map((f) => <MenuItem key={f.key} value={f.key} disabled={matched.includes(f.key) && match[i] !== f.key}>{needed(module, f) ? t('{{field}} (needed)', { field: f.label }) : f.label}</MenuItem>)}
                        </TextField>
                      </TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          </ScrollBox>
          {missing.length > 0 && <Alert severity="warning">{t('Match a column to {{fields}} first.', { fields: missing.map((f) => f.label).join(', ') })}</Alert>}
          <TextField select label={t('A {{record}} is the same when it has the same', { record: one })} value={key} onChange={(e) => setBy(e.target.value)}>
            <MenuItem value="">{t('Nothing: every row is a new one')}</MenuItem>
            {fields.filter((f) => APART.includes(f.type) && matched.includes(f.key)).map((f) => <MenuItem key={f.key} value={f.key}>{f.label}</MenuItem>)}
          </TextField>
          {key && (
            <TextField select label={t('What to do with the rows')} value={mode} onChange={(e) => setMode(e.target.value as Mode)} helperText={t('An empty cell changes nothing.')}>
              <MenuItem value="both">{t('Change what is here and add the rest')}</MenuItem>
              <MenuItem value="create">{t('Only add what is not here yet')}</MenuItem>
              <MenuItem value="update">{t('Only change what is here')}</MenuItem>
            </TextField>
          )}
        </>
      )}
    </FormDialog>
  );
}

/** Opens the import of a list. Nothing for a list only the portal's own actions change, or for somebody who only reads. */
export function ImportButton({ module }: Readonly<{ module: Module }>) {
  const { org } = usePortal();
  const [open, setOpen] = useState(false);
  if (module.writes === 'extension' || org.limits?.readOnly) return null;
  return (
    <>
      <Button color="inherit" startIcon={<UploadFile />} onClick={() => setOpen(true)}>{t('Import')}</Button>
      {open && <ImportDialog module={module} onClose={() => setOpen(false)} />}
    </>
  );
}
