import { canManage, FormCheckbox, FormDialog, FormSelect, FormText, rules, StaffPicker, useFormField, usePortal, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import type { DashboardDraft } from './api.ts';
import { emails } from './emails.ts';
import { PRESETS } from './Period.tsx';

export const EMPTY: DashboardDraft = { name: '', description: '', widgets: [], days: 30, compare: 'previous', sharing: 'private', people: [], mail: { every: '', recipients: [], summary: false } };

/** What is sent to the server of a dashboard that was read: what a person writes, and nothing the server adds. */
export function draftOf({ name, description, widgets, days, compare, sharing, people, mail }: DashboardDraft): DashboardDraft {
  return { name, description, widgets, days, compare, sharing, people, mail };
}

const schema = y.object({
  name: rules.text(120).required('Give it a name'),
  description: rules.text(500),
  days: y.number().defined(),
  compare: y.string<DashboardDraft['compare']>().defined(),
  sharing: y.string<DashboardDraft['sharing']>().defined(),
  people: y.array(y.string().defined()).defined(),
  mail: y.object({ every: y.string<DashboardDraft['mail']['every']>().defined(), recipients: emails(), summary: y.boolean().defined() }),
});

const COMPARED = [{ value: 'previous', label: 'The period before' }, { value: 'year', label: 'The same time last year' }];
const SHARING = [{ value: 'private', label: 'Only me' }, { value: 'people', label: 'People I choose' }, { value: 'team', label: 'Everyone who opens Analytics' }];
const EVERY = [{ value: 'daily', label: 'Every day' }, { value: 'weekly', label: 'Every week' }, { value: 'monthly', label: 'Every month' }];

function People() {
  const { value, error, onChange } = useFormField<string[]>('people');
  return (
    <Stack spacing={1}>
      <StaffPicker label="Add a person" value={null} onChange={(m) => { if (m && !value.includes(m.email)) onChange([...value, m.email]); }} error={!!error} helperText={error ?? 'They can open it; only you and the owners and admins can change it.'} />
      {value.length > 0 && (
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
          {value.map((email) => <Chip key={email} size="small" label={email} onDelete={() => onChange(value.filter((e) => e !== email))} />)}
        </Stack>
      )}
    </Stack>
  );
}

type Props = Readonly<{ title: string; draft: DashboardDraft; onSave: (next: DashboardDraft) => Promise<void>; onClose: () => void }>;

/** A dashboard's name, its usual period, who may open it and who gets it by mail. */
export function DashboardForm({ title, draft, onSave, onClose }: Props) {
  const { org, session } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: { ...draft, mail: { ...draft.mail, recipients: draft.mail.recipients.join(', ') } },
    onSubmit: (values) => onSave({ ...draft, ...values }),
  });
  const lengths = PRESETS.some((d) => d === draft.days) ? PRESETS : [draft.days, ...PRESETS];

  return (
    <FormDialog title={title} form={form} onClose={onClose}>
      <FormText name="name" label="Name" autoFocus required />
      <MoreFields title={t('Description and period')}>
        <Stack spacing={2}>
          <FormText name="description" label="Description" multiline minRows={2} />
          <FormSelect name="days" label="Opens with" options={lengths.map((d) => ({ value: String(d), label: `Last ${d} days` }))} />
          <FormSelect name="compare" label="Compared with" options={COMPARED} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Sharing and mail')}>
        <Stack spacing={2}>
          <FormSelect name="sharing" label="Who can open it" options={SHARING} hint="Nobody sees a figure of a portal they cannot open: its card says so instead." />
          {form.watch('sharing') === 'people' && <People />}
          {canManage(session, org) && (
            <>
              <FormSelect name="mail.every" label="Mail it" none="Not on a schedule" options={EVERY} hint="At the hour set under Analytics mails." />
              <FormText name="mail.recipients" label="Mailed to" hint="Email addresses, separated by commas. They get every figure on it." />
              <FormCheckbox name="mail.summary" label="Start the mail with a few sentences by AI" />
            </>
          )}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
