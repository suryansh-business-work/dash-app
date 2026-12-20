/** Which documents the organization asks for, what it keeps of each, and how many a person may send a day. */
import { Card, Form, FormNumber, FormRows, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, useApi, useFormField, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { Loading, Problem } from '../common.tsx';
import { saveSettings, settingsPath, type Kind, type Settings } from './api.ts';
import { settingsSchema } from './schemas.ts';

const KEPT = [{ value: 'none', label: 'No number' }, { value: 'last', label: 'Only the last characters' }, { value: 'full', label: 'The whole number, sealed' }];

export function PaperSettings() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Settings>(settingsPath(org.slug));
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  return <SettingsForm key={data.version} kept={data} onSaved={reload} />;
}

function SettingsForm({ kept, onSaved }: Readonly<{ kept: Settings; onSaved: () => void }>) {
  const { org } = usePortal();
  const { intro, perDay, kinds, version } = kept;
  const form = useSchemaForm(settingsSchema, {
    defaultValues: { intro, perDay, kinds },
    onSubmit: async (v) => {
      await saveSettings(org.slug, { ...v, version });
      notifySuccess('Settings saved.');
      onSaved();
    },
  });
  return (
    <Form form={form} label="What you ask">
      <Card title="For everyone">
        <Stack spacing={2}>
          <FormText name="intro" label="Why you ask" hint="People read this above their documents. Say what you do with them and how long you keep them." multiline minRows={2} />
          <FormNumber name="perDay" label="Documents one person may send a day" sx={{ maxWidth: 320 }} />
        </Stack>
      </Card>
      <Card title="Documents">
        <FormRows<Kind>
          name="kinds" label="Documents" max={30} addLabel="Add a document" rowTitle={(_, i) => `Document ${i + 1}`}
          newRow={() => ({ key: '', label: '', on: true, hint: '', number: 'full', format: '', file: true, expires: false })}
        >
          {(nameOf) => <KindRow nameOf={nameOf} />}
        </FormRows>
      </Card>
      <FormSubmit sx={{ alignSelf: 'flex-start' }}>Save settings</FormSubmit>
    </Form>
  );
}

function KindRow({ nameOf }: Readonly<{ nameOf: (field: string) => string }>) {
  const { value: number } = useFormField<string>(nameOf('number'));
  return (
    <Stack spacing={1}>
      <FormText name={nameOf('label')} label="Name" />
      <FormSwitch name={nameOf('on')} label="Switched on" hint="People can be asked for it and send it." />
      <FormText name={nameOf('hint')} label="Help for the person" />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
        <FormSelect name={nameOf('number')} label="Its number" options={KEPT} />
        {number !== 'none' && <FormText name={nameOf('format')} label="How it looks" hint="A for a letter, 9 for a digit, * for either. Empty takes any." />}
      </Stack>
      <FormSwitch name={nameOf('file')} label="A picture or PDF is needed" />
      <FormSwitch name={nameOf('expires')} label="It has an end date" />
    </Stack>
  );
}
