/**
 * Which records of the other portals a key may use: portal by portal, read, or read and change. A key without any uses
 * none. It works as the owner or admin who saved this last, so it never may more than they may.
 */
import { FormDialog, type PortalRecord, t, useFormField, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import FormHelperText from '@mui/material/FormHelperText';
import FormLabel from '@mui/material/FormLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { accessOf, setKeyAccess, str, type ModelPortal, type RecordAccess } from './api.ts';
import { WithCatalogue } from './common.tsx';
import { accessSchema } from './schemas.ts';

/** A key's access in a table cell: "crm, hr (read and change)". */
export function accessText(key: PortalRecord): string {
  const parts = Object.entries(accessOf(key)).map(([portal, may]) => (may === 'write' ? t('{{portal}} (read and change)', { portal }) : portal));
  return parts.join(', ') || t('None');
}

function Portals({ portals, picked, onChange }: Readonly<{ portals: ModelPortal[]; picked: RecordAccess; onChange: (access: RecordAccess) => void }>) {
  const set = (portal: string, may: string) => {
    const { [portal]: _, ...rest } = picked;
    onChange(may ? { ...rest, [portal]: may as 'read' | 'write' } : rest);
  };
  const named = (id: string) => portals.find((p) => p.id === id)?.name ?? id;
  const left = portals.filter((p) => !(p.id in picked) && p.modules.length > 0);
  return (
    <Stack spacing={1.5} sx={{ mt: 1.5 }}>
      {Object.entries(picked).sort(([a], [b]) => named(a).localeCompare(named(b))).map(([id, may]) => (
        <TextField key={id} select size="small" fullWidth label={named(id)} value={may} onChange={(e) => set(id, e.target.value)}>
          <MenuItem value="read">{t('Read')}</MenuItem>
          <MenuItem value="write">{t('Read and change')}</MenuItem>
          <MenuItem value="">{t('Take access away')}</MenuItem>
        </TextField>
      ))}
      <TextField select size="small" fullWidth label={t('Add a portal')} value="" onChange={(e) => set(e.target.value, 'read')} disabled={left.length === 0}>
        {left.map((p) => <MenuItem key={p.id} value={p.id}>{p.name}</MenuItem>)}
      </TextField>
    </Stack>
  );
}

/** The form's `records`. */
export function RecordAccessPicker() {
  const { value, onChange, error } = useFormField<RecordAccess>('records');
  return (
    <Box component="fieldset" sx={{ border: 0, p: 0, m: 0 }}>
      <FormLabel component="legend">{t('Records it may use')}</FormLabel>
      <Typography variant="caption" color="text.secondary" component="div">
        {t('The key works as you: it sees and changes what you may, without private fields. It cannot delete. When you are no longer an owner or admin, this stops.')}
      </Typography>
      <WithCatalogue>{(c) => <Portals portals={c.model} picked={value} onChange={onChange} />}</WithCatalogue>
      {error && <FormHelperText error>{error}</FormHelperText>}
    </Box>
  );
}

/** Changes the access of a key that is in use; it counts from the next call. */
export function AccessDialog({ apiKey, onClose, onDone }: Readonly<{ apiKey: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(accessSchema, {
    defaultValues: { records: accessOf(apiKey) },
    onSubmit: async ({ records }) => {
      await setKeyAccess(org.slug, apiKey.id, { records, version: apiKey.version });
      onDone();
    },
  });
  return (
    <FormDialog
      title={t('Records for “{{name}}”', { name: str(apiKey.values.name) })} description={t('What you save counts from the next call of the key.')}
      submitLabel={t('Save')} busyLabel={t('Saving…')} onClose={onClose} form={form}
    >
      <RecordAccessPicker />
    </FormDialog>
  );
}
