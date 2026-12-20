/** What the organization asks of people who want to join: its words, the public form, the documents and the checks. */
import { Card, Form, FormNumber, FormRows, FormSelect, FormSubmit, FormSwitch, FormTags, FormText, notifySuccess, useApi, useFormField, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Loading, Problem } from '../common.tsx';
import { saveSettings, settingsPath, type Item, type Question, type Settings } from './api.ts';
import { settingsSchema, TYPES } from './schemas.ts';

export function PartnerSettings() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Settings>(settingsPath(org.slug));
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  return <SettingsForm key={data.version} kept={data} onSaved={reload} />;
}

function SettingsForm({ kept, onSaved }: Readonly<{ kept: Settings; onSaved: () => void }>) {
  const { org } = usePortal();
  const { kinds, page, version, ...defaultValues } = kept;
  const form = useSchemaForm(settingsSchema, {
    defaultValues,
    onSubmit: async (v) => {
      await saveSettings(org.slug, { ...v, version });
      notifySuccess('Settings saved.');
      onSaved();
    },
  });
  return (
    <Form form={form} label="What you ask">
      <Card title="Who may come in">
        <Stack spacing={1}>
          <FormSwitch name="open" label="People outside can apply" hint="Anyone with the address of the page can." />
          <Link href={page} target="_blank" rel="noopener" sx={{ py: 1, overflowWrap: 'anywhere' }}>{page}</Link>
          <FormSwitch name="area" label="Approved partners can sign in" hint="They see only their own requests, documents, payments and your published policies." />
          <Typography variant="body2">They apply as: {kinds.map((k) => k.label).join(', ')}. Change the list “Partner types” under Lists.</Typography>
        </Stack>
      </Card>
      <Card title="Your words">
        <Stack spacing={2}>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
            <FormText name="word" label="One of them" hint="Supplier, Host, Agency …" required />
            <FormText name="words" label="Many of them" required />
          </Stack>
          <FormText name="title" label="Heading of the page" required />
          <FormText name="intro" label="Text under it" multiline minRows={2} />
          <FormText name="consent" label="What applicants agree to" hint="Say what you keep and why. Needed before applications open." multiline minRows={2} />
        </Stack>
      </Card>
      <Card title="Questions">
        <Stack spacing={2}>
          <Alert severity="info">Name, company, phone and the kind are asked anyway.</Alert>
          <FormRows<Question> name="questions" label="Questions" max={20} addLabel="Add a question" rowTitle={(_, i) => `Question ${i + 1}`} newRow={() => ({ key: '', label: '', type: 'text', required: false, options: [], help: '' })}>
            {(nameOf) => <QuestionRow nameOf={nameOf} />}
          </FormRows>
          <FormText name="filesHint" label="What to attach" hint="Left empty, the form asks for no files." />
        </Stack>
      </Card>
      <Card title="Documents after a yes"><Items name="papers" one="Document" /></Card>
      <Card title="Checks before a yes"><Items name="checklist" one="Check" /></Card>
      <Card title="Times">
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
          <FormNumber name="answerDays" label="Late after (days)" hint="Requests without an answer are marked." />
          <FormNumber name="reapplyDays" label="Wait after a no (days)" hint="Before the same person can apply again." />
        </Stack>
      </Card>
      <Card title="Meetings">
        <FormText name="meetings" label="Which bookings are meetings with them" hint="A word in the name of the booking, like onboarding. Left empty, every booking of today counts." />
      </Card>
      <FormSubmit sx={{ alignSelf: 'flex-start' }}>Save settings</FormSubmit>
    </Form>
  );
}

function QuestionRow({ nameOf }: Readonly<{ nameOf: (field: string) => string }>) {
  const { value: type } = useFormField<string>(nameOf('type'));
  return (
    <Stack spacing={1}>
      <FormText name={nameOf('label')} label="Question" />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
        <FormSelect name={nameOf('type')} label="Answered with" options={Object.entries(TYPES).map(([value, label]) => ({ value, label }))} />
        <FormText name={nameOf('help')} label="Help under it" />
      </Stack>
      {type === 'select' && <FormTags name={nameOf('options')} label="Answers to choose from" />}
      <FormSwitch name={nameOf('required')} label="Has to be answered" />
    </Stack>
  );
}

const Items = ({ name, one }: Readonly<{ name: string; one: string }>) => (
  <FormRows<Item> name={name} label={`${one}s`} max={20} addLabel={`Add a ${one.toLowerCase()}`} rowTitle={(_, i) => `${one} ${i + 1}`} newRow={() => ({ key: '', label: '', required: true })}>
    {(nameOf) => (
      <Stack spacing={1}>
        <FormText name={nameOf('label')} label={one} />
        <FormSwitch name={nameOf('required')} label="Needed" />
      </Stack>
    )}
  </FormRows>
);
