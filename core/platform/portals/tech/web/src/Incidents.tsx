/** Incidents: one incident's updates, newest first, the form that posts the next one, and all the records. */
import {
  canManage, Card, dates, formatDateTime, FormDate, FormDialog, FormSelect, FormText, KeyValues, listQuery, moduleApi, PanelSection, type PortalRecord, recordApi, type RecordPage, request, SectionHeader, StatusChip,
  useConfirm, usePortal, useSchemaForm, withQuery,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { incidentMailsPath, postUpdate, removeUpdate, rewordUpdate, str, timelinePath, type Mail, type Timeline, type Update } from './api.ts';
import { EmbeddedModule, Empty, Loaded, Mails, Rows, Status, useAct } from './common.tsx';
import { AboutMeetings } from './Meetings.tsx';
import { followUpSchema, INCIDENT_STEPS, updateSchema } from './schemas.ts';

const LIVE = ['incidents'];
const RECENT = listQuery({ sort: { field: 'startedAt', dir: 'desc' }, page: 1, pageSize: 50 });

const ACTIONS = ['incident-actions'];

/** What is still to be done after an incident, each with somebody who does it. */
function FollowUps({ incident }: Readonly<{ incident: string }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const [adding, setAdding] = useState(false);
  const api = moduleApi(org.slug, 'incident-actions');
  const mark = (r: PortalRecord, status: string, reload: () => void) =>
    void act(() => request(recordApi(org.slug, 'incident-actions', r.id), { method: 'PUT', body: { values: { ...r.values, status }, version: r.version } }).then(reload), 'Saved.');
  return (
    <Card title="Follow-ups" action={<Button variant="outlined" color="inherit" onClick={() => setAdding(true)}>Add a follow-up</Button>}>
      <Loaded<RecordPage> path={withQuery(api, listQuery({ filters: { incident }, sort: { field: 'dueDate', dir: 'asc' }, page: 1, pageSize: 100 }))} live={ACTIONS}>
        {({ items }, reload) => (
          <>
            <Rows
              label="Follow-ups of this incident" head={['What', 'Owner', 'Due', 'State', '']} empty="Nothing is left to do after this incident."
              rows={items.map((r) => {
                const open = r.values.status !== 'done';
                const late = open && str(r.values.dueDate) !== '' && str(r.values.dueDate) < dates.todayKey();
                return {
                  key: r.id,
                  cells: [
                    str(r.values.title), str(r.values.owner) || '—', str(r.values.dueDate) || '—',
                    <StatusChip key="s" label={open ? (late ? 'Late' : 'Open') : 'Done'} tone={open ? (late ? 'bad' : 'warn') : 'good'} />,
                    <Button key="b" size="small" color="inherit" disabled={busy} aria-label={`${open ? 'Done' : 'Open again'}: ${str(r.values.title)}`} onClick={() => mark(r, open ? 'done' : 'open', reload)}>{open ? 'Done' : 'Open again'}</Button>,
                  ],
                };
              })}
            />
            {adding && <AddFollowUp api={api} incident={incident} onClose={() => setAdding(false)} onDone={() => { setAdding(false); reload(); }} />}
          </>
        )}
      </Loaded>
    </Card>
  );
}

function AddFollowUp({ api, incident, onClose, onDone }: Readonly<{ api: string; incident: string; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(followUpSchema, {
    defaultValues: { title: '', owner: '', dueDate: '' },
    onSubmit: async ({ title, owner, dueDate }) => {
      await request(api, { method: 'POST', body: { values: { title, owner: owner || null, dueDate: dueDate || null, incident, status: 'open' } } });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Add a follow-up" submitLabel="Add" onClose={onClose}>
      <FormText name="title" label="What to do" required />
      <FormText name="owner" label="Who does it" type="email" />
      <FormDate name="dueDate" label="Due" />
    </FormDialog>
  );
}

export function Incidents({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const [picked, setPicked] = useState('');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What broke, who leads the fix, and what you told people meanwhile. Posting an update also moves the incident to that state." />
      <Loaded<RecordPage> path={withQuery(moduleApi(org.slug, 'incidents'), RECENT)} live={LIVE}>
        {({ items }) => {
          const current = items.find((i) => i.id === picked) ?? items.find((i) => i.values.status !== 'resolved') ?? items[0];
          if (!current) return null;
          return (
            <>
            <Card title="Updates">
              <Stack spacing={2}>
                <TextField select label="Incident" value={current.id} onChange={(e) => setPicked(e.target.value)} sx={{ maxWidth: 480 }}>
                  {items.map((i) => <MenuItem key={i.id} value={i.id}>{str(i.values.title)}</MenuItem>)}
                </TextField>
                <Loaded<Timeline> key={current.id} path={timelinePath(org.slug, current.id)} live={LIVE}>{(t, reload) => <Updates timeline={t} reload={reload} />}</Loaded>
                {canManage(session, org) && (
                  <PanelSection title="Emails about it">
                    <Loaded<{ items: Mail[] }> key={current.id} path={incidentMailsPath(org.slug, current.id)} live={LIVE}>
                      {({ items: mails }) => <Mails mails={mails} empty="No email went out. They go to the confirmed addresses of the status page, for incidents that are on it." />}
                    </Loaded>
                  </PanelSection>
                )}
              </Stack>
            </Card>
            <WhyItHappened values={current.values} />
            <FollowUps key={`f${current.id}`} incident={current.id} />
            <AboutMeetings key={current.id} module="incidents" id={current.id} title="Post-mortem notes" />
            </>
          );
        }}
      </Loaded>
      <EmbeddedModule module="incidents" title="All incidents" />
      <EmbeddedModule module="incident-actions" title="All follow-ups" />
    </Stack>
  );
}

/** What was found out: shown once somebody wrote it on the record. */
function WhyItHappened({ values: v }: Readonly<{ values: PortalRecord['values'] }>) {
  const { definition } = usePortal();
  const kinds = definition.modules.find((m) => m.id === 'incidents')!.fields.find((f) => f.key === 'category')!.options!;
  const systems = Array.isArray(v.systems) ? v.systems.join(', ') : '';
  if (!v.category && !v.rootCause && !systems) return null;
  return (
    <Card title="Why it happened">
      <KeyValues items={[['Kind', kinds.find((k) => k.value === v.category)?.label], ['Affected systems', systems], ['Root cause', str(v.rootCause)]]} />
    </Card>
  );
}

function Updates({ timeline: { incident, updates }, reload }: Readonly<{ timeline: Timeline; reload: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { act } = useAct();
  const [writing, setWriting] = useState<Update | 'new' | null>(null);
  const remove = async (u: Update) => {
    const sure = await confirm({ title: 'Delete this update?', message: 'It also leaves the status page. The incident keeps its state.', confirmLabel: 'Delete', destructive: true });
    if (sure) await act(() => removeUpdate(org.slug, incident.id, u.id!).then(reload), 'Deleted.');
  };
  return (
    <>
      {incident.values.public !== true && <Alert severity="info">This incident is not on the status page, so only your team reads these updates.</Alert>}
      <Box><Button variant="contained" color="inherit" onClick={() => setWriting('new')}>Post an update</Button></Box>
      {updates.length === 0 && <Empty>No update yet.</Empty>}
      {updates.map((u) => (
        <Box component="article" key={u.id} sx={{ borderLeft: 2, borderColor: 'divider', pl: 1.5 }}>
          <Status value={u.status} />
          <Typography variant="body2" sx={{ my: 0.5, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{u.message}</Typography>
          <Typography variant="caption" color="text.secondary" component="div">{formatDateTime(u.at)} · {u.by}{u.edited && ' · edited'}</Typography>
          <Button color="inherit" onClick={() => setWriting(u)}>Edit</Button>
          <Button color="error" onClick={() => void remove(u)}>Delete</Button>
        </Box>
      ))}
      {writing && <UpdateDialog incident={incident} update={writing === 'new' ? null : writing} onClose={() => setWriting(null)} onDone={() => { setWriting(null); reload(); }} />}
    </>
  );
}

function UpdateDialog({ incident, update, onClose, onDone }: Readonly<{ incident: PortalRecord; update: Update | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(updateSchema, {
    defaultValues: { status: str(incident.values.status), message: update?.message ?? '' },
    onSubmit: async (news) => {
      if (update) await rewordUpdate(org.slug, incident.id, update.id!, news.message);
      else await postUpdate(org.slug, incident.id, news);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={update ? 'Edit the update' : 'Post an update'} submitLabel={update ? 'Save' : 'Post'} onClose={onClose}>
      {!update && (
        <FormSelect name="status" label="The incident is now">
          {INCIDENT_STEPS.map((s) => <MenuItem key={s} value={s}><Status value={s} /></MenuItem>)}
        </FormSelect>
      )}
      <FormText name="message" label="What to tell people" hint="Plain words: what is wrong, what you do about it, when you write again." multiline minRows={4} />
    </FormDialog>
  );
}
