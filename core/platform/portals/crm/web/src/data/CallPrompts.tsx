/**
 * CRM › Call prompts ("Static Content"): reusable context blocks an AI call speaks in, also shown on the lead page
 * for their lead type.
 */
import {
  type DataColumn, DataTable, formatDateTime, FormDialog, FormSelect, FormSwitch, FormText, notifyError, notifySuccess, StatusChip, type TableQuery, useChoices, useConfirm,
  usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import AddIcon from '@mui/icons-material/Add';
import DeleteOutlineIcon from '@mui/icons-material/DeleteOutlineOutlined';
import EditOutlinedIcon from '@mui/icons-material/EditOutlined';
import SmartToyOutlinedIcon from '@mui/icons-material/SmartToyOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useRef, useState } from 'react';
import { callPromptSchema } from '../schemas.ts';
import { createCallPrompt, deleteCallPrompt, listCallPrompts, PROMPTS_MODULE, updateCallPrompt, type CallPrompt } from './api.ts';

const ADD = 'Add Static Content';

export function CallPrompts(_props: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const languages = useChoices(PROMPTS_MODULE, 'language');
  const audiences = useChoices(PROMPTS_MODULE, 'audience');
  const refetch = useRef<(() => void) | null>(null);
  const [editing, setEditing] = useState<CallPrompt | null>(null);
  const [open, setOpen] = useState(false);

  const openCreate = () => { setEditing(null); setOpen(true); };
  const openEdit = useCallback((p: CallPrompt) => { setEditing(p); setOpen(true); }, []);

  const remove = useCallback(async (p: CallPrompt) => {
    const yes = await confirm({ title: 'Delete Static Content', message: `Delete "${p.name}"? This cannot be undone.`, confirmLabel: 'Delete', destructive: true });
    if (!yes) return;
    try {
      await deleteCallPrompt(org.slug, p);
      notifySuccess('Static content deleted');
      refetch.current?.();
    } catch (e) {
      notifyError(e instanceof Error ? e.message : 'Deleting failed');
    }
  }, [confirm, org.slug]);

  const columns = useMemo<DataColumn<CallPrompt>[]>(() => [
    {
      field: 'name', header: 'Name', hideable: false, minWidth: 220,
      render: (p) => (
        <Stack component="span" sx={{ lineHeight: 1.2 }}>
          <Typography variant="body2" component="span" sx={{ fontWeight: 700 }}>{p.name}</Typography>
          {p.description && <Typography variant="caption" component="span" color="text.secondary">{p.description}</Typography>}
        </Stack>
      ),
    },
    { field: 'language', header: 'Language', type: 'enum', options: languages.options, width: 150, render: (p) => languages.label(p.language) },
    { field: 'audience', header: 'For', type: 'enum', options: audiences.options, hidden: true, render: (p) => audiences.label(p.audience) },
    { field: 'active', header: 'Active', type: 'boolean', render: (p) => <StatusChip label={p.active ? 'Active' : 'Inactive'} tone={p.active ? 'good' : 'neutral'} /> },
    { field: 'createdAt', header: 'Created', type: 'date', render: (p) => formatDateTime(p.createdAt) },
    { field: 'updatedAt', header: 'Updated', type: 'date', hidden: true, filterable: false, render: (p) => formatDateTime(p.updatedAt) },
    {
      field: 'actions', header: 'Actions', type: 'actions', align: 'right',
      render: (p) => (
        <Stack direction="row" sx={{ justifyContent: 'flex-end' }}>
          <Tooltip title="Edit"><IconButton size="small" aria-label={`Edit ${p.name}`} onClick={(e) => { e.stopPropagation(); openEdit(p); }}><EditOutlinedIcon fontSize="small" /></IconButton></Tooltip>
          <Tooltip title="Delete"><IconButton size="small" color="error" aria-label={`Delete ${p.name}`} onClick={(e) => { e.stopPropagation(); void remove(p); }}><DeleteOutlineIcon fontSize="small" /></IconButton></Tooltip>
        </Stack>
      ),
    },
  ], [audiences, languages, openEdit, remove]);

  const fetchRows = useCallback((query: TableQuery, signal: AbortSignal) => listCallPrompts(org.slug, query, signal), [org.slug]);

  return (
    <Stack spacing={2.5}>
      <Box>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <SmartToyOutlinedIcon color="primary" />
          <Typography component="h1" variant="h1">Static Content</Typography>
        </Stack>
        <Typography variant="body2" color="text.secondary">
          Reusable context blocks the AI agent speaks in during an AI Call. Each one is also shown on the lead page for its lead type.
        </Typography>
      </Box>
      <DataTable<CallPrompt>
        tableId="crm-call-prompts"
        ariaLabel="Static Content"
        columns={columns}
        fetchRows={fetchRows}
        getRowId={(p) => p.id}
        rowLabel={(p) => p.name}
        onRowClick={openEdit}
        searchPlaceholder="Search name, description or context"
        emptyText={'No Static Content yet. Click "Add Static Content" to create your first AI Call prompt.'}
        refetchRef={refetch}
        toolbarActions={<Button size="small" variant="contained" startIcon={<AddIcon />} onClick={openCreate}>{ADD}</Button>}
      />
      {open && (
        <CallPromptDialog
          prompt={editing}
          onClose={() => setOpen(false)}
          onSaved={() => { setOpen(false); notifySuccess(editing ? 'Static content saved' : 'Static content added'); refetch.current?.(); }}
        />
      )}
    </Stack>
  );
}

/** Create or edit one prompt. */
export function CallPromptDialog({ prompt, onClose, onSaved }: Readonly<{ prompt: CallPrompt | null; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const languages = useChoices(PROMPTS_MODULE, 'language');
  const audiences = useChoices(PROMPTS_MODULE, 'audience');
  const form = useSchemaForm(callPromptSchema, {
    defaultValues: {
      name: prompt?.name ?? '',
      description: prompt?.description ?? '',
      language: prompt?.language ?? languages.initial('auto'),
      audience: prompt?.audience ?? audiences.initial('any'),
      script: prompt?.script ?? '',
      active: prompt?.active ?? true,
    },
    onSubmit: async (values) => {
      if (prompt) await updateCallPrompt(org.slug, prompt, values);
      else await createCallPrompt(org.slug, values);
      onSaved();
    },
  });
  return (
    <FormDialog title={prompt ? 'Edit Static Content' : ADD} submitLabel={prompt ? 'Save changes' : 'Add'} form={form} onClose={onClose}>
      <FormText name="name" label="Name" required autoFocus hint={'A short label, e.g. "Venue onboarding pitch"'} />
      <FormSelect name="language" label="Language" hint="Language the AI agent speaks" options={languages.offered(prompt?.language)} />
      <FormText name="script" label="Static content" required multiline minRows={6} hint="The context/script the AI agent uses on the call" />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="description" label="Description" hint="Optional — what this prompt is for" />
          <FormSelect name="audience" label="For" hint="The lead type whose lead page shows it" options={audiences.offered(prompt?.audience)} />
          <FormSwitch name="active" label="Active" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
