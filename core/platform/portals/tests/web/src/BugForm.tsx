/** The form of a bug written by hand. What the portal fills in itself (how often, how many people, the failing test) is not asked. */
import {
  type Field, FormDialog, FormRecordInput, FormStaff, moduleApi, notifySuccess, type PortalRecord, recordApi, recordSchema, request, useChoices, usePortal, useSchemaForm, t,
} from '@dashapp/platform-ui';
import { More } from './common.tsx';
import { toForm } from './CaseDialog.tsx';

/** Owned by the portal: shown on the bug's page, never typed. */
const OURS = ['found', 'testRun', 'testName', 'testKey', 'occurrences', 'people', 'lastSeenAt', 'ticket', 'ticketLink', 'ticketState', 'ticketAt'];

/** What tells somebody what went wrong. */
const REPORT = ['description', 'steps', 'evidence'];

export function BugForm({ record, start = {}, onSaved, onClose }: Readonly<{
  record?: PortalRecord; start?: Record<string, unknown>; onSaved: (saved: PortalRecord) => void; onClose: () => void;
}>) {
  const { definition, org } = usePortal();
  const fields = definition.modules.find((m) => m.id === 'bugs')!.fields.filter((f) => !OURS.includes(f.key));
  const fresh: Record<string, unknown> = { status: useChoices('bugs', 'status').initial('open'), severity: useChoices('bugs', 'severity').initial('medium'), ...start };
  const form = useSchemaForm(recordSchema(fields), {
    defaultValues: Object.fromEntries(fields.map((f: Field) => [f.key, toForm(f, record ? record.values[f.key] : fresh[f.key] ?? f.defaultValue)])),
    onSubmit: async (values) => {
      const saved = await request<PortalRecord>(record ? recordApi(org.slug, 'bugs', record.id) : moduleApi(org.slug, 'bugs'), {
        method: record ? 'PUT' : 'POST', body: record ? { version: record.version, values: { ...record.values, ...values } } : { values },
      });
      notifySuccess('Bug saved.');
      onSaved(saved);
    },
  });
  const input = (f: Field) => (f.key === 'assignee'
    ? <FormStaff key={f.key} name="assignee" label="Assignee (optional)" />
    : <FormRecordInput key={f.key} field={f} module="bugs" link={record?.refs?.[f.key]} />);
  return (
    <FormDialog form={form} title={record ? 'Edit bug' : 'New bug'} maxWidth="md" submitLabel="Save bug" onClose={onClose}>
      {fields.filter((f) => f.required).map(input)}
      <More title={t('What happened')} open>
        {fields.filter((f) => !f.required && REPORT.includes(f.key)).map(input)}
      </More>
      <More title={t('More options')}>
        {fields.filter((f) => !f.required && !REPORT.includes(f.key)).map(input)}
      </More>
    </FormDialog>
  );
}
