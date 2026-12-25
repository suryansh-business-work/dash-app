/** The profile's dialogs for how someone works (position, team, hours, place) and for their photo, bio and links. */
import { FormAutocomplete, FormCheckboxes, FormDialog, FormNumber, FormRows, FormSelect, FormText, Loading, Problem, useApi, useChoices, useFormField, useFormScope, useSchemaForm, t } from '@dashapp/platform-ui';
import Avatar from '@mui/material/Avatar';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import { useRef } from 'react';
import { hrApi, text, type Rec } from '../api.ts';
import { More, Row } from '../common.tsx';
import { picks, WEEKDAYS } from '../labels.ts';
import { sources, type Setup } from '../setup/lists.ts';
import { aboutSchema, LINKS_MAX, saveDetails, WORK_FROM, WORK_TIME, workSchema, type Details } from './details.ts';
import { photoUrl, squareOf } from './photo.ts';

type Props = Readonly<{ org: string; employee: Rec; details: Details; onClose: () => void; onDone: () => void }>;

const NONE = 'As the company';

export function WorkDialog({ org, ...props }: Props) {
  const setup = useApi<Setup>(hrApi(org, 'setup'));
  if (setup.error) return <Problem error={setup.error} retry={setup.reload} />;
  return setup.data ? <WorkForm org={org} {...props} setup={setup.data} /> : <Loading />;
}

function WorkForm({ org, employee, details, setup, onClose, onDone }: Props & Readonly<{ setup: Setup }>) {
  const { names: _, bio: _bio, links: _links, photo: _photo, version, hoursPerDay, ...own } = details;
  const choices = sources(setup, [], useChoices('employees', 'employmentType'));
  const form = useSchemaForm(workSchema, {
    defaultValues: { ...own, hoursPerDay: String(hoursPerDay ?? '') },
    onSubmit: async (values) => {
      await saveDetails(org, employee.id, { ...values, version });
      onDone();
    },
  });
  const entries = (kind: 'position' | 'team' | 'grade' | 'shift') => choices(kind, details[kind]);
  return (
    <FormDialog title="Work arrangement" description={`How and where ${text(employee, 'name')} works. The Time Tracker and leave follow it.`} maxWidth="md" form={form} onClose={onClose}>
      <Row>
        <FormAutocomplete name="position" label="Position" options={entries('position')} />
        <FormAutocomplete name="team" label="Team" options={entries('team')} />
      </Row>
      <FormAutocomplete name="grade" label="Grade" options={entries('grade')} />
      <More title={t('Hours and days')}>
        <Row>
          <FormAutocomplete name="shift" label="Shift" options={entries('shift')} />
          <FormSelect name="workTime" label="Working time" none="Not set" options={picks(WORK_TIME)} />
        </Row>
        <FormNumber name="hoursPerDay" label="Hours a day" hint="Empty: the hours of the company." slotProps={{ htmlInput: { step: 0.25, min: 0 } }} />
        <FormCheckboxes name="workDays" label="Work days" hint="Nothing ticked: the week of the company." options={WEEKDAYS.map(([value, label]) => ({ value, label }))} />
      </More>
      <More title={t('Place of work')}>
        <FormSelect name="workFrom" label="Works from" none="Not set" options={picks(WORK_FROM)} />
        <FormText name="workNote" label="Note" hint="Such as the days in the office." />
        <Row>
          <FormSelect name="country" label="Country" none={NONE} options={choices('countries')} hint="Decides holidays and leave." />
          <FormText name="region" label="State or region" />
        </Row>
        <FormText name="city" label="City" />
      </More>
    </FormDialog>
  );
}

/** Chooses, shows and takes away a photo; the form holds the new picture. */
function PhotoField({ name, current }: Readonly<{ name: string; current?: string }>) {
  const { value, onChange, error, inputRef } = useFormField<string | undefined>('photo');
  const { setError } = useFormScope();
  const files = useRef<HTMLInputElement>(null);
  const shown = value ?? current;
  const choose = async (file: File) => {
    try {
      onChange(await squareOf(file));
    } catch {
      setError('photo', { message: 'This file is not a picture. Use a PNG, JPEG or WebP.' });
    }
  };
  return (
    <div>
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
        <Avatar src={shown || undefined} alt={name} sx={{ width: 72, height: 72 }}>{name.slice(0, 1)}</Avatar>
        <Button variant="outlined" color="inherit" ref={inputRef} onClick={() => files.current!.click()}>{shown ? 'Change photo' : 'Add a photo'}</Button>
        <input ref={files} hidden type="file" accept="image/png,image/jpeg,image/webp" aria-label="Photo" onChange={(e) => Array.from(e.target.files!).forEach((file) => void choose(file))} />
        {shown && <Button color="error" onClick={() => onChange('')}>Take it away</Button>}
      </Stack>
      {error && <FormHelperText error>{error}</FormHelperText>}
    </div>
  );
}

export function AboutDialog({ org, employee, details, onClose, onDone }: Props) {
  const form = useSchemaForm(aboutSchema, {
    defaultValues: { bio: details.bio, links: details.links, photo: undefined as string | undefined },
    onSubmit: async (values) => {
      await saveDetails(org, employee.id, { ...values, version: details.version });
      onDone();
    },
  });
  return (
    <FormDialog title="Photo, bio and links" description="Everyone in the organization sees this in the people directory." form={form} onClose={onClose}>
      <PhotoField name={text(employee, 'name')} current={photoUrl(org, employee.id, details.photo)} />
      <FormText name="bio" label="Bio" multiline minRows={3} />
      <FormRows name="links" label="Links" rowTitle={(_, i) => `Link ${i + 1}`} addLabel="Add a link" newRow={() => ({ label: '', url: '' })} max={LINKS_MAX}>
        {(nameOf) => (
          <Row>
            <FormText name={nameOf('label')} label="Name" required hint="Such as Portfolio." />
            <FormText name={nameOf('url')} label="Address" required />
          </Row>
        )}
      </FormRows>
    </FormDialog>
  );
}
