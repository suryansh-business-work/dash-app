import { Alert, Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, Typography } from '@mui/material';
import { useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import type { ModuleDef } from '../../../server/portals/types.ts';
import { api } from '../../api.ts';
import { formatDateTime } from '../../dates.tsx';
import { checkWith } from '../../forms/check.ts';
import { recordForm } from '../../forms/record.ts';
import { fieldErrors } from '../login/submitError.ts';
import { initialFormValues, type FormValues, type RecordView, type SecretView } from './api.ts';
import { FieldInput } from './FieldInput.tsx';

type Props = Readonly<{ module: ModuleDef; basePath: string; record: RecordView | null; onSaved: (record: RecordView) => void; onClose: () => void }>;

/** Create or edit a record. The form is built from the module's fields and checked with the server's own rules. */
export function RecordDialog({ module, basePath, record, onSaved, onClose }: Props) {
  const [status, setStatus] = useState<string | null>(null);
  const { control, handleSubmit, setError, formState: { errors, isSubmitting, isDirty } } = useForm<FormValues>({
    resolver: checkWith(recordForm(module.fields, record ? 'update' : 'create')),
    defaultValues: initialFormValues(module.fields, record),
  });

  // `values` are already normalized by the shared rules; the server validates them again.
  const save = handleSubmit(async (values) => {
    setStatus(null);
    try {
      const saved = record
        ? await api<RecordView>(`${basePath}/${record.id}`, { method: 'PUT', body: { version: record.version, values } })
        : await api<RecordView>(basePath, { method: 'POST', body: { values } });
      onSaved(saved);
    } catch (error) {
      if (!fieldErrors(error, module.fields.map((field) => field.key), setError)) setStatus(error instanceof Error ? error.message : 'Save failed');
    }
  });

  return (
    <Dialog open onClose={isSubmitting ? undefined : onClose} fullWidth maxWidth="md" aria-labelledby="record-title">
      <form onSubmit={(event) => void save(event)} noValidate>
        <DialogTitle id="record-title">{record ? `Edit ${module.singular.toLowerCase()}` : `New ${module.singular.toLowerCase()}`}</DialogTitle>
        <DialogContent dividers>
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 2, alignItems: 'start' }}>
            {module.fields.map((field) => (
              <Box key={field.key} sx={{ gridColumn: field.type === 'longtext' ? '1 / -1' : undefined }}>
                <Controller
                  name={field.key} control={control}
                  render={({ field: input }) => (
                    <FieldInput field={field} inputRef={input.ref} value={input.value} onChange={input.onChange} error={errors[field.key]?.message}
                      saved={field.type === 'secret' ? (record?.values[field.key] as SecretView | undefined) : undefined} />
                  )}
                />
              </Box>
            ))}
          </Box>
          {status && <Alert severity="error" sx={{ mt: 2 }}>{status}</Alert>}
          {record && (
            <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mt: 2 }}>
              Created by {record.createdBy} on {formatDateTime(record.createdAt)} · Last changed by {record.updatedBy} on {formatDateTime(record.updatedAt)} · Version {record.version}
            </Typography>
          )}
        </DialogContent>
        <DialogActions>
          <Button onClick={onClose} disabled={isSubmitting}>Cancel</Button>
          <Button type="submit" variant="contained" disabled={isSubmitting || (!!record && !isDirty)}>{isSubmitting ? 'Saving…' : 'Save'}</Button>
        </DialogActions>
      </form>
    </Dialog>
  );
}
