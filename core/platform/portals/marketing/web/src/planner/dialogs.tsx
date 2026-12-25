/** The planner's dialogs: changing many posts, stopping publishing, the settings, and ideas from the AI. */
import {
  FormAutocomplete, FormDateTime, FormDialog, FormField, FormNumber, FormRows, FormSelect, FormSwitch, FormText, FormTime, notifySuccess, notifyWarning, useChoices, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { createRecord } from '../api.ts';
import { choices, useRun } from '../common.tsx';
import { bulkSchemas, ideasSchema, plannerSchema, reasonSchema } from '../schemas.ts';
import { bulkPosts, findIdeas, savePlanner, setGuard, type Idea, type Planner } from './api.ts';
import { LabelColors } from './Labels.tsx';
import { bulkText, entries, WEEKDAYS } from './rules.ts';

type Close = Readonly<{ onClose: () => void; onDone: () => void }>;
const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } } as const;

const BULK = { schedule: 'Plan', shift: 'Move', labels: 'Label' };

/** Planning, moving or labelling many posts at once. */
export function BulkDialog({ action, ids, labels, onClose, onDone }: Close & Readonly<{ action: keyof typeof BULK; ids: string[]; labels: string[] }>) {
  const { org } = usePortal();
  const form = useSchemaForm(bulkSchemas[action], {
    defaultValues: { at: '', gap: '24', amount: '1', unit: 'days', add: [] as string[], remove: [] as string[] },
    onSubmit: async (values) => {
      const r = await bulkPosts(org.slug, { ids, action, ...('at' in values ? { at: new Date(values.at).toISOString(), gap_hours: values.gap } : values) });
      (r.failed > 0 ? notifyWarning : notifySuccess)(bulkText(r, 'changed'));
      onDone();
    },
  });
  const tags = { options: labels.map((l) => ({ value: l, label: l })), multiple: true, freeSolo: true, hint: 'Pick one, or type one and press Enter.' };
  return (
    <FormDialog title={`${BULK[action]} ${ids.length} ${ids.length === 1 ? 'post' : 'posts'}`} submitLabel="Change them" onClose={onClose} form={form}>
      {action === 'schedule' && (
        <Box sx={two}>
          <FormDateTime name="at" label="First one goes out" />
          <FormNumber name="gap" label="Hours between two posts" hint="0 sends them all at once." />
        </Box>
      )}
      {action === 'shift' && (
        <Box sx={two}>
          <FormNumber name="amount" label="How far" hint="Below zero moves them earlier." />
          <FormSelect name="unit" label="Unit" options={choices({ days: 'days', hours: 'hours', minutes: 'minutes' })} />
        </Box>
      )}
      {action === 'labels' && <><FormAutocomplete name="add" label="Add labels" {...tags} /><FormAutocomplete name="remove" label="Take labels off" {...tags} /></>}
    </FormDialog>
  );
}

export function StopDialog({ onClose, onDone }: Close) {
  const { org } = usePortal();
  const form = useSchemaForm(reasonSchema, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => {
      await setGuard(org.slug, true, reason);
      onDone();
    },
  });
  return (
    <FormDialog
      title="Stop all publishing?"
      description="Nothing goes to any network until somebody starts it again. Planned posts wait."
      submitLabel="Stop publishing"
      danger
      onClose={onClose}
      form={form}
    >
      <FormText name="reason" label="Why" hint="The team sees this." />
    </FormDialog>
  );
}

export function SettingsDialog({ planner, onClose, onDone }: Close & Readonly<{ planner: Planner }>) {
  const { org } = usePortal();
  const s = planner.settings;
  const networks = planner.rules.map((r) => ({ value: r.id, label: r.name }));
  const form = useSchemaForm(plannerSchema, {
    defaultValues: {
      approvalRequired: s.approvalRequired, voice: s.voice, minScore: String(s.minScore), autoCheck: s.autoCheck, parameters: s.parameters.join('\n'), labels: s.labels.join('\n'), labelColors: s.labelColors,
      goals: Object.fromEntries(Object.entries(s.goals).map(([n, g]) => [n, String(g)])) as Record<string, string>,
      times: s.times.map((t) => ({ ...t, weekday: String(t.weekday) })), hashtagGroups: s.hashtagGroups.map((g) => ({ name: g.name, tags: g.tags.join(', ') })),
    },
    onSubmit: async ({ parameters, labels, goals, hashtagGroups, ...values }) => {
      await savePlanner(org.slug, {
        ...s, ...values, parameters: parameters.split('\n').map((l) => l.trim()).filter(Boolean), labels: entries(labels),
        goals: Object.fromEntries(Object.entries(goals).flatMap(([n, g]) => (g === '' ? [] : [[n, Number(g)]]))),
        hashtagGroups: hashtagGroups.map((g) => ({ name: g.name, tags: entries(g.tags.replaceAll('#', ' ').replaceAll(' ', ',')) })),
      });
      onDone();
    },
  });
  return (
    <FormDialog title="Planner settings" maxWidth="md" onClose={onClose} form={form}>
      <FormSwitch name="approvalRequired" label="Members send posts for approval; only owners and admins publish" />
      <MoreFields title={t('AI checks')}>
        <Stack spacing={2.5}>
          <FormText name="voice" label="How your captions sound" hint="The AI writes like this: friendly, short, no slang." multiline />
          <FormText name="parameters" label="What the AI checks" hint="One a line." multiline minRows={3} />
          <FormNumber name="minScore" label="Lowest good score" hint="From 0 to 100. Posts below it are marked." />
          <FormSwitch name="autoCheck" label="Check a post with AI by itself after it was saved" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Post labels')}>
        <Stack spacing={2.5}>
          <FormText name="labels" label="Labels" hint="One a line. People can still type others." multiline />
          <FormField<Record<string, string>> name="labelColors">
            {({ value, onChange, error }) => <LabelColors names={entries(form.watch('labels'))} colors={value} onChange={onChange} error={error} />}
          </FormField>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Posts a week')}>
        <FormField<Record<string, string>> name="goals">
          {({ value, onChange, error }) => (
            <>
              <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', sm: 'repeat(3, 1fr)' } }}>
                {networks.map((n) => <TextField key={n.value} label={n.label} type="number" value={value[n.value] ?? ''} onChange={(e) => onChange({ ...value, [n.value]: e.target.value })} error={Boolean(error)} />)}
              </Box>
              {error && <Typography variant="body2" color="error" role="alert">{error}</Typography>}
            </>
          )}
        </FormField>
      </MoreFields>
      <MoreFields title={t('Posting times')}>
        <FormRows name="times" label="Posting times" newRow={() => ({ weekday: '1', time: '10:00', network: '' })} addLabel="Add a time" max={70}>
          {(nameOf, i) => (
            <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' } }}>
              <FormSelect name={nameOf('weekday')} label={`Day ${i + 1}`} options={WEEKDAYS.map((label, d) => ({ value: String(d + 1), label }))} />
              <FormTime name={nameOf('time')} label={`Time ${i + 1}`} />
              <FormSelect name={nameOf('network')} label={`Network ${i + 1}`} none="Every network" options={networks} />
            </Box>
          )}
        </FormRows>
      </MoreFields>
      <MoreFields title={t('Hashtag groups')}>
        <FormRows name="hashtagGroups" label="Hashtag groups" newRow={() => ({ name: '', tags: '' })} addLabel="Add a group">
          {(nameOf, i) => (
            <Box sx={two}>
              <FormText name={nameOf('name')} label={`Group name ${i + 1}`} />
              <FormText name={nameOf('tags')} label={`Hashtags ${i + 1}`} />
            </Box>
          )}
        </FormRows>
      </MoreFields>
    </FormDialog>
  );
}

/** Ideas from the AI: keep one as content for later, or write the post right away. */
export function IdeasDialog({ onClose, onWrite }: Readonly<{ onClose: () => void; onWrite: (idea: Idea) => void }>) {
  const { org } = usePortal();
  const format = useChoices('content', 'format');
  const channel = useChoices('content', 'channel');
  const [ideas, setIdeas] = useState<Idea[] | null>(null);
  const [kept, setKept] = useState<string[]>([]);
  const [busy, run] = useRun();
  const form = useSchemaForm(ideasSchema, {
    defaultValues: { topic: '', count: '5' },
    onSubmit: async ({ topic, count }) => setIdeas((await findIdeas(org.slug, topic, count)).ideas),
  });
  const keep = (i: Idea) => run(async () => {
    await createRecord(org.slug, 'content', { title: i.title, brief: i.brief, status: 'idea', channel: i.channel || channel.initial('website'), format: format.initial('social-post') });
    setKept((k) => [...k, i.title]);
  }, 'Kept under Content.');
  return (
    <FormDialog
      title="Ideas from the AI"
      description="Say what you want to talk about. Ideas you already planned are left out."
      submitLabel={ideas ? 'Find others' : 'Find ideas'}
      busyLabel="Thinking…"
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      <FormText name="topic" label="Topic" multiline />
      <FormSelect name="count" label="How many" options={['3', '5', '10'].map((n) => ({ value: n, label: n }))} sx={{ maxWidth: 160 }} />
      {ideas?.length === 0 && <Typography variant="body2">The AI found nothing new. Try another topic.</Typography>}
      {ideas?.map((i) => (
        <Paper key={i.title} variant="outlined" sx={{ p: 2 }}>
          <Stack spacing={1}>
            <Typography variant="h3" component="h3">{i.title}</Typography>
            <Typography variant="body2">{i.brief}</Typography>
            {i.channel && <Typography variant="body2" color="text.secondary">For {channel.label(i.channel)}</Typography>}
            <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
              <Button onClick={() => onWrite(i)} aria-label={`Write the post: ${i.title}`}>Write the post</Button>
              <Button disabled={busy || kept.includes(i.title)} onClick={() => void keep(i)} aria-label={`${kept.includes(i.title) ? 'Kept' : 'Keep for later'}: ${i.title}`}>{kept.includes(i.title) ? 'Kept' : 'Keep for later'}</Button>
            </Box>
          </Stack>
        </Paper>
      ))}
    </FormDialog>
  );
}
