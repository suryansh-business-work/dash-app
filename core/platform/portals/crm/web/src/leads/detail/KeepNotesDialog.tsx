/**
 * "Save to the lead": a person chooses what of the reviewed meeting notes goes on the lead. The notes as a manual log
 * and a reminder for each action item picked (each needs a day). Nothing is saved twice, and the lead's stage never
 * changes on its own.
 */
import { FormCheckbox, FormDate, FormDialog, notifySuccess, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { dueDay, keepNotes, keepSchema, type MeetingItem } from './meetingsApi.ts';

/** How the server tells two action items apart: lower case, one space between words, 120 letters at most. */
const norm = (s: string) => s.trim().split(/\s+/).join(' ').toLowerCase().slice(0, 120);

export function KeepNotesDialog({ leadId, meeting, onClose, onSaved }: Readonly<{ leadId: string; meeting: MeetingItem; onClose: () => void; onSaved: (item: MeetingItem) => void }>) {
  const { org } = usePortal();
  const items = meeting.notes?.actionItems ?? [];
  const done = new Set((meeting.kept?.tasks ?? []).map((t) => t.key));
  const noteKept = Boolean(meeting.kept?.note);
  const form = useSchemaForm(keepSchema, {
    defaultValues: {
      note: !noteKept,
      tasks: items.map((a) => ({ text: a.text, pick: false, dueAt: dueDay(a.due) })),
    },
    onSubmit: async (v) => {
      const result = await keepNotes(org.slug, leadId, meeting.id, {
        note: v.note && !noteKept,
        tasks: v.tasks.filter((t) => t.pick).map((t) => ({ text: t.text, dueAt: t.dueAt })),
      });
      notifySuccess('Saved on the lead');
      onSaved(result.meeting);
    },
  });
  return (
    <FormDialog title={`Save the notes of ${meeting.title}`} submitLabel="Save on the lead" form={form} onClose={onClose}>
      <Alert severity="info">Pick what to keep. The lead&apos;s stage does not change on its own: change it yourself when the meeting asks for it.</Alert>
      <FormCheckbox name="note" label={noteKept ? 'Save as a note on the lead (already saved)' : 'Save as a note on the lead'} disabled={noteKept} />
      {items.length > 0 && <Typography variant="subtitle2">Create tasks from the action items</Typography>}
      {items.map((a, i) => (
        <Stack key={`${a.text}-${i}`} spacing={0.5}>
          {done.has(norm(a.text))
            ? <Typography variant="body2">{a.text} · task already created</Typography>
            : (
              <>
                <FormCheckbox name={`tasks.${i}.pick`} label={a.owner ? `${a.text} (${a.owner})` : a.text} />
                <FormDate name={`tasks.${i}.dueAt`} label={`Due day for ${a.text}`} hint={a.due && !dueDay(a.due) ? `The notes say: ${a.due}` : undefined} />
              </>
            )}
        </Stack>
      ))}
    </FormDialog>
  );
}
