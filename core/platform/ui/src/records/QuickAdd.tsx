import { moduleApi, request } from '../api.ts';
import { initialFormValues } from '../fields.ts';
import { FormRecordInput } from '../forms/FormFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { recordsChanged } from '../engine/happened.ts';
import { t } from '../i18n/texts.ts';
import { FormDialog } from '../kit/FormDialog.tsx';
import type { Field, Module, PortalRecord } from '../types.ts';
import { CrmPick } from './CrmPick.tsx';
import { recordSchema } from './recordSchema.ts';

type Props = Readonly<{
  org: string; module: Module; onAdded: (record: PortalRecord) => void; onClose: () => void;
  /** What was typed in the list before "Add" was chosen. */
  title?: string;
  /** Values the list it is added from asks for (`active`, the branch of a table). */
  preset?: Record<string, string>;
}>;

/** What a new record cannot do without, what names it and how to reach the person. */
export function quickFields(module: Module): Field[] {
  return module.fields.filter((field) => field.required || field.key === module.titleField || field.key === 'email' || field.key === 'phone' || field.fromCrm);
}

/** Makes a record from its few needed fields, from inside another form; the rest can be filled on the module's page. */
export function QuickAdd({ org, module, title, preset = {}, onAdded, onClose }: Props) {
  const fields = quickFields(module);
  const noun = module.singular.toLowerCase();
  const form = useSchemaForm(recordSchema(fields), {
    defaultValues: { ...initialFormValues(fields, null), ...(title ? { [module.titleField]: title } : {}) },
    onSubmit: async (values) => {
      const asked = Object.fromEntries(module.fields.filter((f) => f.key in preset).map((f) => [f.key, f.type === 'boolean' ? preset[f.key] === 'true' : preset[f.key]]));
      const made = await request<PortalRecord>(moduleApi(org, module.id), { method: 'POST', body: { values: { ...values, ...asked } } });
      recordsChanged(module.id);
      onAdded(made);
    },
  });
  return (
    <FormDialog form={form} title={t('New {{record}}', { record: noun })} submitLabel={t('Add')} onClose={onClose}>
      <CrmPick module={module} form={form} />
      {fields.filter((field) => !field.fromCrm).map((field) => <FormRecordInput key={field.key} field={field} org={org} module={module.id} />)}
    </FormDialog>
  );
}
