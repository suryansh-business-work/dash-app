/**
 * Writes a note, or changes one. A note for other people can wait for an owner or admin; it has to when the
 * organization wants that, or when somebody changes a note that is not theirs.
 */
import { canManage, errorMessage, FormDialog, FormSelect, FormText, notifySuccess, rules, usePortal, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import { saveNote, suggestNote, type Note, type NoteInput, type Visibility } from './api.ts';
import type { Option } from './common.tsx';
import { fileText, READS } from './fileText.ts';

const VISIBILITY: Option[] = [
  { value: 'everyone', label: 'Everyone in this portal' },
  { value: 'admins', label: 'Owners and admins' },
  { value: 'me', label: 'Only me' },
];
export const seenBy = (v: Visibility) => VISIBILITY.find((o) => o.value === v)!.label;
const MAX_BODY = 40_000;
const EMPTY: NoteInput = { title: '', body: '', folder: '', tags: [], visibility: 'everyone', version: 0 };
const NOTE = y.object({
  title: y.string().trim().required('Use 1 to 160 characters.').max(160, 'Use 1 to 160 characters.'), body: y.string().defined().max(MAX_BODY), folder: rules.text(60),
  tags: y.array(y.string().defined()).defined().transform((_, typed: string) => typed.split(',').map((tag) => tag.trim()).filter(Boolean)),
  visibility: y.string<Visibility>().defined(), version: y.number().defined(), asks: y.boolean(), why: rules.text(500),
});

export function NoteForm({ note, draft, mayPublish, onClose, onSaved }: Readonly<{
  /** The note to change; a new one when null. */
  note: Note | null;
  /** What a new note starts with. */
  draft?: Partial<NoteInput>;
  /** May the person write for everyone without approval? */
  mayPublish: boolean;
  onClose: () => void;
  /** The note as written, or null when it waits for an owner or admin. */
  onSaved: (note: Note | null) => void;
}>) {
  const { org, session } = usePortal();
  const start = note ?? { ...EMPTY, ...draft };
  const form = useSchemaForm(NOTE, {
    defaultValues: { ...start, tags: start.tags.join(', '), asks: false, why: '' },
    onSubmit: async ({ asks: _asks, why, ...sent }) => {
      if (waits) {
        await suggestNote(org.slug, { id: note?.id, note: sent, why });
        notifySuccess('Suggested. An owner or admin decides about it.');
        onSaved(null);
      } else {
        onSaved(await saveNote(org.slug, note?.id ?? null, sent));
      }
    },
  });
  const [visibility, asks] = form.watch(['visibility', 'asks']);
  const notMine = note !== null && !note.mayChange;
  const must = notMine || (!mayPublish && visibility === 'everyone');
  const shared = visibility !== 'me';
  const waits = shared && (must || asks);
  const read = async (file: File | undefined) => {
    if (!file) return;
    try {
      const text = await fileText(file);
      form.setValue('body', text.slice(0, MAX_BODY));
      if (!form.getValues('title')) form.setValue('title', file.name.replace(/\.[^.]+$/, ''));
      form.clearErrors(['body', 'title']);
      if (text.length > MAX_BODY) form.setError('body', { message: `The file is longer than ${MAX_BODY.toLocaleString()} characters: only its start was read.` });
    } catch (e) {
      form.setError('body', { message: errorMessage(e) });
    }
  };
  const options = VISIBILITY.filter((o) => (o.value !== 'admins' || canManage(session, org)) && (o.value !== 'me' || !notMine));
  return (
    <FormDialog title={note ? 'Change note' : 'New note'} maxWidth="md" onClose={onClose} submitLabel={waits ? 'Suggest' : 'Save'} form={form}>
      <FormText name="title" label="Title" autoFocus />
      <FormText name="body" label="Text" multiline minRows={8} maxRows={20} hint="Plain text. Passwords and keys in it are not kept in the index." slotProps={{ htmlInput: { maxLength: MAX_BODY } }} />
      <Button component="label" size="small" color="inherit" sx={{ alignSelf: 'flex-start' }}>
        Read a file (text, Word, Excel, PowerPoint, PDF)
        <input hidden type="file" accept={READS} aria-label="File to read" onChange={(e) => void read(e.target.files?.[0])} />
      </Button>
      <FormSelect name="visibility" label="Who finds it" options={options} />
      {shared && (
        <FormControlLabel control={<Switch checked={waits} disabled={must} onChange={(e) => form.setValue('asks', e.target.checked)} />} label="Another owner or admin approves it first" />
      )}
      {waits && <FormText name="why" label="Why" hint="For the person who decides." slotProps={{ htmlInput: { maxLength: 500 } }} />}
      <MoreFields title={t('Folder and tags')} defaultExpanded={Boolean(note?.folder || note?.tags.length)}>
        <Stack spacing={2}>
          <FormText name="folder" label="Folder" />
          <FormText name="tags" label="Tags" hint="Separate tags with commas." />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
