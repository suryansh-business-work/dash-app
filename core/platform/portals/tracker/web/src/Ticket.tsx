/** One task at its own address: what it is, its files, the tasks of an epic, comments, and everything that ever changed. */
import {
  ActionButton, act, Card, ChangeLogDrawer, DetailHero, DetailPage, Empty, FileChips, fileList, Form, formatDate, formatDateTime, FormDialog, FormFile, FormSubmit, FormText, KeyValues, Loaded,
  moduleApi, msg, orgApi, Picker, recordApi, refTitle, request, rules, send, StaffPicker, StatusChip, t, useApi, useChoices, useConfirm, useOrgStream, usePortal, useSchemaForm, y, type PortalRecord,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Facts } from './Board.tsx';
import { TaskForm } from './BoardForms.tsx';
import { type BoardPage, PRIORITY, type TicketPage, TYPE } from './tickets.ts';

const words = (r: PortalRecord, key: string): string => String(r.values[key] ?? '');

const COMMENT = y.object({ text: rules.text(5000).required(msg('Write something first')), files: y.array().default([]) });

function Comments({ page, reload }: Readonly<{ page: TicketPage; reload: () => void }>) {
  const { org, session } = usePortal();
  const { task, comments, mayPlan } = page;
  const form = useSchemaForm(COMMENT, {
    defaultValues: { text: '', files: [] },
    onSubmit: async (values) => {
      await request(moduleApi(org.slug, 'comments'), { method: 'POST', body: { values: { ...values, task: task.id, about: words(task, 'key') } } });
      form.reset();
      reload();
    },
  });
  const remove = async (id: string) => { if (await act(() => request(recordApi(org.slug, 'comments', id), { method: 'DELETE' }), t('Comment deleted.'))) reload(); };
  return (
    <Card title={t('Comments')}>
      <Stack spacing={2}>
        {comments.length === 0 && <Empty>{t('No comments yet.')}</Empty>}
        {comments.map((c) => (
          <Box key={c.id} component="article" aria-label={t('Comment by {{name}}', { name: c.name })} sx={{ borderBottom: 1, borderColor: 'divider', pb: 1 }}>
            <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
              <Typography variant="caption" color="text.secondary" sx={{ flexGrow: 1 }}>{`${c.name} · ${formatDateTime(c.createdAt)}`}</Typography>
              {(mayPlan || c.values.author === session.user.email) && <Button size="small" color="inherit" onClick={() => void remove(c.id)}>{t('Delete')}</Button>}
            </Stack>
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{words(c, 'text')}</Typography>
            <FileChips files={fileList(c.values.files)} org={org.slug} />
          </Box>
        ))}
        <Form form={form} label={t('New comment')}>
          <FormText name="text" label={t('Comment')} multiline minRows={2} />
          <FormFile name="files" label={t('Files')} multiple />
          <Box><FormSubmit>{t('Add comment')}</FormSubmit></Box>
        </Form>
      </Stack>
    </Card>
  );
}

/** Sends the task to colleagues by email. */
function Share({ task, onClose }: Readonly<{ task: PortalRecord; onClose: () => void }>) {
  const { org } = usePortal();
  const [to, setTo] = useState<string[]>([]);
  const form = useSchemaForm(y.object({ note: rules.text(1000) }), {
    defaultValues: { note: '' },
    onSubmit: async ({ note }) => { if (await act(() => send('POST', `${orgApi(org.slug)}/tickets/${words(task, 'key')}/share`, { to, note }), t('Sent.'))) onClose(); },
  });
  return (
    <FormDialog form={form} title={t('Share {{record}}', { record: words(task, 'key') })} description={t('They get an email with a link to this task.')} submitLabel={t('Send')} disabled={to.length === 0} onClose={onClose}>
      <StaffPicker label={t('Add a colleague')} value={null} onChange={(member) => setTo((now) => [...new Set([...now, member!.email])])} />
      <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>{to.map((email) => <Chip key={email} label={email} onDelete={() => setTo((now) => now.filter((e) => e !== email))} />)}</Stack>
      <FormText name="note" label={t('Note')} multiline minRows={2} />
    </FormDialog>
  );
}

function Details({ page, reload, onOpen, onGone }: Readonly<{ page: TicketPage; reload: () => void; onOpen: (key: string) => void; onGone: () => void }>) {
  const { definition, org } = usePortal();
  const confirm = useConfirm();
  const [open, setOpen] = useState<'edit' | 'share' | 'log' | null>(null);
  const type = useChoices('tasks', 'type');
  const priority = useChoices('tasks', 'priority');
  const { task, parts, columns, mayPlan } = page;
  const project = words(task, 'project');
  const board = useApi<BoardPage>(open === 'edit' ? `${orgApi(org.slug)}/board?project=${project}` : null);
  const [key, title] = [words(task, 'key'), words(task, 'title')];
  const epic = refTitle(task, 'epic');
  const link = words(task, 'link');
  const labels = task.values.labels as string[] | null;
  const move = async (column: string) => { if (await act(() => send('POST', `${orgApi(org.slug)}/board/move`, { task: task.id, column }), t('Moved.'))) reload(); };
  const remove = async () => {
    if (!await confirm({ title: t('Delete {{record}}?', { record: key }), message: t('Time already recorded on it stays.'), confirmLabel: t('Delete'), destructive: true })) return;
    if (await act(() => request(recordApi(org.slug, 'tasks', task.id), { method: 'DELETE' }), t('Task deleted.'))) onGone();
  };
  return (
    <DetailPage
      backTo={`/o/${org.slug}/board?project=${project}`} backLabel={t('Board')}
      hero={(
        <DetailHero
          title={title} subtitle={`${key} · ${refTitle(task, 'project')}`} tags={labels ?? []}
          chips={<><StatusChip label={type.label(task.values.type)} tone={TYPE[words(task, 'type')]} /><StatusChip label={priority.label(task.values.priority)} tone={PRIORITY[words(task, 'priority')]} /></>}
          actions={(
            <>
              <Picker label={t('Column')} value={words(task, 'column')} options={columns.map((c) => ({ value: c.id, label: c.name }))} onChange={(v) => void move(v)} />
              <ActionButton label={t('Edit')} onClick={() => setOpen('edit')} />
              <ActionButton label={t('Copy link')} onClick={() => void act(() => navigator.clipboard.writeText(`${window.location.origin}/o/${org.slug}/board/${key}`), t('Link copied.'))} />
              <ActionButton label={t('Share')} onClick={() => setOpen('share')} />
              <ActionButton label={t('Change log')} onClick={() => setOpen('log')} />
              {mayPlan && <ActionButton label={t('Delete')} onClick={() => void remove()} />}
            </>
          )}
        />
      )}
      side={(
        <Card title={t('Details')}>
          <KeyValues
            columns={1} items={[
              [t('Whose task'), words(task, 'assignee')], [t('Asked by'), words(task, 'reporter')], [t('Due'), formatDate(words(task, 'dueDate'))], [t('Points'), words(task, 'points')],
              [t('Estimate in hours'), words(task, 'estimateHours')], [t('Sprint'), refTitle(task, 'sprint') || t('Backlog')], [t('Milestone'), refTitle(task, 'milestone')], [t('Epic'), epic],
              [t('Link'), link && <Link href={link} target="_blank" rel="noopener noreferrer">{link}</Link>],
            ]}
          />
        </Card>
      )}
    >
      <Stack spacing={2}>
        <Card title={t('Description')}>
          {words(task, 'notes') ? <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{words(task, 'notes')}</Typography> : <Empty>{t('No description.')}</Empty>}
          <FileChips files={fileList(task.values.files)} org={org.slug} />
        </Card>
        {parts.length > 0 && (
          <Card title={t('Tasks of this epic')}>
            <Stack component="ul" sx={{ listStyle: 'none', m: 0, p: 0, gap: 1.5 }}>
              {parts.map((part) => <li key={part.id}><Link component="button" onClick={() => onOpen(part.key)}>{`${part.key} ${part.title}`}</Link><Facts task={part} /></li>)}
            </Stack>
          </Card>
        )}
        <Comments page={page} reload={reload} />
      </Stack>
      {open === 'edit' && board.data?.board && <TaskForm board={board.data.board} record={task} onClose={() => setOpen(null)} onSaved={() => { setOpen(null); reload(); }} />}
      {open === 'share' && <Share task={task} onClose={() => setOpen(null)} />}
      {open === 'log' && <ChangeLogDrawer module={definition.modules.find((m) => m.id === 'tasks')!} record={task.id} onClose={() => setOpen(null)} />}
    </DetailPage>
  );
}

export function Ticket({ named, onOpen, onGone }: Readonly<{ named: string; onOpen: (key: string) => void; onGone: () => void }>) {
  const { org } = usePortal();
  const state = useApi<TicketPage>(`${orgApi(org.slug)}/tickets/${encodeURIComponent(named)}`);
  useOrgStream({ record: state.reload }, { onResync: state.reload });
  return <Loaded state={state}>{(page) => <Details page={page} reload={state.reload} onOpen={onOpen} onGone={onGone} />}</Loaded>;
}
