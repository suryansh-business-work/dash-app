/** The clip that is selected, as a form: when it starts, how long it lasts, the words, the volume, where the words sit. */
import { Form, FormSubmit, FormText, useSchemaForm } from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';
import type { Clip } from './api.ts';
import { clipSchema } from './schemas.ts';

const ms = (seconds: number) => Math.round(seconds * 1000);
const secs = (v: number) => String(v / 1000);

export function Inspector({ clip, onApply }: Readonly<{ clip: Clip | null; onApply: (patch: Partial<Clip>) => void }>) {
  const text = clip?.kind === 'text';
  const form = useSchemaForm(clipSchema, {
    defaultValues: {
      label: clip?.label ?? '', text: clip?.text ?? '', start: secs(clip?.start ?? 0), duration: secs(clip?.duration ?? 0), trim: secs(clip?.trim ?? 0),
      volume: String(Math.round((clip?.volume ?? 1) * 100)), x: String(clip?.x ?? 50), y: String(clip?.y ?? 50), size: String(clip?.size ?? 48), color: clip?.color ?? '#ffffff',
    },
    onSubmit: (v) => onApply({ label: v.label, text: v.text, start: ms(v.start), duration: ms(v.duration), trim: ms(v.trim), volume: v.volume / 100, x: v.x, y: v.y, size: v.size, color: v.color }),
  });
  if (!clip) return <Typography variant="body2" color="text.secondary">Pick a clip on the timeline to change it here.</Typography>;
  return (
    <Form form={form} label="Clip">
      <FormText name="label" label="Name" />
      {text && <FormText name="text" label="Words on the screen" multiline minRows={2} />}
      <FormText name="start" label="Starts at (seconds)" type="number" />
      <FormText name="duration" label="Lasts (seconds)" type="number" />
      {!text && <FormText name="trim" label="Skip the first (seconds)" type="number" />}
      {clip.kind !== 'image' && !text && <FormText name="volume" label="Volume (0 to 100)" type="number" />}
      {text && (
        <>
          <FormText name="x" label="Across (0 to 100)" type="number" />
          <FormText name="y" label="Down (0 to 100)" type="number" />
          <FormText name="size" label="Size" type="number" />
          <FormText name="color" label="Colour" />
        </>
      )}
      <div><FormSubmit busyLabel="Applying…">Apply</FormSubmit></div>
    </Form>
  );
}
