/** "New run": which cases, where, until when and who runs them. */
import {
  FormDate, FormDialog, FormField, FormSelect, FormStaff, FormText, listQuery, moduleApi, notifySuccess, orgApi, type PortalRecord, type RecordPage, request, useApi, useChoices,
  usePortal, useSchemaForm, withQuery, t,
} from '@dashapp/platform-ui';
import Autocomplete from '@mui/material/Autocomplete';
import TextField from '@mui/material/TextField';
import { textOf, type ManualRun } from './api.ts';
import { projectOptions, useProjects, type Option, More } from './common.tsx';
import { newRunSchema } from './schemas.ts';

const WHAT = [{ value: 'all', label: 'Every case of the project' }, { value: 'plan', label: 'The cases of a plan' }, { value: 'cases', label: 'Cases I choose' }];

/** The records of a module that belong to a project, by title; nothing until there is a project. */
function useOfProject(module: string, project: string, sort: string): PortalRecord[] {
  const { org } = usePortal();
  const query = listQuery({ filters: { project }, sort: { field: sort, dir: 'asc' }, page: 1, pageSize: 100 });
  return useApi<RecordPage>(project ? withQuery(moduleApi(org.slug, module), query) : null).data?.items ?? [];
}

/** Where a run is done, on what and until when. */
export function RunFields({ environments }: Readonly<{ environments: readonly Option[] }>) {
  return (
    <>
      <FormSelect name="environment" label="Environment" none="Not said" options={environments} />
      <FormText name="build" label="Version tested (optional)" />
      <FormDate name="dueDate" label="Due (optional)" />
    </>
  );
}

/** `again` is an earlier run whose failed and blocked cases are run once more. */
export function NewRunDialog({ project: first = '', again, onStarted, onClose }: Readonly<{
  project?: string; again?: PortalRecord; onStarted: (id: string) => void; onClose: () => void;
}>) {
  const { org } = usePortal();
  const environments = useChoices('manual-runs', 'environment');
  const projects = useProjects();
  const old = (key: string) => (again ? textOf(again, key) : '');
  const form = useSchemaForm(newRunSchema, {
    defaultValues: {
      name: again ? `${old('name')}, failed cases again`.slice(0, 200) : '', project: again ? old('project') : first, environment: old('environment'), build: '', dueDate: '', notes: '', assignee: '',
      what: 'all', plan: '', cases: [] as PortalRecord[],
    },
    onSubmit: async ({ what, plan, cases, ...run }) => {
      const started = await request<ManualRun>(`${orgApi(org.slug)}/manual-runs`, {
        method: 'POST', body: { ...run, plan: what === 'plan' ? plan : '', cases: what === 'cases' ? cases.map((c) => c.id) : [], failedOf: again?.id ?? '' },
      });
      notifySuccess('Run started.');
      onStarted(started.run.id);
    },
  });
  const [project, what] = form.watch(['project', 'what']);
  const plans = useOfProject('plans', project, 'name');
  const choices = useOfProject('cases', what === 'cases' ? project : '', 'title');

  return (
    <FormDialog
      form={form} title={again ? 'Run the failed cases again' : 'New manual run'} submitLabel="Start run" onClose={onClose}
      description="Every case goes in as it is now: later changes to it do not change this run."
    >
      <FormText name="name" label="Name" />
      {!again && (
        <>
          <FormSelect name="project" label="Project" options={projectOptions(projects.data?.items ?? [])} onChange={() => { form.setValue('plan', ''); form.setValue('cases', []); }} />
          <FormSelect name="what" label="What to run" options={WHAT} />
          {what === 'plan' && <FormSelect name="plan" label="Plan" options={plans.map((p) => ({ value: p.id, label: textOf(p, 'name') }))} />}
          {what === 'cases' && (
            <FormField<PortalRecord[]> name="cases">
              {({ value, onChange, onBlur, inputRef, error }) => (
                <Autocomplete
                  multiple options={choices} value={value} onChange={(_, next) => onChange(next)} onBlur={onBlur} getOptionLabel={(c) => textOf(c, 'title')} getOptionKey={(c) => c.id}
                  isOptionEqualToValue={(a, b) => a.id === b.id} filterSelectedOptions disableCloseOnSelect noOptionsText={project ? 'No cases' : 'Choose a project first'}
                  renderInput={(params) => <TextField {...params} inputRef={inputRef} label="Cases" error={Boolean(error)} helperText={error} />}
                />
              )}
            </FormField>
          )}
        </>
      )}
      <More title={t('Environment, version and due day')}>
        <RunFields environments={environments.offered(old('environment'))} />
      </More>
      <More title={t('Assignee and notes')}>
        <FormStaff name="assignee" label="Who runs every case (optional)" hint="Leave it empty to keep each case's own assignee." />
        <FormText name="notes" label="Notes (optional)" multiline minRows={2} />
      </More>
    </FormDialog>
  );
}
