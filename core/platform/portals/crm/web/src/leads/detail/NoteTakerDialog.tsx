/**
 * "Send a note taker": the form that asks the AI portal's note taker to join a Google Meet call about a lead. The
 * link, an optional start time (empty: join now), the language, the kind of meeting (sales by default) and the tick
 * that everyone in the call knows it is recorded.
 */
import { FormCheckbox, FormDateTime, FormDialog, FormSelect, FormText, notifySuccess, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import { LANGUAGES, noteTakerSchema, sendNoteTaker, USES, type MeetingItem } from './meetingsApi.ts';

export function NoteTakerDialog({ leadId, leadName, onClose, onSent }: Readonly<{ leadId: string; leadName: string; onClose: () => void; onSent: (item: MeetingItem) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(noteTakerSchema, {
    defaultValues: { title: '', meetUrl: '', scheduledAt: '', language: 'auto', use: 'sales', consent: false },
    onSubmit: async (v) => {
      const item = await sendNoteTaker(org.slug, leadId, { ...v, scheduledAt: v.scheduledAt ? new Date(v.scheduledAt).toISOString() : '' });
      notifySuccess('The note taker was asked to join');
      onSent(item);
    },
  });
  return (
    <FormDialog title={`Send a note taker · ${leadName}`} submitLabel="Send the note taker" form={form} onClose={onClose}>
      <Alert severity="info">The note taker joins the call, writes the meeting down and shows the notes here once someone reviewed them.</Alert>
      <FormText name="meetUrl" label="Google Meet link" required hint="Like https://meet.google.com/abc-defg-hij" />
      <FormText name="title" label="Title" hint={`Empty: Call with ${leadName}`} />
      <FormCheckbox name="consent" label="Everyone in the meeting knows it is recorded" />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormDateTime name="scheduledAt" label="Starts at" hint="Leave empty to join now." />
          <FormSelect name="use" label="Kind of meeting" options={[...USES]} />
          <FormSelect name="language" label="Language" options={[...LANGUAGES]} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
