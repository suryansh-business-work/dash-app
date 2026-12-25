/** The dialogs of the IT register: a record of one of its lists, handing something over, taking it back, and a step of a request. */
import {
  type Field, FormAutocomplete, FormDate, FormDialog, FormRecordInput, FormSelect, FormText, initialFormValues, moduleApi, notifySuccess, type PortalRecord, recordApi, recordSchema, request, rules, send,
  usePortal, useSchemaForm, y, t,
} from '@dashapp/platform-ui';
import { More } from './common.tsx';
import { itPath, useModule, usePeople, WORDS } from './it.ts';

/** What the portal fills in itself. */
const OURS = ['holder', 'used', 'status', 'requestedBy', 'decidedBy', 'decidedAt', 'decisionNote', 'doneBy', 'doneAt', 'doneNote'];
type Done = Readonly<{ onDone: () => void; onClose: () => void }>;

/** A new record of a list, or everything about one. */
export function RecordForm({ module: id, record, onDone, onClose }: Done & Readonly<{ module: string; record?: PortalRecord }>) {
  const { org } = usePortal();
  const module = useModule(id);
  const people = usePeople();
  const state = record && ['it-assets', 'it-licences'].includes(id);
  // The name of an access request is made from what is asked, and a new device or licence starts in its first state.
  const fields = module.fields.filter((f) => (f.key === 'status' ? state : !OURS.includes(f.key)) && !(id === 'it-access' && f.key === 'title'));
  const form = useSchemaForm(recordSchema(fields), {
    defaultValues: initialFormValues(fields, record ?? null),
    onSubmit: async (values) => {
      if (record) await request(recordApi(org.slug, id, record.id), { method: 'PUT', body: { version: record.version, values: { ...record.values, ...values } } });
      else await request(moduleApi(org.slug, id), { method: 'POST', body: { values } });
      notifySuccess('Saved.');
      onDone();
    },
  });
  const input = (f: Field) => (f.type === 'email'
    ? <FormAutocomplete key={f.key} name={f.key} label={f.label} hint={f.help} required={f.required} options={people} freeSolo />
    : <FormRecordInput key={f.key} field={f} module={id} />);
  // A long form starts with what it cannot be saved without.
  const first = fields.length < 6 ? fields : fields.filter((f) => f.required || f.key === module.titleField);
  const rest = fields.filter((f) => !first.includes(f));
  const dates = rest.filter((f) => f.type === 'date' || f.type === 'datetime');
  const other = rest.filter((f) => !dates.includes(f));
  return (
    <FormDialog form={form} title={record ? `Edit ${module.singular.toLowerCase()}` : `New ${module.singular.toLowerCase()}`} submitLabel="Save" maxWidth="md" onClose={onClose}>
      {first.map(input)}
      {dates.length > 0 && <More title={t('Dates')}>{dates.map(input)}</More>}
      {other.length > 0 && <More title={t('More options')}>{other.map(input)}</More>}
    </FormDialog>
  );
}

const ADDRESS = 'Enter an email address like name@example.com.';
const GIVE = y.object({
  person: y.string().trim().required('Choose who gets it.').email(ADDRESS), role: rules.text(120), endsOn: rules.day(), note: rules.text(2000),
});

export function GiveForm({ module, item, onDone, onClose }: Done & Readonly<{ module: string; item: PortalRecord }>) {
  const { org } = usePortal();
  const people = usePeople();
  const form = useSchemaForm(GIVE, {
    defaultValues: { person: '', role: '', endsOn: '', note: '' },
    onSubmit: async (values) => {
      await send('POST', itPath(org.slug, 'give'), { ...values, module, item: item.id });
      notifySuccess('Noted.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={WORDS[module]!.give} submitLabel="Save" onClose={onClose}>
      <FormAutocomplete name="person" label="Person" required options={people} freeSolo hint="Choose somebody, or type an email address." />
      {module === 'it-apps' && <FormText name="role" label="Role" hint="Such as viewer or editor." />}
      {module !== 'it-assets' && <FormDate name="endsOn" label="Only until" hint="It ends by itself after this day." />}
      <FormText name="note" label="Note" multiline minRows={2} hint={module === 'it-assets' ? 'What goes with it, and its condition.' : undefined} />
    </FormDialog>
  );
}

const BACK_TO = [{ value: 'in-stock', label: 'In stock' }, { value: 'repair', label: 'In repair' }, { value: 'retired', label: 'Retired' }, { value: 'lost', label: 'Lost' }];

export function BackForm({ holding, onDone, onClose }: Done & Readonly<{ holding: PortalRecord }>) {
  const { org } = usePortal();
  const device = holding.values.kind === 'device';
  const form = useSchemaForm(y.object({ status: y.string().default(''), note: rules.text(2000) }), {
    defaultValues: { status: device ? 'in-stock' : '', note: '' },
    onSubmit: async ({ status, note }) => {
      await send('POST', itPath(org.slug, `holdings/${holding.id}/end`), { status, note });
      notifySuccess('Taken back.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`${String(holding.values.title)} from ${String(holding.values.person)}`} submitLabel="Take it back" onClose={onClose}>
      {device && <FormSelect name="status" label="The device is now" options={BACK_TO} />}
      <FormText name="note" label="Note" multiline minRows={2} hint={device ? 'Its condition, and what is missing.' : undefined} />
    </FormDialog>
  );
}

export type Moving = { module: string; id: string; version: number; title: string; to: string; label: string; why?: boolean };

export function StepForm({ step, onDone, onClose }: Done & Readonly<{ step: Moving }>) {
  const { org } = usePortal();
  const note = step.why ? y.string().trim().required('Say why, so the others understand.').max(2000) : rules.text(2000);
  const form = useSchemaForm(y.object({ note }), {
    defaultValues: { note: '' },
    onSubmit: async (values) => {
      await send('POST', itPath(org.slug, `requests/${step.module}/${step.id}`), { to: step.to, note: values.note, version: step.version });
      notifySuccess('Saved.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`${step.label}: ${step.title}`} description="Whoever asked gets an email." submitLabel={step.label} onClose={onClose}>
      <FormText name="note" label={step.why ? 'Why' : 'Note'} required={step.why} multiline minRows={2} />
    </FormDialog>
  );
}
