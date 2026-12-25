/**
 * CRM › Call workflows: the steps an AI call follows (start, say, ask, read data, check, act, end) with where each step
 * goes next. Every active workflow is read out to the AI voice agent on an AI call (or the one picked); Preview shows
 * the exact words the agent gets for one lead.
 */
import {
  errorMessage, FormDialog, FormSwitch, FormText, Loading, notifyError, notifySuccess, Problem, StatusChip, useApi, useConfirm, usePortal,
  useSchemaForm, y,
} from '@dashapp/platform-ui';
import AccountTreeOutlined from '@mui/icons-material/AccountTreeOutlined';
import AddIcon from '@mui/icons-material/Add';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { crmPath } from '../api.ts';
import {
  blankStep, deleteWorkflow, previewWorkflow, saveWorkflow, STEP_KINDS, workflowSchema, type CallWorkflow, type Step, type WorkflowValues,
} from '../leads/detail/callingApi.ts';
import { listLeads, type LeadRow } from '../leads/api.ts';
import { WorkflowCanvas } from './WorkflowCanvas.tsx';

const kindLabel = (k: string) => STEP_KINDS.find((s) => s.value === k)?.label ?? k;

export function CallWorkflows(_props: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const list = useApi<{ workflows: CallWorkflow[] }>(`${crmPath(org.slug)}/call-workflows`);
  const [editing, setEditing] = useState<CallWorkflow | null | 'new'>(null);
  const [previewing, setPreviewing] = useState<CallWorkflow | null>(null);

  const remove = async (w: CallWorkflow) => {
    if (!await confirm({ title: 'Delete workflow', message: `Delete "${w.name}"? AI calls stop following it.`, confirmLabel: 'Delete', destructive: true })) return;
    try {
      await deleteWorkflow(org.slug, w.id);
      notifySuccess('Workflow deleted');
      list.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };

  const body = list.error && !list.data
    ? <Problem error={list.error} retry={list.reload} />
    : !list.data
      ? <Loading />
      : list.data.workflows.length === 0
        ? <Typography color="text.secondary">No workflows yet. Add one to guide what the AI says and asks on a call.</Typography>
        : list.data.workflows.map((w) => (
          <Paper key={w.id} variant="outlined" sx={{ p: 1.5 }}>
            <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: { sm: 'center' } }}>
              <Box sx={{ flexGrow: 1 }}>
                <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                  <Typography variant="subtitle1" sx={{ fontWeight: 700 }}>{w.name}</Typography>
                  <StatusChip label={w.active ? 'Active' : 'Inactive'} tone={w.active ? 'good' : 'neutral'} />
                </Stack>
                <Typography variant="body2" color="text.secondary">{w.entry}</Typography>
                <Typography variant="caption" color="text.secondary">{w.steps.map((s) => kindLabel(s.kind)).join(' → ')}</Typography>
              </Box>
              <Stack direction="row" spacing={1}>
                <Button size="small" onClick={() => setPreviewing(w)}>Preview</Button>
                <Button size="small" onClick={() => setEditing(w)}>Edit</Button>
                <Button size="small" color="error" onClick={() => void remove(w)}>Delete</Button>
              </Stack>
            </Stack>
          </Paper>
        ));

  return (
    <Stack spacing={2.5}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <AccountTreeOutlined color="primary" />
        <Typography component="h1" variant="h1" sx={{ flexGrow: 1 }}>Call workflows</Typography>
        <Button variant="contained" startIcon={<AddIcon />} onClick={() => setEditing('new')}>Add workflow</Button>
      </Stack>
      <Typography variant="body2" color="text.secondary">
        The steps an AI call follows. Active workflows are read out to the AI voice agent with the lead&apos;s data; only an owner or admin changes them.
      </Typography>
      {body}
      {editing && (
        <WorkflowDialog
          workflow={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={() => { notifySuccess(editing === 'new' ? 'Workflow added' : 'Workflow saved'); setEditing(null); list.reload(); }}
        />
      )}
      {previewing && <PreviewDialog workflow={previewing} onClose={() => setPreviewing(null)} />}
    </Stack>
  );
}

/** Create or change one workflow, its steps on a canvas. */
export function WorkflowDialog({ workflow, onClose, onSaved }: Readonly<{ workflow: CallWorkflow | null; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(workflowSchema, {
    defaultValues: {
      name: workflow?.name ?? '', description: workflow?.description ?? '', entry: workflow?.entry ?? '', active: workflow?.active ?? true,
      steps: workflow?.steps ?? [{ ...blankStep(1), id: 'start', kind: 'start' }],
    },
    onSubmit: async (v) => {
      await saveWorkflow(org.slug, workflow, v as WorkflowValues);
      onSaved();
    },
  });
  const steps = form.watch('steps') as Step[];
  return (
    <FormDialog title={workflow ? 'Edit workflow' : 'Add workflow'} submitLabel={workflow ? 'Save changes' : 'Add'} form={form} onClose={onClose} maxWidth="lg">
      <FormText name="name" label="Name" required autoFocus />
      <FormText name="description" label="Description" />
      <FormText name="entry" label="When the AI uses it" required multiline minRows={2} hint={'Such as "The lead wants to book a visit".'} />
      <FormSwitch name="active" label="Active" />
      <WorkflowCanvas steps={steps} errors={form.formState.errors.steps} onChange={(next) => form.setValue('steps', next, { shouldDirty: true, shouldValidate: form.formState.isSubmitted })} />
    </FormDialog>
  );
}

const findSchema = y.object({ search: y.string().trim().min(2, 'Type at least 2 letters of a lead').required('Type at least 2 letters of a lead') });

/** The words the AI voice agent gets for this workflow and one lead. */
export function PreviewDialog({ workflow, onClose }: Readonly<{ workflow: CallWorkflow; onClose: () => void }>) {
  const { org } = usePortal();
  const [leads, setLeads] = useState<LeadRow[] | null>(null);
  const [words, setWords] = useState<string | null>(null);
  const form = useSchemaForm(findSchema, {
    defaultValues: { search: '' },
    onSubmit: async ({ search }) => setLeads((await listLeads(org.slug, `?q=${encodeURIComponent(search)}&pageSize=5`)).items),
  });
  const show = async (lead: string) => {
    try {
      setWords((await previewWorkflow(org.slug, workflow.id, lead)).instructions);
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <FormDialog title={`Preview · ${workflow.name}`} submitLabel="Find lead" form={form} onClose={onClose} maxWidth="md">
      <FormText name="search" label="Lead" hint="The lead whose data fills the preview." />
      {leads?.length === 0 && <Typography variant="body2">No lead matches.</Typography>}
      {leads && leads.length > 0 && (
        <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
          {leads.map((l) => <Button key={l.id} size="small" variant="outlined" onClick={() => void show(l.id)}>{String(l.values.name ?? '') || 'Unnamed lead'}</Button>)}
        </Stack>
      )}
      {words !== null && (
        <Box component="pre" aria-label="What the AI gets" sx={{ whiteSpace: 'pre-wrap', fontFamily: 'monospace', fontSize: 13, bgcolor: 'action.hover', p: 1.5, borderRadius: 1, m: 0 }}>{words}</Box>
      )}
    </FormDialog>
  );
}
