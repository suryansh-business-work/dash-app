/** The form of a test case: its details, and its steps as rows of "what to do" and "what should happen". */
import {
  type Field, FieldInput, FormDialog, FormRecordInput, FormRows, FormStaff, FormText, moduleApi, notifySuccess, type PortalRecord, recordApi, request, useChoices, usePortal,
  useSchemaForm, t,
} from '@dashapp/platform-ui';
import { More } from './common.tsx';
import { caseSchema } from './schemas.ts';

type Value = Parameters<typeof FieldInput>[0]['value'];
export type Step = { action: string; expected: string };

const NEW_STEP: Step = { action: '', expected: '' };
const LISTS = ['tags', 'file', 'multiselect'];

/** What the form shows for a stored (or default) value. */
export function toForm(field: Field, stored: unknown): Value {
  if (field.type === 'boolean') return stored === true;
  if (LISTS.includes(field.type)) return Array.isArray(stored) ? stored as string[] : [];
  return stored === null || stored === undefined ? '' : String(stored);
}

/** The steps as a case keeps them: one per line, `Press Pay => The receipt opens`. */
export const stepsText = (steps: readonly Step[]): string => {
  const line = (text: string) => text.split(/\s+/).join(' ').trim();
  return steps.map((s) => [line(s.action), line(s.expected)]).filter(([a, e]) => a || e).map(([a, e]) => (e ? `${a} => ${e}` : a)).join('\n');
};

const BELONGS = ['suite', 'caseType', 'stage', 'area', 'environment'];
const PLANNING = ['assignee', 'dueDate', 'estimateMinutes', 'tags'];

/** `start` is what a new case begins with (the project in view). */
export function CaseDialog({ record, steps: first = [], start = {}, onSaved, onClose }: Readonly<{
  record?: PortalRecord; steps?: readonly Step[]; start?: Record<string, unknown>; onSaved: (saved: PortalRecord) => void; onClose: () => void;
}>) {
  const { definition, org } = usePortal();
  const fields = definition.modules.find((m) => m.id === 'cases')!.fields.filter((f) => f.key !== 'steps');
  // A new case starts in the first column of the board, whichever the organization made that.
  const fresh: Record<string, unknown> = { stage: useChoices('cases', 'stage').initial(''), ...start };
  const form = useSchemaForm(caseSchema(fields), {
    defaultValues: {
      ...Object.fromEntries(fields.map((f) => [f.key, toForm(f, record ? record.values[f.key] : fresh[f.key] ?? f.defaultValue)])),
      steps: first.length > 0 ? [...first] : [NEW_STEP],
    },
    onSubmit: async (checked) => {
      const { steps, ...typed } = checked as { steps: Step[] };
      const values = { ...typed, steps: stepsText(steps) || null };
      const saved = await request<PortalRecord>(record ? recordApi(org.slug, 'cases', record.id) : moduleApi(org.slug, 'cases'), {
        method: record ? 'PUT' : 'POST', body: record ? { version: record.version, values } : { values },
      });
      notifySuccess('Test case saved.');
      onSaved(saved);
    },
  });

  const input = (field: Field) => (field.key === 'assignee'
    ? <FormStaff key={field.key} name="assignee" label="Assignee (optional)" />
    : <FormRecordInput key={field.key} field={field} module="cases" link={record?.refs?.[field.key]} />);
  const needed = fields.filter((f) => f.required);
  const grouped = (keys: readonly string[]) => fields.filter((f) => !f.required && keys.includes(f.key)).map(input);
  const others = fields.filter((f) => !f.required && !BELONGS.includes(f.key) && !PLANNING.includes(f.key));
  return (
    <FormDialog form={form} title={record ? 'Edit test case' : 'New test case'} maxWidth="md" submitLabel="Save case" onClose={onClose}>
      {needed.map(input)}
      <FormRows name="steps" label="Steps" newRow={() => NEW_STEP} rowTitle={(_, i) => `Step ${i + 1}`} addLabel="Add step" max={100} reorderable>
        {(nameOf) => (
          <>
            <FormText name={nameOf('action')} label="What to do" sx={{ mb: 1 }} />
            <FormText name={nameOf('expected')} label="What should happen" />
          </>
        )}
      </FormRows>
      <More title={t('Where it belongs')}>{grouped(BELONGS)}</More>
      <More title={t('Planning')}>{grouped(PLANNING)}</More>
      <More title={t('More options')}>{others.map(input)}</More>
    </FormDialog>
  );
}
