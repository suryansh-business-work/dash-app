/** One manual test case: its steps, what happened when people ran it, its comments, bugs and automated test. */
import {
  canManage, Card, DetailHero, DetailPage, Empty, Form, formatDateTime, FormDialog, FormSubmit, FormText, KeyValues, Loading, notifySuccess, orgApi, Problem, request, StatusChip,
  useApi, useChoices, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { MAX_FILES, numberOf, textOf, type CaseChanges, type CaseDeleted, type CasePage } from './api.ts';
import { CaseDialog } from './CaseDialog.tsx';
import { BugChip, Chip, Due, filesOf, Gallery, Plain, Rows, Severity, To, useAct, useLink, useUrl } from './common.tsx';
import { commentSchema, deleteCaseSchema } from './schemas.ts';

function Steps({ page }: Readonly<{ page: CasePage }>) {
  const before = textOf(page.case, 'preconditions');
  return (
    <Stack spacing={1.5}>
      {before && <Card title="Before you start"><Plain>{before}</Plain></Card>}
      {page.steps.length === 0 ? <Empty>No steps yet. Edit the case to add them.</Empty> : (
        <Rows label="Steps" heads={['#', 'What to do', 'What should happen']}>
          {page.steps.map((step, i) => (
            // Two steps may say the same: only the place tells them apart.
            <TableRow key={i}><TableCell>{i + 1}</TableCell><TableCell>{step.action}</TableCell><TableCell>{step.expected || '—'}</TableCell></TableRow>
          ))}
        </Rows>
      )}
    </Stack>
  );
}

function History({ page }: Readonly<{ page: CasePage }>) {
  const link = useLink();
  if (page.history.length === 0) return <Empty>Nobody has run this case yet. Start a run under <To inText href={link('manual-runs')}>Manual runs</To>.</Empty>;
  return (
    <Rows label="History" heads={['Run', 'Result', 'Note', 'By', 'When']}>
      {page.history.map((h) => (
        <TableRow key={h.id}>
          <TableCell>{h.run && <To href={link('manual-runs', { run: h.run.id })}>{h.run.title ?? 'A deleted run'}</To>}</TableCell>
          <TableCell><Chip value={h.status} /></TableCell>
          <TableCell sx={{ overflowWrap: 'anywhere' }}>{h.note}</TableCell>
          <TableCell>{h.by}</TableCell>
          <TableCell>{h.at && formatDateTime(h.at)}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

const WHAT: Record<string, string> = { created: 'wrote this case', deleted: 'deleted it', restored: 'put it back', updated: 'changed it' };

/** Who changed what, the newest first. */
function Changes({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<CaseChanges>(`${orgApi(org.slug)}/cases/${id}/changes`);
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  if (data.items.length === 0) return <Empty>No change was noted yet. Changes show here a moment after they are saved.</Empty>;
  return (
    <Stack component="ul" aria-label="Changes" spacing={1.5} sx={{ listStyle: 'none', m: 0, p: 0 }}>
      {data.items.map((c) => (
        <Box component="li" key={c.id} sx={{ borderBottom: 1, borderColor: 'divider', pb: 1 }}>
          <Typography variant="body2">{c.by} {WHAT[c.what] ?? 'changed it'}</Typography>
          <Typography variant="caption" color="text.secondary" component="div">{formatDateTime(c.at)}</Typography>
          {c.changes.map((x) => (
            <Box key={x.field} sx={{ mt: 0.75 }}>
              <Typography variant="subtitle2">{x.field}</Typography>
              {x.from !== null && <Box component="del" sx={{ display: 'block', color: 'text.secondary' }}><Plain>{x.from || 'Empty'}</Plain></Box>}
              <Box component="ins" sx={{ display: 'block', textDecoration: 'none' }}><Plain>{x.to || 'Empty'}</Plain></Box>
            </Box>
          ))}
        </Box>
      ))}
    </Stack>
  );
}

/** What a comment says, to change by its writer. */
function EditComment({ path, body, onDone, onClose }: Readonly<{ path: string; body: string; onDone: () => void; onClose: () => void }>) {
  const form = useSchemaForm(commentSchema, {
    defaultValues: { body },
    onSubmit: async (comment) => {
      await request(path, { method: 'PUT', body: comment });
      notifySuccess('Comment changed.');
      onDone();
    },
  });
  return (
    <Form form={form} label="Edit comment">
      <FormText name="body" label="Your comment" multiline minRows={2} slotProps={{ htmlInput: { maxLength: 2000 } }} />
      <Stack direction="row" spacing={1}><FormSubmit>Save comment</FormSubmit><Button color="inherit" onClick={onClose}>Cancel</Button></Stack>
    </Form>
  );
}

function Comments({ id, page, reload }: Readonly<{ id: string; page: CasePage; reload: () => void }>) {
  const { org, session } = usePortal();
  const { busy, act } = useAct();
  const [editing, setEditing] = useState('');
  const base = `${orgApi(org.slug)}/cases/${id}/comments`;
  const form = useSchemaForm(commentSchema, {
    defaultValues: { body: '' },
    onSubmit: async (comment) => {
      await request(base, { method: 'POST', body: comment });
      notifySuccess('Comment added.');
      form.reset();
      reload();
    },
  });
  const remove = (comment: string) => act(async () => {
    await request(`${base}/${comment}`, { method: 'DELETE' });
    reload();
  }, 'Comment deleted.');
  return (
    <Stack spacing={1.5}>
      {page.comments.length === 0 && <Empty>No comments yet.</Empty>}
      {page.comments.map((c) => (
        <Box key={c.id} component="article" aria-label={`Comment by ${c.by}`} sx={{ borderBottom: 1, borderColor: 'divider', pb: 1 }}>
          <Stack direction="row" sx={{ alignItems: 'center' }}>
            <Typography variant="caption" color="text.secondary" sx={{ flexGrow: 1 }}>{c.by}{c.at && ` · ${formatDateTime(c.at)}`}{c.editedAt && ' · edited'}</Typography>
            {c.by === session.user.email && <Button color="inherit" disabled={busy} onClick={() => setEditing(c.id)}>Edit</Button>}
            {(c.by === session.user.email || canManage(session, org)) && <Button color="inherit" disabled={busy} onClick={() => void remove(c.id)}>Delete</Button>}
          </Stack>
          {editing === c.id
            ? <EditComment path={`${base}/${c.id}`} body={c.body} onClose={() => setEditing('')} onDone={() => { setEditing(''); reload(); }} />
            : <Plain>{c.body}</Plain>}
        </Box>
      ))}
      <Form form={form} label="New comment">
        <FormText name="body" label="Comment" multiline minRows={2} slotProps={{ htmlInput: { maxLength: 2000 } }} />
        <Box><FormSubmit>Add comment</FormSubmit></Box>
      </Form>
    </Stack>
  );
}

/** Asks why before a case goes: the reason is kept, and told to Uploads with each file that goes with it. */
function DeleteDialog({ id, version, files, onDone, onClose }: Readonly<{ id: string; version: number; files: number; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(deleteCaseSchema, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => {
      const done = await request<CaseDeleted>(`${orgApi(org.slug)}/cases/${id}/delete`, { method: 'POST', body: { reason, version } });
      const kept = done.filesKept.length > 0 ? ` ${done.filesKept.length === 1 ? 'A file' : 'Files'} another case or bug also holds stayed.` : '';
      notifySuccess(`Test case deleted.${done.filesRemoved.length > 0 ? ` ${done.filesRemoved.length} ${done.filesRemoved.length === 1 ? 'file' : 'files'} went with it.` : ''}${kept}`);
      onDone();
    },
  });
  const about = files > 0 ? `Its ${files === 1 ? 'file is' : `${files} files are`} deleted with it, unless another case or bug also holds ${files === 1 ? 'it' : 'them'}. ` : '';
  return (
    <FormDialog form={form} title="Delete this test case?" description={`${about}Runs that already have it keep their results.`} submitLabel="Delete case" danger onClose={onClose}>
      <FormText name="reason" label="Why is it deleted?" multiline minRows={2} slotProps={{ htmlInput: { maxLength: 500 } }} />
    </FormDialog>
  );
}

export function CaseDetail({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const url = useUrl();
  const link = useLink();
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const stages = useChoices('cases', 'stage');
  const priorities = useChoices('cases', 'priority');
  const types = useChoices('cases', 'caseType');
  const areas = useChoices('cases', 'area');
  const environments = useChoices('cases', 'environment');
  const { data, error, reload } = useApi<CasePage>(`${orgApi(org.slug)}/cases/${id}/page`);

  if (!data) return <DetailPage backTo={link('cases')} backLabel="All test cases" hero={null} loading={!error} error={error} onRetry={reload} />;
  const { case: record } = data;
  const t = (key: string) => textOf(record, key);
  const minutes = numberOf(record, 'estimateMinutes');

  const files = filesOf(record.values.attachments);

  return (
    <>
      <DetailPage
        backTo={link('cases')} backLabel="All test cases"
        hero={
          <DetailHero
            title={t('title')} subtitle={[record.refs?.project?.title, record.refs?.suite?.title].filter(Boolean).join(' · ')} tags={record.values.tags as string[] | undefined ?? []}
            chips={
              <>
                {t('stage') && <StatusChip label={stages.label(t('stage'))} tone="info" />}
                <Severity value={t('priority')} label={priorities.label(t('priority'))} />
                {t('caseType') && <StatusChip label={types.label(t('caseType'))} />}
                {record.values.retired === true && <StatusChip label="Retired" tone="warn" />}
              </>
            }
            actions={
              <>
                <Button color="inherit" variant="outlined" onClick={() => setEditing(true)}>Edit</Button>
                <Button color="error" variant="outlined" onClick={() => setDeleting(true)}>Delete</Button>
              </>
            }
          />
        }
        tabs={[
          { value: 'steps', label: 'Steps', count: data.steps.length, content: <Steps page={data} /> },
          { value: 'history', label: 'History', count: data.history.length, content: <History page={data} /> },
          { value: 'comments', label: 'Comments', count: data.comments.length, content: <Comments id={id} page={data} reload={reload} /> },
          { value: 'changes', label: 'Changes', content: <Changes key={record.version} id={id} /> },
        ]}
        side={
          <>
            <Card title="Details">
              <KeyValues columns={1} items={[
                ['Due', t('dueDate') && <Due day={t('dueDate')} waits={record.values.retired !== true} />],
                ['App or area', t('area') && areas.label(t('area'))], ['Environment', t('environment') && environments.label(t('environment'))],
                ['Assignee', t('assignee')], ['Minutes to run', minutes === null ? null : String(minutes)],
                ['Requirement or ticket', t('reference') && <Link href={t('reference')} target="_blank" rel="noreferrer">{t('reference')}</Link>],
                ['Changed', `${formatDateTime(record.updatedAt)} by ${record.updatedBy}`],
              ]} />
            </Card>
            <Card title={`Pictures and files (${files.length} of ${MAX_FILES})`}>
              {files.length === 0 ? <Empty>Nothing attached. Edit the case to add up to {MAX_FILES} pictures or documents.</Empty> : <Gallery files={files} />}
            </Card>
            {t('automatedBy') && (
              <Card title="Automated test">
                <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{t('automatedBy')}</Typography>
                {data.automated
                  ? <Stack direction="row" spacing={1} sx={{ alignItems: 'center', mt: 0.5 }}><Chip value={data.automated.status} /><span>{formatDateTime(data.automated.at)}</span></Stack>
                  : <Empty>No run has a test of this name yet.</Empty>}
              </Card>
            )}
            <Card title="Bugs">
              {data.bugs.length === 0 ? <Empty>No bugs.</Empty> : <Stack spacing={0.75}>{data.bugs.map((b) => <BugChip key={b.id} bug={b} />)}</Stack>}
            </Card>
          </>
        }
      />
      {deleting && <DeleteDialog id={id} version={record.version} files={files.length} onClose={() => setDeleting(false)} onDone={() => { setDeleting(false); url.set({ case: '' }); }} />}
      {editing && <CaseDialog record={record} steps={data.steps} onClose={() => setEditing(false)} onSaved={() => { setEditing(false); reload(); }} />}
    </>
  );
}
