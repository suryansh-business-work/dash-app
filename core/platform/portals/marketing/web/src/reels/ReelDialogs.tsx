/** The forms that begin or copy a reel: a blank one, one AI plans from a prompt, a variant, a new name. */
import { FormDialog, FormSelect, FormText, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import { choices, NETWORKS } from '../common.tsx';
import { aiCreate, createReel, makeVariant, saveMeta, type Reel } from './api.ts';
import { SHAPES } from './model.ts';
import { aiSchema, newReelSchema, renameSchema, variantSchema } from './schemas.ts';

type Close = Readonly<{ onClose: () => void }>;
const SHAPE_OPTIONS = SHAPES.map(({ value, label }) => ({ value, label }));
const NETWORK_OPTIONS = choices(NETWORKS);

export function NewReelDialog({ onClose, onDone }: Close & Readonly<{ onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(newReelSchema, {
    defaultValues: { name: '', aspect: '9:16', platform: '', caption: '' },
    onSubmit: async (v) => onDone((await createReel(org.slug, v)).reel.id),
  });
  return (
    <FormDialog title="New reel" submitLabel="Make reel" onClose={onClose} form={form}>
      <FormText name="name" label="Name" autoFocus />
      <FormSelect name="aspect" label="Shape" options={SHAPE_OPTIONS} />
      <FormSelect name="platform" label="Network" none="Any network" options={NETWORK_OPTIONS} />
      <FormText name="caption" label="Caption" multiline minRows={2} />
    </FormDialog>
  );
}

/** AI plans a reel from a prompt: a new reel, or a new version of `reel`. */
export function AiReelDialog({ reel, aspect = '9:16', platform = '', onClose, onDone }: Close & Readonly<{ reel?: Reel; aspect?: string; platform?: string; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(aiSchema, {
    defaultValues: { prompt: '', aspect, platform, seconds: '30' },
    onSubmit: async (v) => onDone((await aiCreate(org.slug, { ...v, reel: reel?.id })).reel.id),
  });
  return (
    <FormDialog
      title={reel ? 'Plan this reel again with AI' : 'Make a reel with AI'}
      description={reel ? 'The plan becomes a new version of this reel; the old ones stay in its history.' : 'AI plans the scenes, the words on the screen and the narration. You add the pictures and videos.'}
      submitLabel="Plan it"
      busyLabel="Planning…"
      onClose={onClose}
      form={form}
    >
      <FormText name="prompt" label="What is the reel about?" multiline minRows={3} autoFocus />
      <FormSelect name="aspect" label="Shape" options={SHAPE_OPTIONS} />
      <FormSelect name="platform" label="Network" none="Any network" options={NETWORK_OPTIONS} />
      <FormText name="seconds" label="About how long (seconds)" type="number" />
    </FormDialog>
  );
}

export function VariantDialog({ reel, onClose, onDone }: Close & Readonly<{ reel: Reel; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(variantSchema, {
    defaultValues: { label: '', aspect: String(reel.values.aspect ?? '9:16'), platform: String(reel.values.platform ?? '') },
    onSubmit: async (v) => onDone((await makeVariant(org.slug, reel.id, v)).reel.id),
  });
  return (
    <FormDialog title="Make a variant" description="A copy that goes its own way, with its own versions. Change its shape or network to fit another place." submitLabel="Make variant" onClose={onClose} form={form}>
      <FormText name="label" label="What sets it apart" hint="Like Square or Short. It follows the name." autoFocus />
      <FormSelect name="aspect" label="Shape" options={SHAPE_OPTIONS} />
      <FormSelect name="platform" label="Network" none="Any network" options={NETWORK_OPTIONS} />
    </FormDialog>
  );
}

export function RenameDialog({ reel, onClose, onDone }: Close & Readonly<{ reel: Reel; onDone: (r: Reel) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(renameSchema, {
    defaultValues: { name: String(reel.values.name) },
    onSubmit: async ({ name }) => onDone((await saveMeta(org.slug, reel.id, { name })).reel),
  });
  return (
    <FormDialog title="Rename the reel" submitLabel="Save" onClose={onClose} form={form}>
      <FormText name="name" label="Name" autoFocus />
    </FormDialog>
  );
}
