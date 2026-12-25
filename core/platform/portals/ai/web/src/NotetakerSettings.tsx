import { Card, Form, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, SectionHeader, useApi, useChoices, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { Calendars } from './Calendars.tsx';
import { AdminsOnly, Loading, Problem, useIsAdmin } from './common.tsx';
import { saveNotetakerSettings, settingsPath, type NotetakerSettings as Settings } from './notetakerApi.ts';
import { notetakerSettingsSchema } from './notetakerSchemas.ts';

function valuesOf(s: Settings) {
  return {
    enabled: s.enabled, botName: s.botName, defaultLanguage: s.defaultLanguage, consentMessage: s.consentMessage, allowSharing: s.allowSharing, calendarJoin: s.calendarJoin,
    maxMinutes: String(s.maxMinutes), segmentSeconds: String(s.segmentSeconds), aloneMinutes: String(s.aloneMinutes), maxQueue: String(s.maxQueue),
    audioRetentionHours: String(s.audioRetentionHours), transcriptRetentionDays: String(s.transcriptRetentionDays), viewerEmails: s.viewerEmails.join('\n'),
  };
}

function SettingsForm({ settings, onSaved }: Readonly<{ settings: Settings; onSaved: (saved: Settings) => void }>) {
  const { org } = usePortal();
  const languages = useChoices('meetings', 'language');
  const form = useSchemaForm(notetakerSettingsSchema, {
    defaultValues: valuesOf(settings),
    onSubmit: async (values) => {
      const saved = await saveNotetakerSettings(org.slug, values);
      form.reset(valuesOf(saved));
      onSaved(saved);
      notifySuccess('Note taker settings saved.');
    },
  });
  return (
    <Stack spacing={2}>
      {!settings.workerConfigured && <Alert severity="info">The recording service is not connected yet, so meetings wait to join. Words given by hand still work. Ask whoever runs the platform to connect it.</Alert>}
      <Card>
        <Form form={form} spacing={2}>
          <FormSwitch name="enabled" label="The note taker may join meetings" />
          <FormText name="botName" label="Name it joins with" hint="People see this name in the meeting." required />
          <FormSelect name="defaultLanguage" label="Language people usually speak" options={languages.options} />
          <FormText
            name="consentMessage" label="What it writes in the meeting chat" multiline minRows={3}
            hint={`Leave it empty to say: "${settings.consentWords}"`}
          />
          <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 2 }}>
            <FormNumber name="maxMinutes" label="Longest meeting, in minutes" hint="It leaves after this long." />
            <FormNumber name="aloneMinutes" label="Leave when alone for, in minutes" />
          </Stack>
          <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 2 }}>
            <FormNumber name="segmentSeconds" label="Length of each recorded part, in seconds" hint="Shorter parts are written sooner." />
            <FormNumber name="maxQueue" label="Most meetings waiting at once" hint="Waiting in the whole organization." />
          </Stack>
          <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 2 }}>
            <FormNumber name="audioRetentionHours" label="Keep the recording, in hours" hint="0 deletes it as soon as the notes are written." />
            <FormNumber name="transcriptRetentionDays" label="Keep the words, in days" hint="0 keeps them until a person deletes them. The notes are always kept." />
          </Stack>
          <FormText
            name="viewerEmails" label="People who read every meeting" multiline minRows={3}
            hint="Email addresses, separated by commas or lines. They read all meetings but change none. Owners and admins always read all."
          />
          <FormSwitch name="allowSharing" label="People may share their meetings with colleagues" />
          <FormSwitch
            name="calendarJoin" label="Join the meetings of connected calendars"
            hint="Meetings with a Google Meet link are booked on their own. Turn this on only when everyone in them is told that they are recorded."
          />
          <FormSubmit color="primary" sx={{ alignSelf: 'flex-start' }} />
        </Form>
      </Card>
      {settings.calendarJoin && <Calendars />}
    </Stack>
  );
}

/** How the note taker works for the organization: whether it may join, its name, what it says, how long things are kept, who reads every meeting. */
export function NotetakerSettings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const [saved, setSaved] = useState<Settings | null>(null);
  const { data, error, reload } = useApi<Settings>(admin ? settingsPath(org.slug) : null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Choose when the note taker may join, what it says, how long meetings are kept and who may read them all." />
      {!admin ? <AdminsOnly what="the note taker settings" /> : error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : <SettingsForm settings={saved ?? data} onSaved={setSaved} />}
    </Stack>
  );
}
