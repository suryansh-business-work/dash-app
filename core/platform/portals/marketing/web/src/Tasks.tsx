/** Tasks: what waits for the person who looks, with the post or profile it is about, and everybody's under the second tab. */
import { FormDate, FormDialog, formatDate, FormStaff, FormText, listQuery, moduleApi, ModuleSection, notifySuccess, notifyWarning, SectionHeader, sectionPath, useApi, usePortal, useSchemaForm, withQuery, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { completeTask, createRecord, str, type Page } from './api.ts';
import { Empty, FormRecord, Loading, plural, Problem, today, useModule } from './common.tsx';
import { toDoSchema, noteSchema } from './schemas.ts';

export function Tasks({ title }: Readonly<{ title: string }>) {
  const { session } = usePortal();
  const module = useModule('tasks');
  const [tab, setTab] = useState('mine');
  const me = session.user.email;
  const [adding, setAdding] = useState(false);
  const [added, setAdded] = useState(0);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={module.description} actions={<Button variant="contained" onClick={() => setAdding(true)}>New social to-do</Button>} />
      <Tabs value={tab} onChange={(_, v: string) => setTab(v)} aria-label="Whose tasks">
        <Tab value="mine" label="My tasks" />
        <Tab value="all" label="All tasks" />
      </Tabs>
      {tab === 'all' ? <ModuleSection key={added} module={module} title="All tasks" /> : (
        <OpenTasks key={added} filters={{ status: 'open' }} assignee={me} empty="Nothing waits for you. A task given to you shows up here." />
      )}
      {adding && (
        <HandWorkDialog
          me={me}
          onClose={() => setAdding(false)}
          onDone={() => {
            setAdding(false);
            setAdded(added + 1);
            notifySuccess('The to-do was added.');
          }}
        />
      )}
    </Stack>
  );
}

/** Open tasks as cards, to finish one by one or several at once. */
export function OpenTasks({ filters, assignee, empty }: Readonly<{ filters: Record<string, string>; assignee?: string; empty: string }>) {
  const { org } = usePortal();
  const tasks = useApi<Page>(withQuery(moduleApi(org.slug, 'tasks'), listQuery({ q: assignee, filters, sort: { field: 'dueDate', dir: 'asc' }, pageSize: 100 })));
  const [ticked, setTicked] = useState<string[]>([]);
  const [doing, setDoing] = useState<PortalRecord[] | null>(null);
  const [skipping, setSkipping] = useState(false);
  const finish = (what: PortalRecord[], skip = false) => {
    setSkipping(skip);
    setDoing(what);
  };
  if (!tasks.data) return tasks.error ? <Problem error={tasks.error} retry={tasks.reload} /> : <Loading />;
  // The search also finds the address in other texts.
  const items = tasks.data.items.filter((t) => !assignee || str(t.values.assignee).toLowerCase() === assignee.toLowerCase());
  const chosen = items.filter((t) => ticked.includes(t.id));
  return (
    <Stack spacing={2}>
      {items.length === 0 && <Empty>{empty}</Empty>}
      {chosen.length > 0 && <div><Button variant="contained" onClick={() => finish(chosen)}>Mark {chosen.length} done</Button></div>}
      {items.map((t) => {
        const name = str(t.values.title);
        const due = str(t.values.dueDate);
        const link = str(t.values.link);
        const post = str(t.values.post);
        return (
          <Paper key={t.id} variant="outlined" sx={{ p: 2 }}>
            <Stack spacing={1}>
              <FormControlLabel
                control={<Checkbox checked={ticked.includes(t.id)} onChange={(e) => setTicked(e.target.checked ? [...ticked, t.id] : ticked.filter((id) => id !== t.id))} />}
                label={<Typography variant="body2" sx={{ fontWeight: 600 }}>{name}</Typography>}
              />
              {due && <Typography variant="body2" color={due < today() ? 'error' : 'text.secondary'}>{due < today() ? 'Was due' : 'Due'} {formatDate(due)}</Typography>}
              {t.refs?.channel?.title && <Typography variant="body2" color="text.secondary">On {t.refs.channel.title}</Typography>}
              {str(t.values.body) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(t.values.body)}</Typography>}
              <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
                {post && <Button component={Link} to={`${sectionPath(org.slug, 'posts')}?post=${encodeURIComponent(post)}`} aria-label={`Open the post of ${name}`}>Open the post</Button>}
                {link && <Button href={link} target="_blank" rel="noreferrer">{t.values.kind === 'dm' ? 'Open profile' : 'Open link'}</Button>}
                <Button variant="outlined" onClick={() => finish([t])}>Mark done</Button>
                {!t.values.enrollment && <Button color="inherit" aria-label={`Skip ${name}`} onClick={() => finish([t], true)}>Skip</Button>}
              </Box>
            </Stack>
          </Paper>
        );
      })}
      {doing && (
        <DoneDialog
          tasks={doing}
          skip={skipping}
          onClose={() => setDoing(null)}
          onDone={() => {
            setDoing(null);
            setTicked([]);
            tasks.reload();
          }}
        />
      )}
    </Stack>
  );
}

function DoneDialog({ tasks, skip, onClose, onDone }: Readonly<{ tasks: PortalRecord[]; skip: boolean; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const one = tasks.length === 1;
  const form = useSchemaForm(noteSchema, {
    defaultValues: { note: '' },
    onSubmit: async ({ note }) => {
      if (one) await completeTask(org.slug, tasks[0]!.id, note, skip);
      else {
        const results = await Promise.allSettled(tasks.map((t) => completeTask(org.slug, t.id, note)));
        const failed = results.filter((r) => r.status === 'rejected').length;
        if (failed > 0) notifyWarning(`${results.length - failed} done, ${failed} could not be closed.`);
        else notifySuccess(`${results.length} done.`);
      }
      onDone();
    },
  });
  const title = one ? 'Mark it done' : `Mark ${plural(tasks.length, 'task', 'tasks')} done`;
  return (
    <FormDialog title={skip ? 'Skip it' : title} description={one ? str(tasks[0]!.values.title) : 'The note goes on each of them.'} submitLabel={skip ? 'Skip' : 'Done'} onClose={onClose} form={form}>
      <FormText name="note" label="Note (optional)" multiline minRows={2} />
    </FormDialog>
  );
}

/** What networks let nobody do from outside, with the steps in their own app. */
const HAND: Record<string, [string, string]> = {
  highlight: ['Add a story to a highlight', 'Open the story in the Instagram app.\nPress Highlight at the bottom.\nPick the highlight, or make a new one.'],
  pin: ['Pin a post to the profile', 'Open the post in the app of the network.\nOpen its menu.\nPick the entry that pins it to the profile.'],
  bio: ['Change the link in the profile', 'Open the profile in the app of the network.\nPress Edit profile.\nChange the link and save.'],
  music: ['Add music to a reel or story', 'Open the draft in the app of the network.\nPress the music sign and pick a song.\nPublish it.'],
  other: ['Something else', ''],
};

function HandWorkDialog({ me, onClose, onDone }: Readonly<{ me: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(toDoSchema, {
    defaultValues: { title: HAND.highlight![0], steps: HAND.highlight![1], link: '', channel: '', assignee: me, due: '' },
    onSubmit: async ({ title, steps, link, channel, assignee, due }) => {
      await createRecord(org.slug, 'tasks', { title, kind: 'social', status: 'open', body: steps || null, link: link || null, channel: channel || null, assignee, dueDate: due || null });
      onDone();
    },
  });
  const [what, setWhat] = useState('highlight');
  return (
    <FormDialog title="New social to-do" description="For what a network lets nobody do from outside its own app." submitLabel="Add it" onClose={onClose} form={form}>
      <TextField
        select fullWidth label="What it is" value={what}
        onChange={(e) => {
          const next = e.target.value;
          setWhat(next);
          form.setValue('title', next === 'other' ? '' : HAND[next]![0]);
          form.setValue('steps', HAND[next]![1]);
        }}
      >
        {Object.entries(HAND).map(([k, [label]]) => <MenuItem key={k} value={k}>{label}</MenuItem>)}
      </TextField>
      <FormText name="title" label="Title" />
      <FormStaff name="assignee" label="Who does it" />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormRecord name="channel" module="channels" label="Account" none="No account" />
          <FormText name="link" label="Link (optional)" hint="The story, post or profile it is about." />
          <FormText name="steps" label="Steps" multiline minRows={3} />
          <FormDate name="due" label="Due day (optional)" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
