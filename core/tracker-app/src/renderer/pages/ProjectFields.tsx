import { useWatch, type FieldValues, type Path, type PathValue, type UseFormReturn } from 'react-hook-form';
import type { Project } from '../../shared/api.ts';
import { t } from '../../shared/texts.ts';
import { useApp } from '../bridge.tsx';
import { Field } from '../kit/form.tsx';

const nameOf = ({ name, client }: Project) => (client ? `${name} · ${client}` : name);

/** The project and, when it has open tasks, one of them. Another project starts again without a task. */
export function ProjectFields<In extends FieldValues & { project: string; task: string }, Out>({ form }: Readonly<{ form: UseFormReturn<In, unknown, Out> }>) {
  const { projects, defaultProject } = useApp();
  const [project, task] = ['project', 'task'] as [Path<In>, Path<In>];
  const chosen = useWatch({ control: form.control, name: project });
  const tasks = projects.find(({ id }) => id === chosen)?.tasks ?? [];
  const fallback = projects.find(({ id }) => id === defaultProject);
  return (
    <>
      <Field form={form} name={project} label={t('record.project')} hint={chosen || !fallback ? undefined : t('record.defaultProject', { project: nameOf(fallback) })} onChange={() => form.setValue(task, '' as PathValue<In, Path<In>>)} options={[{ value: '', label: t('record.noProject') }, ...projects.map((one) => ({ value: one.id, label: nameOf(one) }))]} />
      {tasks.length > 0 && <Field form={form} name={task} label={t('record.task')} options={[{ value: '', label: t('record.noTask') }, ...tasks.map(({ id, title, mine }) => ({ value: id, label: mine ? t('record.myTask', { title }) : title }))]} />}
    </>
  );
}
