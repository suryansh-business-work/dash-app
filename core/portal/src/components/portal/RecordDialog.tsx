import { Alert, Box, Button, Stack, Typography } from '@mui/material';
import { useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import type { ModuleDef, ModuleField } from '../../../server/portals/types.ts';
import { api } from '../../api.ts';
import { formatDateTime } from '../../dates.tsx';
import { checkWith } from '../../forms/check.ts';
import { recordForm } from '../../forms/record.ts';
import { fieldErrors } from '../login/submitError.ts';
import { initialFormValues, type FormValues, type RecordView, type SecretView } from './api.ts';
import { FieldInput } from './FieldInput.tsx';
import { FormDrawer } from '../FormDrawer.tsx';
import { MoreFields } from '../MoreFields.tsx';

type Props = Readonly<{ module: ModuleDef; basePath: string; record: RecordView | null; onSaved: (record: RecordView) => void; onClose: () => void }>;

/** A long form shows the title and required fields first and folds the rest away by kind; a short one stays whole. */
function arrange({ fields, titleField }: ModuleDef): { main: ModuleField[]; groups: Array<[string, ModuleField[]]> } {
  if (fields.length < 6) return { main: fields, groups: [] };
  const main = fields.filter((field) => field.required || field.key === titleField);
  const groupOf = (field: ModuleField) => {
    if (field.type === 'date' || field.type === 'datetime') return 'Dates';
    return field.type === 'longtext' ? 'Notes' : 'More options';
  };
  const rest = fields.filter((field) => !main.includes(field));
  const groups = ['Dates', 'Notes', 'More options'].map((title): [string, ModuleField[]] => [title, rest.filter((field) => groupOf(field) === title)]);
  return { main, groups: groups.filter(([, inside]) => inside.length > 0) };
}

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

  const grid = (fields: ModuleField[]) => (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 2, alignItems: 'start' }}>
      {fields.map((field) => (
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
  );
  const { main, groups } = arrange(module);

  return (
    <FormDrawer
      title={record ? `Edit ${module.singular.toLowerCase()}` : `New ${module.singular.toLowerCase()}`} width="md" onClose={onClose}
      onSubmit={(event) => void save(event)} busy={isSubmitting} changed={isDirty}
      actions={<Button type="submit" variant="contained" disabled={isSubmitting || (!!record && !isDirty)}>{isSubmitting ? 'Saving…' : 'Save'}</Button>}
    >
      <Stack spacing={2}>
        {grid(main)}
        {groups.map(([title, fields]) => <MoreFields key={title} title={title}>{grid(fields)}</MoreFields>)}
        {status && <Alert severity="error">{status}</Alert>}
        {record && (
          <Typography variant="caption" color="text.secondary">
            Created by {record.createdBy} on {formatDateTime(record.createdAt)} · Last changed by {record.updatedBy} on {formatDateTime(record.updatedAt)} · Version {record.version}
          </Typography>
        )}
      </Stack>
    </FormDrawer>
  );
}
