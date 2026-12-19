import { ApiError, Card, Form, FormDialog, FormSubmit, FormText, KeyValues, notifySuccess, request, ScrollBox, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type Count, type EventListAnswer, type Facts, type PersonData, type ProfileAnswer } from './api.ts';
import { describeEvent, formatDuration, KINDS, originLabel, personLabel, when } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { viewerOffset } from './Period.tsx';
import { useRight } from './rights.ts';
import { Loaded } from './Shared.tsx';

const PAGE = 25;
const names = (counts: Count[], label = (key: string) => key) => counts.map((c) => label(c.key)).join(', ');

/** Everything a person did in the last year, newest first, a page at a time; or only their clicks, errors and so on. */
function Timeline({ actor, why }: Readonly<{ actor: string; why: string }>) {
  const { org } = usePortal();
  const [kind, setKind] = useState('');
  const [page, setPage] = useState(1);
  const q = new URLSearchParams({ days: '365', offset: String(viewerOffset()), person: actor, kind, page: String(page), pageSize: String(PAGE), reason: why });
  const state = useApi<EventListAnswer>(`${analyticsApi(org.slug, 'event-list')}?${q.toString()}`);
  return (
    <Card
      title="Timeline"
      action={(
        <TextField select size="small" label="Show" value={kind} onChange={(e) => { setKind(e.target.value); setPage(1); }} sx={{ minWidth: 150 }} slotProps={{ inputLabel: { shrink: true }, select: { displayEmpty: true } }}>
          {KINDS.map(([key, label]) => <MenuItem key={key} value={key}>{label}</MenuItem>)}
        </TextField>
      )}
    >
      <Loaded state={state}>
        {(d) => d.events.length === 0 ? (
          <Typography variant="body2" color="text.secondary">Nothing in the last year.</Typography>
        ) : (
          <>
            <ScrollBox label="Timeline">
              <Table size="small" aria-label="Timeline">
                <TableBody>
                  {d.events.map((e) => (
                    <TableRow key={e.id}>
                      <TableCell sx={{ whiteSpace: 'nowrap' }}>{when(e.at)}</TableCell>
                      <TableCell>{describeEvent(e)}</TableCell>
                      <TableCell>{e.platform}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
            <Stack direction="row" sx={{ mt: 1, gap: 1, justifyContent: 'flex-end' }}>
              <Button size="small" color="inherit" disabled={page === 1} onClick={() => setPage(page - 1)}>Newer</Button>
              <Button size="small" color="inherit" disabled={page * PAGE >= d.total} onClick={() => setPage(page + 1)}>Older</Button>
            </Stack>
          </>
        )}
      </Loaded>
    </Card>
  );
}

function FactList({ facts }: Readonly<{ facts: Facts }>) {
  return (
    <KeyValues
      columns={3}
      items={[
        ['First seen', when(facts.firstSeen)],
        ['Last seen', when(facts.lastSeen)],
        ['First came from', [originLabel('channel', facts.firstChannel), facts.firstSource].filter(Boolean).join(' · ')],
        ['Events', facts.events.toLocaleString()],
        ['Clicks', facts.clicks.toLocaleString()],
        ['Errors and frustration', `${facts.errors.toLocaleString()} and ${facts.frustrations.toLocaleString()}`],
        ['Devices', facts.devices.toLocaleString()],
        ['Platforms', names(facts.platforms)],
        ['Systems', names(facts.systems)],
        ['App versions', names(facts.versions)],
        ['Countries', names(facts.countries, (k) => originLabel('country', k))],
        ['Languages', names(facts.languages, (k) => originLabel('language', k))],
      ]}
    />
  );
}

const WHY = 'Say why, in 3 to 500 characters';
const reasonSchema = y.object({ reason: y.string().trim().required(WHY).min(3, WHY).max(500, WHY) });

/** Deletes what is kept about one person, for a privacy request: what goes is counted first, and the reason is logged. */
function DeletePerson({ actor, onClose, onDeleted }: Readonly<{ actor: string; onClose: () => void; onDeleted: () => void }>) {
  const { org } = usePortal();
  const kept = useApi<PersonData>(`${analyticsApi(org.slug, 'person-data')}?person=${encodeURIComponent(actor)}`);
  const form = useSchemaForm(reasonSchema, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => {
      await request(analyticsApi(org.slug, 'person-data/delete'), { method: 'POST', body: { person: actor, reason } });
      notifySuccess(`The tracking data of ${personLabel(actor)} is deleted.`);
      onDeleted();
    },
  });
  return (
    <FormDialog
      title={`Delete the data of ${personLabel(actor)}?`}
      description="Their events and visits go for good, and the dashboards count without them. The reason is kept in the audit log."
      submitLabel="Delete for good"
      busyLabel="Deleting…"
      danger
      disabled={!kept.data}
      form={form}
      onClose={onClose}
    >
      <Loaded state={kept}>
        {(d) => <Typography variant="body2">{`${d.events.toLocaleString()} events and ${d.sessions.toLocaleString()} visits from ${d.devices.toLocaleString()} devices${d.named ? ', and their name, email and phone number' : ''}.`}</Typography>}
      </Loaded>
      <FormText name="reason" label="Reason" hint="Like: asked to be forgotten on 12 December" required multiline minRows={2} />
    </FormDialog>
  );
}

/** The organization asks why somebody's page is opened; the answer goes to the audit log. */
function AskWhy({ onGiven }: Readonly<{ onGiven: (reason: string) => void }>) {
  const form = useSchemaForm(reasonSchema, { defaultValues: { reason: '' }, onSubmit: ({ reason }) => onGiven(reason) });
  return (
    <Form form={form}>
      <Typography variant="body2">Your organization asks for a reason before somebody’s data is opened. It is kept in the audit log.</Typography>
      <FormText name="reason" label="Why do you open this person?" autoFocus />
      <FormSubmit sx={{ alignSelf: 'flex-start' }}>Open</FormSubmit>
    </Form>
  );
}

/** One person: what is known of them, their time by day or month, and everything they did. */
export function Profile({ actor, onClose, onDeleted }: Readonly<{ actor: string; onClose: () => void; onDeleted?: () => void }>) {
  const { org } = usePortal();
  const mayDelete = useRight('delete');
  const [why, setWhy] = useState('');
  const [by, setBy] = useState('day');
  const [deleting, setDeleting] = useState(false);
  const state = useApi<ProfileAnswer>(`${analyticsApi(org.slug, `users/${encodeURIComponent(actor)}`)}?${new URLSearchParams({ offset: String(viewerOffset()), reason: why }).toString()}`);
  const asks = state.error instanceof ApiError && Boolean(state.error.fields.reason);
  const minutes = (ms: number) => Math.round(ms / 6000) / 10;
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="profile-title">
      <DialogTitle id="profile-title">{state.data?.known?.name || personLabel(actor)}</DialogTitle>
      <DialogContent dividers>
        {asks ? <AskWhy onGiven={setWhy} /> : <Loaded state={state}>
          {({ appTime: t, facts, known }) => (
            <Stack spacing={2}>
              {known && <KeyValues columns={3} items={[['Id', actor], ['Email', known.email], ['Phone', known.phone]]} />}
              <KeyValues
                columns={3}
                items={[
                  ['Time today', formatDuration(t.todayMs)],
                  ['Time this month', formatDuration(t.thisMonthMs)],
                  ['Time in all', formatDuration(t.lifetimeMs)],
                  ['Sessions', t.lifetimeSessions.toLocaleString()],
                  ['Active days', t.lifetimeActiveDays.toLocaleString()],
                  ['Average session', formatDuration(t.avgSessionMs)],
                ]}
              />
              {facts && <FactList facts={facts} />}
              <TextField select size="small" label="Time by" value={by} onChange={(e) => setBy(e.target.value)} sx={{ maxWidth: 160 }}>
                <MenuItem value="day">Day</MenuItem>
                <MenuItem value="month">Month</MenuItem>
              </TextField>
              {by === 'day' ? (
                <PageChart title="Daily time (minutes)" labels={t.daily.map((x) => x.date)} series={[{ key: 't', label: 'Minutes', data: t.daily.map((x) => minutes(x.timeMs)) }]} />
              ) : (
                <PageChart title="Monthly time (minutes)" type="bar" axis="category" labels={t.monthly.map((x) => x.month.slice(0, 7))} series={[{ key: 't', label: 'Minutes', data: t.monthly.map((x) => minutes(x.timeMs)) }]} />
              )}
              <Timeline actor={actor} why={why} />
            </Stack>
          )}
        </Loaded>}
      </DialogContent>
      <DialogActions>
        {mayDelete && state.data && <Button color="error" onClick={() => setDeleting(true)} sx={{ mr: 'auto' }}>Delete this person’s data</Button>}
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
      {deleting && <DeletePerson actor={actor} onClose={() => setDeleting(false)} onDeleted={() => { onClose(); onDeleted?.(); }} />}
    </Dialog>
  );
}
