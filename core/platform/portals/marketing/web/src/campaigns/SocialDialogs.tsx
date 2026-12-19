/** The dialogs of a social campaign: its name, posts from the planner, and when they go out. */
import { FormAutocomplete, FormDateTime, FormDialog, FormNumber, FormSelect, FormText, notifySuccess, useApi, usePortal, useSchemaForm, type PortalRecord } from '@dashapp/platform-ui';
import { createRecord, str, updateRecord } from '../api.ts';
import { choices, instant, networkName, plural } from '../common.tsx';
import { postsPath, type PostRow } from '../planner/api.ts';
import { socialSchema, takeSchema, timesSchema } from '../schemas.ts';
import { planPosts, takePosts } from './social.ts';

export function SocialDialog({ campaign, onClose, onDone }: Readonly<{ campaign?: PortalRecord; onClose: () => void; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(socialSchema, {
    defaultValues: { name: str(campaign?.values.name), goal: str(campaign?.values.goal) },
    onSubmit: async (v) => {
      const saved = campaign ? await updateRecord(org.slug, 'campaigns', campaign, v) : await createRecord(org.slug, 'campaigns', { ...v, channel: 'social', status: 'planned' });
      onDone(saved.id);
    },
  });
  return (
    <FormDialog
      title={campaign ? 'Change the campaign' : 'New social campaign'}
      description="Posts that belong together: written, checked, approved and launched as one."
      submitLabel={campaign ? 'Save' : 'Make the campaign'}
      onClose={onClose}
      form={form}
    >
      <FormText name="name" label="Name" />
      <FormText name="goal" label="Goal (optional)" hint="What a good result looks like, for the people who read the report." />
    </FormDialog>
  );
}

type Of = Readonly<{ id: string; onClose: () => void; onDone: () => void }>;

/** Drafts of the planner that are in no campaign yet. */
export function TakeDialog({ id, onClose, onDone }: Of) {
  const { org } = usePortal();
  const posts = useApi<{ items: PostRow[] }>(postsPath(org.slug));
  const free = (posts.data?.items ?? []).filter((p) => p.values.status === 'draft' && !str(p.values.campaign));
  const form = useSchemaForm(takeSchema, {
    defaultValues: { ids: [] as string[] },
    onSubmit: async ({ ids }) => {
      await takePosts(org.slug, id, ids, false);
      notifySuccess(`${plural(ids.length, 'post', 'posts')} added.`);
      onDone();
    },
  });
  return (
    <FormDialog title="Take posts from the planner" description="Drafts that are in no campaign yet." submitLabel="Add them" onClose={onClose} form={form}>
      <FormAutocomplete
        name="ids"
        multiple
        label="Posts"
        hint={posts.error?.message ?? (posts.data && free.length === 0 ? 'There are no such drafts.' : undefined)}
        options={free.map((p) => ({ value: p.id, label: `${str(p.values.title)} (${networkName(p.values.network)})` }))}
      />
    </FormDialog>
  );
}

/** `ids` in the order they go out; none for every draft. */
export function TimesDialog({ id, ids, onClose, onDone }: Of & Readonly<{ ids: string[] }>) {
  const { org } = usePortal();
  const form = useSchemaForm(timesSchema, {
    defaultValues: { how: 'gap', at: '', gapHours: '24' },
    onSubmit: async ({ how, at, gapHours }) => {
      await planPosts(org.slug, id, { ids, at: how === 'gap' ? instant(at) : '', gapHours });
      notifySuccess('Times are set. Nothing goes out before the launch.');
      onDone();
    },
  });
  const gap = form.watch('how') === 'gap';
  return (
    <FormDialog title={ids.length > 0 ? `Set the time of ${plural(ids.length, 'post', 'posts')}` : 'Set the times of all drafts'} submitLabel="Set times" onClose={onClose} form={form}>
      <FormSelect name="how" label="How" options={choices({ gap: 'One after the other', planner: 'At the planner\'s free posting times' })} />
      {gap && <FormDateTime name="at" label="First one goes out" />}
      {gap && <FormNumber name="gapHours" label="Hours between two posts" hint="0 sends them all at once." />}
    </FormDialog>
  );
}
