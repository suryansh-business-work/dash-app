import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useState } from 'react';
import { t } from '../i18n/texts.ts';
import { ApiError, moduleApi, recordApi, request } from '../api.ts';
import { initialFormValues } from '../fields.ts';
import { FormScope } from '../forms/Form.tsx';
import { FormRecordInput } from '../forms/FormFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { formatDateTime } from '../format.ts';
import { theme } from '../theme.ts';
import type { Module, PortalRecord, SessionApp } from '../types.ts';
import { recordSchema } from './recordSchema.ts';
import { SourceChip } from './SourceChip.tsx';

type Props = Readonly<{
  org: string; module: Module; record: PortalRecord | null; apps: readonly SessionApp[];
  onSaved: (record: PortalRecord) => void; onClose: () => void;
  /** For a module written by its extension: the extension's route that takes a new record (`POST { values }`). */
  createUrl?: string;
  /** What a new record starts with, and the titles of the links in it. */
  start?: Pick<PortalRecord, 'values' | 'refs'>;
}>;

/** The newer record a 409 answer carries, if any. */
function conflictRecord(error: unknown): PortalRecord | null {
  if (!(error instanceof ApiError) || error.status !== 409) return null;
  const body = error.body as { current?: PortalRecord } | null;
  return body?.current ?? null;
}

/** Create or edit a record. The form is built from the module's fields and checked before it is sent. */
export function RecordDialog({ org, module, record, apps, onSaved, onClose, createUrl, start }: Props) {
  const fullScreen = useMediaQuery(theme.breakpoints.down('sm'), { noSsr: true });
  const [base, setBase] = useState(record);
  const [conflict, setConflict] = useState<PortalRecord | null>(null);
  const noun = module.singular.toLowerCase();
  const readOnly = module.writes === 'extension' && !(record === null && createUrl);

  const form = useSchemaForm(recordSchema(module.fields), {
    defaultValues: { ...initialFormValues(module.fields, record), ...(!record && start ? initialFormValues(module.fields.filter((f) => f.key in start.values), { values: start.values } as PortalRecord) : {}) },
    onSubmit: async (values) => {
      try {
        onSaved(base
          ? await request<PortalRecord>(recordApi(org, module.id, base.id), { method: 'PUT', body: { values, version: base.version } })
          : await request<PortalRecord>(createUrl ?? moduleApi(org, module.id), { method: 'POST', body: { values } }));
      } catch (error) {
        const current = conflictRecord(error);
        if (!current) throw error;
        setConflict(current);
      }
    },
  });

  /** Only offered while there is a conflict (the Reload button of its alert). */
  const reloadConflict = (current: PortalRecord) => {
    setBase(current);
    form.reset(initialFormValues(module.fields, current));
    setConflict(null);
  };

  return (
    <FormScope value={form}>
      <Dialog open onClose={form.busy ? undefined : onClose} fullWidth maxWidth="md" fullScreen={fullScreen} aria-labelledby="record-dialog-title">
        <form onSubmit={(event) => void (readOnly ? event.preventDefault() : form.submit(event))} noValidate>
          <DialogTitle id="record-dialog-title">
            {readOnly ? module.singular : base ? t('Edit {{record}}', { record: noun }) : t('New {{record}}', { record: noun })}
            {base && <SourceChip source={base.source} apps={apps} />}
          </DialogTitle>
          <DialogContent dividers>
            {conflict && (
              <Alert severity="warning" sx={{ mb: 1.5 }} action={<Button color="inherit" onClick={() => reloadConflict(conflict)}>{t('Reload')}</Button>}>
                {t('Someone else changed this record. Reload to see their version (your changes here will be lost).')}
              </Alert>
            )}
            {readOnly && <Alert severity="info" sx={{ mb: 1.5 }}>{t("These records change only through this portal's own actions.")}</Alert>}
            <Box component="fieldset" disabled={readOnly} sx={{ border: 0, m: 0, p: 0, minWidth: 0, display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' }, gap: 2.5, alignItems: 'start', pt: 0.5 }}>
              {module.fields.map((field) => (
                <Box key={field.key} sx={{ gridColumn: field.type === 'longtext' || field.type === 'file' ? '1 / -1' : undefined, minWidth: 0 }}>
                  <FormRecordInput field={field} org={org} module={module.id} link={(base ?? start)?.refs?.[field.key]} />
                </Box>
              ))}
            </Box>
            {form.problem && <Alert severity="error" sx={{ mt: 1.5 }}>{form.problem}</Alert>}
            {base && (
              <Typography variant="caption" component="p" sx={{ mt: 1.5 }}>
                {t('Created by {{creator}} on {{created}} · Last changed by {{editor}} on {{changed}} · Version {{version}}', { creator: base.createdBy, created: formatDateTime(base.createdAt), editor: base.updatedBy, changed: formatDateTime(base.updatedAt), version: base.version })}
              </Typography>
            )}
          </DialogContent>
          <DialogActions>
            <Button color="inherit" onClick={onClose} disabled={form.busy}>{readOnly ? t('Close') : t('Cancel')}</Button>
            {!readOnly && <Button type="submit" variant="contained" color="inherit" disabled={form.busy || (!!base && !form.changed)}>{form.busy ? t('Saving…') : t('Save')}</Button>}
          </DialogActions>
        </form>
      </Dialog>
    </FormScope>
  );
}
