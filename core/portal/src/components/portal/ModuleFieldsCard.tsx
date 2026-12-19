import Add from '@mui/icons-material/Add';
import DeleteOutline from '@mui/icons-material/DeleteOutlineOutlined';
import Edit from '@mui/icons-material/EditOutlined';
import { Alert, Box, Button, Card, CardContent, Chip, IconButton, Stack, Tooltip, Typography } from '@mui/material';
import { useState } from 'react';
import type { ModuleCustomization } from '../../../server/portals/types.ts';
import { isChoice, SYSTEM_KEYS, type ModuleDef, type ModuleField } from '../../../server/portals/types.ts';
import { api } from '../../api.ts';
import type { PortalState } from './api.ts';
import { FieldEditorDialog } from './FieldEditorDialog.tsx';

type Props = Readonly<{ module: ModuleDef; builtIn: ModuleDef; saved: ModuleCustomization; path: string; onSaved: (state: PortalState) => void }>;
type Editing = { field: ModuleField | null; builtIn: boolean } | null;

/** Customize one module for this app: add, edit or remove custom fields and edit the options of built-in choice fields. */
export function ModuleFieldsCard({ module, builtIn, saved, path, onSaved }: Props) {
  const [draft, setDraft] = useState<ModuleCustomization>(saved);
  const [editing, setEditing] = useState<Editing>(null);
  const [status, setStatus] = useState<{ ok: boolean; message: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved);
  const builtInFields = builtIn.fields.map((field) => (draft.options[field.key] ? { ...field, options: draft.options[field.key] } : field));
  const takenKeys = [...SYSTEM_KEYS, ...builtIn.fields.map((f) => f.key), ...draft.fields.map((f) => f.key)];

  const apply = (field: ModuleField) => {
    if (editing?.builtIn) setDraft({ ...draft, options: { ...draft.options, [field.key]: field.options ?? [] } });
    else if (editing?.field) setDraft({ ...draft, fields: draft.fields.map((f) => (f.key === field.key ? field : f)) });
    else setDraft({ ...draft, fields: [...draft.fields, field] });
    setEditing(null);
  };
  const remove = (field: ModuleField) => {
    if (window.confirm(`Remove “${field.label}”? Saved values stay in the records but are hidden.`)) setDraft({ ...draft, fields: draft.fields.filter((f) => f.key !== field.key) });
  };
  const save = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const fields = draft.fields.map(({ custom: _custom, ...field }) => field);
      onSaved(await api<PortalState>(`${path}/m/${module.id}/customization`, { method: 'PUT', body: { fields, options: draft.options } }));
      setStatus({ ok: true, message: 'Saved. Forms, tables, filters, indexes and charts now use these fields.' });
    } catch (error) {
      setStatus({ ok: false, message: error instanceof Error ? error.message : 'Save failed' });
    } finally {
      setBusy(false);
    }
  };

  const row = (field: ModuleField, custom: boolean) => (
    <Stack key={field.key} direction="row" spacing={1} sx={{ alignItems: 'center', py: 0.75, borderBottom: 1, borderColor: 'divider' }}>
      <Box sx={{ flexGrow: 1, minWidth: 0 }}>
        <Typography variant="body2" sx={{ fontWeight: 600 }}>{field.label}{field.required ? ' *' : ''}</Typography>
        <Typography variant="caption" color="text.secondary">{field.type}{isChoice(field) ? ` · ${field.options?.map((o) => o.label).join(', ')}` : ''}</Typography>
      </Box>
      <Chip size="small" variant="outlined" label={custom ? 'Custom' : 'Built-in'} />
      {(custom || isChoice(field)) && <Tooltip title={custom ? 'Edit field' : 'Edit options'}><IconButton aria-label={`Edit ${field.label}`} onClick={() => setEditing({ field, builtIn: !custom })}><Edit fontSize="small" /></IconButton></Tooltip>}
      {custom && <Tooltip title="Remove field"><IconButton aria-label={`Remove ${field.label}`} onClick={() => remove(field)}><DeleteOutline fontSize="small" /></IconButton></Tooltip>}
    </Stack>
  );

  return (
    <Card>
      <CardContent>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', mb: 1 }}>
          <Typography variant="h6" component="h3" sx={{ flexGrow: 1 }}>{module.name} fields</Typography>
          <Button variant="outlined" startIcon={<Add />} onClick={() => setEditing({ field: null, builtIn: false })} disabled={draft.fields.length >= 20}>Add field</Button>
        </Stack>
        {builtInFields.map((field) => row(field, false))}
        {draft.fields.map((field) => row(field, true))}
        {status && <Alert severity={status.ok ? 'success' : 'error'} sx={{ mt: 1.5 }}>{status.message}</Alert>}
        <Stack direction="row" spacing={1} sx={{ mt: 1.5 }}>
          <Button variant="contained" disabled={!dirty || busy} onClick={() => void save()}>{busy ? 'Saving…' : 'Save fields'}</Button>
          {dirty && <Button onClick={() => setDraft(saved)} disabled={busy}>Discard changes</Button>}
        </Stack>
      </CardContent>
      {editing && <FieldEditorDialog field={editing.field} builtIn={editing.builtIn} takenKeys={takenKeys} onSave={apply} onClose={() => setEditing(null)} />}
    </Card>
  );
}
