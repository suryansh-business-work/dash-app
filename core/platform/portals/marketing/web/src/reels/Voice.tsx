/** The voiceover script, and the subtitles made from its timing. There is no speech service yet: the voice is a recording on the sound track. */
import { Form, FormSubmit, FormText, useSchemaForm, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { writeVoice, type Reel, type Saved, type Timeline } from './api.ts';
import { clock } from './model.ts';
import { voiceSchema } from './schemas.ts';

export function Voice({ reel, timeline, locked, onSaved }: Readonly<{ reel: Reel; timeline: Timeline; locked: boolean; onSaved: (s: Saved) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(voiceSchema, {
    defaultValues: { script: timeline.voice.script, wpm: String(timeline.voice.wpm || 150) },
    onSubmit: async (v) => onSaved(await writeVoice(org.slug, reel.id, v.script, v.wpm)),
  });
  return (
    <Stack spacing={2}>
      <Alert severity="info">No speech service is connected, so the words are not spoken. They become subtitles, timed to the speed you choose. Add the recording of the voice from your files as a sound clip.</Alert>
      {locked && <Alert severity="warning">Save the timeline first: making subtitles saves a new version of the reel.</Alert>}
      <Form form={form} label="Voiceover">
        <FormText name="script" label="What the voice says" multiline minRows={4} />
        <FormText name="wpm" label="Words a minute" type="number" hint="Normal speech is about 150." />
        <div><FormSubmit disabled={locked} busyLabel="Making subtitles…">Make subtitles</FormSubmit></div>
      </Form>
      {timeline.subtitles.length === 0 ? (
        <Typography variant="body2" color="text.secondary">No subtitles yet.</Typography>
      ) : (
        <Stack component="ol" spacing={0.5} sx={{ m: 0, pl: 3 }} aria-label="Subtitles">
          {timeline.subtitles.map((c, i) => <li key={`${c.start}-${i}`}><Typography variant="body2">{clock(c.start)} to {clock(c.end)}: {c.text}</Typography></li>)}
        </Stack>
      )}
    </Stack>
  );
}
