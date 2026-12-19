/** Tasks: what waits for the person who looks, with the post or profile it is about, and everybody's under the second tab. */
import { FormDialog, formatDate, FormText, listQuery, moduleApi, ModuleSection, notifySuccess, notifyWarning, SectionHeader, sectionPath, useApi, usePortal, useSchemaForm, withQuery, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { completeTask, str, type Page } from './api.ts';
import { Empty, Loading, plural, Problem, today, useModule } from './common.tsx';
import { noteSchema } from './schemas.ts';

export function Tasks({ title }: Readonly<{ title: string }>) {
  const { session } = usePortal();
  const module = useModule('tasks');
  const [tab, setTab] = useState('mine');
  const me = session.user.email;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={module.description} />
      <Tabs value={tab} onChange={(_, v: string) => setTab(v)} aria-label="Whose tasks">
        <Tab value="mine" label="My tasks" />
        <Tab value="all" label="All tasks" />
      </Tabs>
      {tab === 'all' ? <ModuleSection module={module} title="All tasks" /> : (
        <OpenTasks filters={{ status: 'open' }} assignee={me} empty="Nothing waits for you. A task given to you shows up here." />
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
  if (!tasks.data) return tasks.error ? <Problem error={tasks.error} retry={tasks.reload} /> : <Loading />;
  // The search also finds the address in other texts.
  const items = tasks.data.items.filter((t) => !assignee || str(t.values.assignee).toLowerCase() === assignee.toLowerCase());
  const chosen = items.filter((t) => ticked.includes(t.id));
  return (
    <Stack spacing={2}>
      {items.length === 0 && <Empty>{empty}</Empty>}
      {chosen.length > 0 && <div><Button variant="contained" onClick={() => setDoing(chosen)}>Mark {chosen.length} done</Button></div>}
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
              {str(t.values.body) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(t.values.body)}</Typography>}
              <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
                {post && <Button component={Link} to={`${sectionPath(org.slug, 'posts')}?post=${encodeURIComponent(post)}`} aria-label={`Open the post of ${name}`}>Open the post</Button>}
                {link && <Button href={link} target="_blank" rel="noreferrer">{t.values.kind === 'dm' ? 'Open profile' : 'Open link'}</Button>}
                <Button variant="outlined" onClick={() => setDoing([t])}>Mark done</Button>
              </Box>
            </Stack>
          </Paper>
        );
      })}
      {doing && (
        <DoneDialog
          tasks={doing}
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

function DoneDialog({ tasks, onClose, onDone }: Readonly<{ tasks: PortalRecord[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const one = tasks.length === 1;
  const form = useSchemaForm(noteSchema, {
    defaultValues: { note: '' },
    onSubmit: async ({ note }) => {
      if (one) await completeTask(org.slug, tasks[0]!.id, note);
      else {
        const results = await Promise.allSettled(tasks.map((t) => completeTask(org.slug, t.id, note)));
        const failed = results.filter((r) => r.status === 'rejected').length;
        if (failed > 0) notifyWarning(`${results.length - failed} done, ${failed} could not be closed.`);
        else notifySuccess(`${results.length} done.`);
      }
      onDone();
    },
  });
  return (
    <FormDialog title={one ? 'Mark it done' : `Mark ${plural(tasks.length, 'task', 'tasks')} done`} description={one ? str(tasks[0]!.values.title) : 'The note goes on each of them.'} submitLabel="Done" onClose={onClose} form={form}>
      <FormText name="note" label="Note (optional)" multiline minRows={2} />
    </FormDialog>
  );
}
