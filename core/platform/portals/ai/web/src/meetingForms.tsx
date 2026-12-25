/** The two forms that bring a meeting in: book one (a Google Meet link, now or later) or add the words of one that is over. */
import { FormDateTime, FormDialog, FormRadio, FormSelect, FormSwitch, FormText, notifyError, usePortal, useSchemaForm, type AnyForm, type InferType, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ChangeEvent } from 'react';
import { addWords, bookMeeting, saveSharing, type Booking, type MeetingDetail, type NotetakerOptions } from './notetakerApi.ts';
import { meetingSchema, sharingSchema, wordsSchema } from './notetakerSchemas.ts';

type Form = AnyForm;

const MORE = 'Any plain text, a .srt or a .vtt file works. Lines like "[00:01:05] Asha: We ship on Friday." keep who said it and when.';

/** The text of a chosen file goes into the form: text and the file's name. */
function WordsFields({ form }: Readonly<{ form: Form }>) {
  const choose = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    try {
      form.setValue('text', await file.text(), { shouldDirty: true, shouldValidate: true });
      form.setValue('fileName', file.name);
    } catch {
      notifyError('That file could not be read. Paste its text instead.');
    }
  };
  return (
    <Stack spacing={1}>
      <FormText name="text" label="Words of the meeting" hint={MORE} multiline minRows={8} required />
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <Button component="label" variant="outlined" color="inherit" size="small">
          Choose a file
          <input hidden type="file" accept=".txt,.srt,.vtt,text/plain,text/vtt" onChange={(e) => void choose(e)} />
        </Button>
        {form.watch('fileName') && <Typography variant="body2" color="text.secondary">{form.watch('fileName')}</Typography>}
      </Stack>
    </Stack>
  );
}

/** What the server is sent for a filled-in form. */
export function bookingOf(v: InferType<typeof meetingSchema>): Booking {
  const body: Booking = { title: v.title, language: v.language, use: v.use || undefined, guests: v.guests.length > 0 ? v.guests : undefined };
  if (v.how === 'words') return { ...body, transcript: { text: v.text, name: v.fileName || undefined } };
  return { ...body, meetUrl: v.meetUrl, consent: true, scheduledAt: v.when === 'later' ? new Date(v.startsAt).toISOString() : undefined };
}

type BookProps = Readonly<{ options: NotetakerOptions; onDone: (m: MeetingDetail) => void; onClose: () => void }>;

/** Book a meeting for the note taker to join, or hand over the words of one that is over. */
export function MeetingDialog({ options, onDone, onClose }: BookProps) {
  const { org } = usePortal();
  const form = useSchemaForm(meetingSchema, {
    defaultValues: {
      how: 'meet' as 'meet' | 'words', title: '', meetUrl: '', when: 'now' as 'now' | 'later', startsAt: '', language: options.defaultLanguage,
      use: options.uses[0]?.value ?? '', guests: '', consent: false, text: '', fileName: '',
    },
    onSubmit: async (values) => onDone(await bookMeeting(org.slug, bookingOf(values))),
  });
  const [how, when] = form.watch(['how', 'when']);
  const meet = how === 'meet';
  return (
    <FormDialog
      title="Schedule a meeting" maxWidth="md" onClose={onClose} form={form} submitLabel={meet ? 'Schedule' : 'Write the notes'} busyLabel={meet ? 'Scheduling…' : 'Writing the notes…'}
      description={meet ? `${options.botName} joins the Google Meet as a guest, listens, and writes the notes when the meeting ends.` : 'The notes are written from the words you give. This can take a minute.'}
    >
      <FormRadio
        name="how" label="What do you have?" row
        options={[{ value: 'meet', label: 'A Google Meet link' }, { value: 'words', label: 'The words of a meeting that is over' }]}
      />
      <FormText name="title" label="Name of the meeting" required />
      {meet ? (
        <>
          <FormText name="meetUrl" label="Google Meet link" hint="For example https://meet.google.com/abc-defg-hij" required />
          <FormRadio name="when" label="When" row options={[{ value: 'now', label: 'Join now' }, { value: 'later', label: 'Join at a time' }]} />
          {when === 'later' && <FormDateTime name="startsAt" label="Starts at" required />}
        </>
      ) : <WordsFields form={form} />}
      {meet && <FormSwitch name="consent" label="Everyone in the meeting has been told it is recorded." />}
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 2 }}>
            <FormSelect name="language" label="Language" options={options.languages} />
            <FormSelect name="use" label="Kind of meeting" hint="The notes are written for this kind." options={options.uses} />
          </Stack>
          <FormText name="guests" label="People invited" hint="Their email addresses. The CRM shows the meeting with the contacts and deals it knows them from." />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

type WordsProps = Readonly<{ id: string; title: string; onDone: (m: MeetingDetail) => void; onClose: () => void }>;

/** The words of a meeting that has none yet; the notes are written from them. */
export function WordsDialog({ id, title, onDone, onClose }: WordsProps) {
  const { org } = usePortal();
  const form = useSchemaForm(wordsSchema, {
    defaultValues: { text: '', fileName: '' },
    onSubmit: async (values) => onDone(await addWords(org.slug, id, { text: values.text, name: values.fileName || undefined })),
  });
  return (
    <FormDialog title={`Add the words of ${title}`} maxWidth="md" onClose={onClose} form={form} submitLabel="Write the notes" busyLabel="Writing the notes…">
      <WordsFields form={form} />
    </FormDialog>
  );
}

type ShareProps = Readonly<{ meeting: MeetingDetail; onDone: () => void; onClose: () => void }>;

/** The colleagues who may read a meeting. They change nothing; the list can be emptied even when sharing is switched off. */
export function ShareDialog({ meeting, onDone, onClose }: ShareProps) {
  const { org } = usePortal();
  const form = useSchemaForm(sharingSchema, {
    defaultValues: { emails: meeting.sharing.sharedWith.join('\n') },
    onSubmit: async (values) => {
      await saveSharing(org.slug, meeting.id, values.emails);
      onDone();
    },
  });
  return (
    <FormDialog
      title={`Share ${meeting.title}`} onClose={onClose} form={form}
      description={`The people you name can read this meeting, its notes and its words. They cannot change anything. Name up to ${meeting.sharing.max} colleagues who can open the AI portal.`}
    >
      {!meeting.sharing.enabled && <Alert severity="warning">Sharing is switched off for this organization. You can only remove people.</Alert>}
      <FormText name="emails" label="People who may read it" hint="One email address to a line." multiline minRows={4} />
    </FormDialog>
  );
}
