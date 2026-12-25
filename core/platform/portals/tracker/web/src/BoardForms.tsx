/** The dialogs of the board: a task with everything about it, the columns of a project, a sprint, and what becomes of a finished one. */
import {
  type Field, FormCheckbox, FormDate, FormDialog, type FormOption, FormRecordInput, FormRows, FormSelect, FormStaff, FormText, initialFormValues, moduleApi, msg, notifySuccess, orgApi, type PortalRecord,
  recordApi, recordSchema, request, rules, t, tn, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import { More } from './common.tsx';
import type { Board, Column, Sprint } from './tickets.ts';

/** What the portal fills in itself; the board and the buttons change these. */
const OURS = ['key', 'status'];
const PEOPLE = ['assignee', 'reporter'];
const PLANNING = ['column', 'sprint', 'milestone', 'epic', 'points', 'estimateHours', 'dueDate'];

/** A new task, or everything about one. Sprint, milestone, epic and column are those of its project only. */
export function TaskForm({ board, record, start = {}, onSaved, onClose }: Readonly<{
  board: Board; record?: PortalRecord; start?: Record<string, unknown>; onSaved: (saved: PortalRecord) => void; onClose: () => void;
}>) {
  const { definition, org } = usePortal();
  const module = definition.modules.find((m) => m.id === 'tasks')!;
  const fields = module.fields.filter((f) => !OURS.includes(f.key) && f.key !== 'project');
  const own: Record<string, FormOption[]> = {
    column: board.columns.map((c) => ({ value: c.id, label: c.name })),
    sprint: board.sprints.filter((s) => s.status !== 'completed' || s.id === record?.values.sprint).map((s) => ({ value: s.id, label: s.name })),
    milestone: board.milestones.map((m) => ({ value: m.id, label: m.name })),
    epic: board.tasks.filter((x) => x.type === 'epic' && x.id !== record?.id).map((x) => ({ value: x.id, label: `${x.key} ${x.title}` })),
  };
  const form = useSchemaForm(recordSchema(fields), {
    defaultValues: { ...initialFormValues(fields, record ?? null), ...start },
    onSubmit: async (values) => {
      const all = { ...record?.values, status: record?.values.status ?? 'open', project: board.project, ...values };
      onSaved(record
        ? await request<PortalRecord>(recordApi(org.slug, 'tasks', record.id), { method: 'PUT', body: { version: record.version, values: all } })
        : await request<PortalRecord>(moduleApi(org.slug, 'tasks'), { method: 'POST', body: { values: all } }));
      notifySuccess(t('Task saved.'));
    },
  });
  const input = (f: Field) => {
    if (own[f.key]) return <FormSelect key={f.key} name={f.key} label={f.label} hint={f.help} options={own[f.key]} none={t('None')} />;
    return PEOPLE.includes(f.key) ? <FormStaff key={f.key} name={f.key} label={f.label} hint={f.help} /> : <FormRecordInput key={f.key} field={f} module="tasks" />;
  };
  const first = fields.filter((f) => f.required || f.key === module.titleField);
  const rest = fields.filter((f) => !first.includes(f));
  const planning = rest.filter((f) => PLANNING.includes(f.key));
  const people = rest.filter((f) => PEOPLE.includes(f.key));
  const other = rest.filter((f) => !planning.includes(f) && !people.includes(f));
  return (
    <FormDialog form={form} title={record ? t('Edit task') : t('New task')} maxWidth="md" submitLabel={t('Save')} onClose={onClose}>
      {first.map(input)}
      {people.length > 0 && <More title={t('People')}>{people.map(input)}</More>}
      {planning.length > 0 && <More title={t('Planning')}>{planning.map(input)}</More>}
      {other.length > 0 && <More title={t('More options')}>{other.map(input)}</More>}
    </FormDialog>
  );
}

const COLUMNS = y.object({ columns: y.array(y.object({ id: y.string().default(''), name: rules.text(60).required(msg('Give the column a name')), done: y.boolean().default(false) })).default([]) });

export function ColumnsForm({ project, columns, onSaved, onClose }: Readonly<{ project: string; columns: readonly Column[]; onSaved: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(COLUMNS, {
    defaultValues: { columns: columns.map(({ id, name, done }) => ({ id, name, done })) },
    onSubmit: async (values) => {
      await request(`${orgApi(org.slug)}/board/columns`, { method: 'POST', body: { project, ...values } });
      notifySuccess(t('Columns saved.'));
      onSaved();
    },
  });
  return (
    <FormDialog form={form} title={t('Columns of the board')} description={t('Tasks of a column you remove move to the first one that means the same.')} submitLabel={t('Save')} onClose={onClose}>
      <FormRows<Pick<Column, 'id' | 'name' | 'done'>> name="columns" label={t('Columns')} newRow={() => ({ id: '', name: '', done: false })} min={2} addLabel={t('Add a column')} rowTitle={(row) => row.name || t('New column')} reorderable>
        {(of) => <><FormText name={of('name')} label={t('Name')} /><FormCheckbox name={of('done')} label={t('Tasks here are done')} /></>}
      </FormRows>
    </FormDialog>
  );
}

const SPRINT = y.object({ name: rules.text(120).required(msg('Give the sprint a name')), startDate: rules.day(), endDate: rules.day(), goal: rules.text(2000) });

export function SprintForm({ project, sprint, onSaved, onClose }: Readonly<{ project: string; sprint?: Sprint; onSaved: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(SPRINT, {
    defaultValues: { name: sprint?.name ?? '', startDate: sprint?.startDate ?? '', endDate: sprint?.endDate ?? '', goal: sprint?.goal ?? '' },
    onSubmit: async (values) => {
      if (sprint) {
        const now = await request<PortalRecord>(recordApi(org.slug, 'sprints', sprint.id));
        await request(recordApi(org.slug, 'sprints', sprint.id), { method: 'PUT', body: { version: now.version, values: { ...now.values, ...values } } });
      } else {
        await request(moduleApi(org.slug, 'sprints'), { method: 'POST', body: { values: { ...values, project, status: 'planned' } } });
      }
      notifySuccess(t('Sprint saved.'));
      onSaved();
    },
  });
  return (
    <FormDialog form={form} title={sprint ? t('Edit sprint') : t('New sprint')} submitLabel={t('Save')} onClose={onClose}>
      <FormText name="name" label={t('Name')} />
      <FormDate name="startDate" label={t('Starts')} />
      <FormDate name="endDate" label={t('Ends')} />
      <FormText name="goal" label={t('Goal')} multiline minRows={2} />
    </FormDialog>
  );
}

/** Where the unfinished tasks of a sprint go. */
export function CompleteForm({ sprint, left, next, onSaved, onClose }: Readonly<{ sprint: Sprint; left: number; next: readonly Sprint[]; onSaved: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(y.object({ to: y.string().default('') }), {
    defaultValues: { to: next[0]?.id ?? '' },
    onSubmit: async (values) => {
      await request(`${orgApi(org.slug)}/sprints/${sprint.id}/complete`, { method: 'POST', body: values });
      notifySuccess(t('Sprint completed.'));
      onSaved();
    },
  });
  return (
    <FormDialog form={form} title={t('Complete {{sprint}}', { sprint: sprint.name })} description={left > 0 ? tn(left, '{{count}} task is not done.', '{{count}} tasks are not done.') : t('Everything in it is done.')} submitLabel={t('Complete')} onClose={onClose}>
      {left > 0 && <FormSelect name="to" label={t('Unfinished tasks go to')} options={next.map((s) => ({ value: s.id, label: s.name }))} none={t('The backlog')} />}
    </FormDialog>
  );
}
