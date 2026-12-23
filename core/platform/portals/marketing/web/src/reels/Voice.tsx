/** The voiceover: the script and the subtitles made from its timing, and the script read aloud by the speech service connected in Integrations. */
import { Form, FormSelect, FormSubmit, FormText, SectionHeader, useSchemaForm, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { speakVoice, writeVoice, type Reel, type Saved, type Timeline } from './api.ts';
import { clock } from './model.ts';
import { speakSchema, voiceSchema } from './schemas.ts';

/** OpenAI's voices; an organization with ElevenLabs gets its first voice for any of them it does not know. */
export const VOICES = ['alloy', 'ash', 'ballad', 'cedar', 'coral', 'echo', 'fable', 'marin', 'nova', 'onyx', 'sage', 'shimmer', 'verse'];
const name = (v: string) => v.charAt(0).toUpperCase() + v.slice(1);

function ReadAloud({ reel, timeline, locked, onSaved }: Readonly<{ reel: Reel; timeline: Timeline; locked: boolean; onSaved: (s: Saved) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(speakSchema, {
    defaultValues: { voice: timeline.voice.voice || 'alloy', speed: '1' },
    onSubmit: async (v) => onSaved(await speakVoice(org.slug, reel.id, { voice: v.voice, speed: v.speed, rev: Number(reel.values.revision ?? 0) })),
  });
  const none = !timeline.voice.script.trim();
  return (
    <Form form={form} label="Read aloud">
      <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
        <FormSelect name="voice" label="Voice" options={VOICES.map((v) => ({ value: v, label: name(v) }))} />
        <FormText name="speed" label="Speed" type="number" hint="1 is normal, 0.5 to 2." />
      </Stack>
      {timeline.voice.voice && <Typography variant="body2" color="text.secondary">Last read aloud by {name(timeline.voice.voice)}.</Typography>}
      <div><FormSubmit disabled={locked || none} busyLabel="Reading aloud…">Read the script aloud</FormSubmit></div>
    </Form>
  );
}

export function Voice({ reel, timeline, locked, onSaved }: Readonly<{ reel: Reel; timeline: Timeline; locked: boolean; onSaved: (s: Saved) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(voiceSchema, {
    defaultValues: { script: timeline.voice.script, wpm: String(timeline.voice.wpm || 150) },
    onSubmit: async (v) => onSaved(await writeVoice(org.slug, reel.id, v.script, v.wpm)),
  });
  return (
    <Stack spacing={2}>
      {locked && <Alert severity="warning">Save the timeline first: subtitles and the voice save a new version of the reel.</Alert>}
      <Form form={form} label="Voiceover">
        <FormText name="script" label="What the voice says" multiline minRows={4} />
        <FormText name="wpm" label="Words a minute" type="number" hint="Normal speech is about 150." />
        <div><FormSubmit disabled={locked} busyLabel="Making subtitles…">Make subtitles</FormSubmit></div>
      </Form>
      <SectionHeader title="The voice" level={2} />
      <Alert severity="info">The speech service connected in Integrations reads the saved script. The voice goes on the sound track in place of the last one, and the subtitles follow its timing. It costs money.</Alert>
      <ReadAloud reel={reel} timeline={timeline} locked={locked} onSaved={onSaved} />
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
