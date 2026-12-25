/**
 * Bulk sends: the list, a new send (name, channel, message, a saved list or lead type and stage,
 * "Write with AI"), and the detail with its counters (sent, pending, failed, skipped, replied, opted out, days left),
 * the check before START (who it reaches, samples, warnings, an "I agree" box), START / PAUSE / RESUME / CANCEL, and
 * the recipients table where a reply or an opt-out is recorded. The Safety panel holds the daily and hourly caps,
 * quiet hours, the random gap, auto-pause and "Pause all".
 */
import {
  type FileValue, Form, FormFile, formatDateTime, FormDialog, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, listQuery, moduleApi, notifyError, notifySuccess, type PortalRecord, request,
  ScrollBox, SectionHeader, Stat, StatusChip, useApi, usePortal, useSchemaForm, withQuery, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Drawer from '@mui/material/Drawer';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TablePagination from '@mui/material/TablePagination';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { str } from '../../api.ts';
import { Empty, Loading, Problem, useLeadTypes } from '../../common.tsx';
import { safetySchema, sendSchema } from '../../schemas.ts';
import {
  ACTION_LABEL, checkBroadcast, detailPath, listsPath, pauseAll, recipientsPath, safetyPath, saveSafety, setOutcome, setStatus, STATES, WARNINGS, writeMessage,
  type AudienceList, type BroadcastCheck, type BroadcastDetail, type Recipients, type Safety,
} from './api.ts';

const CHANNELS: Record<string, string> = { email: 'Email', sms: 'SMS', whatsapp: 'WhatsApp' };
export const SKIPPED: Record<string, string> = { 'do-not-contact': 'Left out or asked to stop', 'no-address': 'No address for this channel', 'same-address': 'Same address as another lead' };
const DONE: Record<string, string> = { start: 'Started. Messages go out at the pace of the safety settings.', pause: 'Paused.', resume: 'Resumed.', cancel: 'Cancelled.' };
type List = { items: PortalRecord[]; total: number };

export function NewSend({ lists, initialList = '', onClose, onDone }: Readonly<{ lists: AudienceList[]; initialList?: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const types = useLeadTypes();
  const form = useSchemaForm(sendSchema, {
    defaultValues: { name: '', channel: 'whatsapp', subject: '', message: '', audienceList: initialList, audienceType: 'any', file: [] as FileValue[] },
    onSubmit: async ({ file, ...v }) => {
      const values = { ...v, ...(v.channel === 'whatsapp' && file[0] ? { file: file[0] } : {}), subject: v.subject || null, audienceList: v.audienceList || null, status: 'draft' };
      await request(moduleApi(org.slug, 'broadcasts'), { method: 'POST', body: { values } });
      onDone();
    },
  });
  const channel = form.watch('channel');
  const [goal, setGoal] = useState('');
  const [busy, setBusy] = useState(false);
  const write = async () => {
    setBusy(true);
    try {
      const w = await writeMessage(org.slug, goal, channel);
      form.setValue('message', w.message, { shouldValidate: true });
      if (w.subject) form.setValue('subject', w.subject, { shouldValidate: true });
    } catch (e) {
      notifyError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <FormDialog title="New bulk send" description="Saved as a draft. Check it, tick the box and start it from its page." submitLabel="Save draft" maxWidth="md" form={form} onClose={onClose}>
      <FormText name="name" label="Name" hint="Only your team sees it." />
      <FormSelect name="channel" label="Channel" options={Object.entries(CHANNELS).map(([value, label]) => ({ value, label }))} />
      {channel === 'email' && <FormText name="subject" label="Subject" />}
      <FormText name="message" label="Message" multiline minRows={4} hint="Use {{ first_name }} to greet each lead by name." />
      <MoreFields title={t('Audience')} defaultExpanded>
        <Stack spacing={2.5}>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={{ xs: 2, sm: 1 }}>
            <FormSelect name="audienceList" label="Saved list" none="Every lead" options={lists.map((l) => ({ value: l.id, label: `${l.name} (${l.sendable})` }))} />
            <FormSelect name="audienceType" label="Lead type" options={[{ value: 'any', label: 'Any type' }, ...types]} />
          </Stack>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Writing help and attachment')}>
        <Stack spacing={2.5}>
          <Stack direction="row" spacing={1}>
            <TextField size="small" fullWidth label="What is it for?" value={goal} onChange={(e) => setGoal(e.target.value)} />
            <Button onClick={() => void write()} disabled={busy || !goal.trim()}>{busy ? 'Writing…' : 'Write with AI'}</Button>
          </Stack>
          {channel === 'whatsapp' && <FormFile name="file" label="File" maxSizeMb={7} hint="A picture or document; the message is its caption." />}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Recipients({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const [status, setStatusFilter] = useState('');
  const [page, setPage] = useState(0);
  const r = useApi<Recipients>(recipientsPath(org.slug, id, status, page + 1));
  const mark = async (lead: string, outcome: string) => {
    try { await setOutcome(org.slug, id, lead, outcome); r.reload(); } catch (e) { notifyError((e as Error).message); }
  };
  return (
    <Stack spacing={1}>
      <TextField select size="small" label="Recipient status" value={status} onChange={(e) => { setStatusFilter(e.target.value); setPage(0); }} sx={{ maxWidth: 220 }}>
        <MenuItem value="">Every recipient</MenuItem>
        {['pending', 'paused', 'sent', 'failed', 'skipped', 'cancelled'].map((s) => <MenuItem key={s} value={s}>{s}</MenuItem>)}
      </TextField>
      {r.error && <Problem error={r.error} retry={r.reload} />}
      {r.data && r.data.items.length === 0 && <Empty>No recipients here.</Empty>}
      {r.data && r.data.items.length > 0 && (
        <>
          <ScrollBox label="Recipients">
            <Table size="small" aria-label="Recipients">
              <TableHead><TableRow><TableCell>To</TableCell><TableCell>Status</TableCell><TableCell>Outcome</TableCell><TableCell align="right">Record</TableCell></TableRow></TableHead>
              <TableBody>
                {r.data.items.map((x) => (
                  <TableRow key={x.lead}>
                    <TableCell>{x.recipient ?? x.lead}{x.error && <Typography variant="caption" sx={{ display: "block" }} color="error">{x.error}</Typography>}</TableCell>
                    <TableCell>{x.status}</TableCell>
                    <TableCell>{x.outcome === 'replied' ? 'Replied' : x.outcome === 'opted-out' ? 'Asked to stop' : '—'}</TableCell>
                    <TableCell align="right">
                      <Button size="small" onClick={() => void mark(x.lead, 'replied')}>Replied</Button>
                      <Button size="small" color="warning" onClick={() => void mark(x.lead, 'opted-out')}>Opted out</Button>
                      {x.outcome && <Button size="small" onClick={() => void mark(x.lead, 'clear')}>Clear</Button>}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
          <TablePagination component="div" count={r.data.total} page={page} rowsPerPage={25} rowsPerPageOptions={[25]} onPageChange={(_, p) => setPage(p)} />
        </>
      )}
    </Stack>
  );
}

const isFile = (v: unknown): v is FileValue => typeof v === 'object' && v !== null && 'name' in v;

function SendDetail({ id, onClose, onChanged }: Readonly<{ id: string; onClose: () => void; onChanged: () => void }>) {
  const { org } = usePortal();
  const d = useApi<BroadcastDetail>(detailPath(org.slug, id));
  const [check, setCheck] = useState<BroadcastCheck | null>(null);
  const [agree, setAgree] = useState(false);
  const [busy, setBusy] = useState(false);
  const b = d.data;
  useEffect(() => {
    if (b?.state === 'draft') void checkBroadcast(org.slug, id).then(setCheck).catch((e: unknown) => notifyError((e as Error).message));
  }, [org.slug, id, b?.state]);
  const act = async (action: string) => {
    setBusy(true);
    try {
      await setStatus(org.slug, id, action, agree);
      notifySuccess(DONE[action] ?? 'Done.');
      d.reload();
      onChanged();
    } catch (e) {
      notifyError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Drawer anchor="right" open onClose={onClose}>
      <Stack spacing={2} sx={{ p: 2, width: { xs: '100vw', sm: 640 } }} role="dialog" aria-label="Bulk send">
        {d.error && <Problem error={d.error} retry={d.reload} />}
        {!b && !d.error && <Loading />}
        {b && (
          <>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography variant="h6" sx={{ flex: 1 }}>{str(b.broadcast.values.name)}</Typography>
              <StatusChip label={STATES[b.state]?.label ?? b.state} tone={STATES[b.state]?.tone ?? 'neutral'} />
            </Stack>
            {b.allPaused && <Alert severity="warning">Pause all is on: nothing is sent until it is turned off under Safety.</Alert>}
            {str(b.broadcast.values.pausedReason) && b.state === 'paused' && <Alert severity="info">{str(b.broadcast.values.pausedReason)}</Alert>}
            <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(110px, 1fr))', gap: 1 }}>
              <Stat label="Sent" value={b.counters.sent} />
              <Stat label="Pending" value={b.counters.pending + b.counters.paused} />
              <Stat label="Failed" value={b.counters.failed} />
              <Stat label="Skipped" value={b.counters.skipped} />
              <Stat label="Replied" value={b.counters.replied} />
              <Stat label="Opted out" value={b.counters.optedOut} />
              <Stat label="Days left" value={b.daysLeft} hint={b.perDay ? `At ${b.perDay} a day.` : 'No daily cap.'} />
            </Box>
            {isFile(b.broadcast.values.file) && <Typography variant="body2">Goes with it: {b.broadcast.values.file.name}</Typography>}
            {b.state === 'draft' && check && (
              <Stack spacing={1} aria-label="Check">
                <Typography>{check.eligible} of {check.matched} matching leads get this message{check.days ? `, over about ${check.days} days at ${check.perDay} a day` : ''}.</Typography>
                {Object.entries(check.skipped).map(([k, n]) => <Typography key={k} variant="body2">Left out — {SKIPPED[k] ?? k}: {n}</Typography>)}
                {check.warnings.map((w) => <Alert key={w} severity="warning">{WARNINGS[w] ?? w}</Alert>)}
                {check.problem && <Alert severity="error">{check.problem}</Alert>}
                {check.samples.map((s) => (
                  <Box key={s.lead} sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 1.5 }}>
                    <Typography variant="caption" color="text.secondary">To {s.recipient}</Typography>
                    {s.subject && <Typography variant="subtitle2">{s.subject}</Typography>}
                    <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{s.body}</Typography>
                  </Box>
                ))}
                <FormControlLabel
                  control={<Checkbox checked={agree} onChange={(e) => setAgree(e.target.checked)} />}
                  label="These people agreed to hear from us. I understand a channel may restrict a sender that messages strangers."
                />
              </Stack>
            )}
            <Stack direction="row" spacing={1}>
              {b.actions.map((a) => (
                <Button key={a} variant={a === 'start' ? 'contained' : 'outlined'} color={a === 'cancel' ? 'error' : 'primary'} disabled={busy || (a === 'start' && (!agree || !check || check.eligible === 0 || !!check.problem))} onClick={() => void act(a)}>
                  {ACTION_LABEL[a]}
                </Button>
              ))}
            </Stack>
            {b.state !== 'draft' && <Recipients id={id} />}
          </>
        )}
      </Stack>
    </Drawer>
  );
}

export const SEND_PARAM = 'send';

export function BulkSends({ lists, title }: Readonly<{ lists: AudienceList[]; title?: string }>) {
  const { org } = usePortal();
  const list = useApi<List>(withQuery(moduleApi(org.slug, 'broadcasts'), listQuery({ sort: { field: 'updatedAt', dir: 'desc' }, pageSize: 50 })));
  const [creating, setCreating] = useState(false);
  // The open send is in the address (?send=<id>), so a link or a reload opens it again.
  const [params, setParams] = useSearchParams();
  const open = params.get(SEND_PARAM);
  const setOpen = (id: string | null) => setParams((p) => {
    const n = new URLSearchParams(p);
    if (id) n.set(SEND_PARAM, id); else n.delete(SEND_PARAM);
    return n;
  });
  const items = list.data?.items ?? [];
  return (
    <Stack spacing={2}>
      {title ? <SectionHeader title={title} description="Send one message to many leads, at a safe pace." actions={<Button variant="contained" onClick={() => setCreating(true)}>New bulk send</Button>} />
        : <Box><Button variant="contained" onClick={() => setCreating(true)}>New bulk send</Button></Box>}
      {list.error && !list.data && <Problem error={list.error} retry={list.reload} />}
      {list.loading && !list.data && <Loading />}
      {list.data && items.length === 0 && <Empty>No bulk sends yet.</Empty>}
      {items.length > 0 && (
        <ScrollBox label="Bulk sends">
          <Table size="small" aria-label="Bulk sends">
            <TableHead><TableRow><TableCell>Send</TableCell><TableCell>Channel</TableCell><TableCell>Status</TableCell><TableCell align="right">Recipients</TableCell><TableCell align="right">Sent</TableCell></TableRow></TableHead>
            <TableBody>
              {items.map((b) => {
                const s = STATES[str(b.values.status)] ?? { label: str(b.values.status), tone: 'neutral' as const };
                return (
                  <TableRow key={b.id} hover>
                    <TableCell>
                      <Button size="small" onClick={() => setOpen(b.id)}>{str(b.values.name)}</Button>
                      {str(b.values.startedAt) && <Typography variant="caption" sx={{ display: "block" }} color="text.secondary">Started {formatDateTime(str(b.values.startedAt))}</Typography>}
                    </TableCell>
                    <TableCell>{CHANNELS[str(b.values.channel)] ?? str(b.values.channel)}</TableCell>
                    <TableCell><StatusChip label={s.label} tone={s.tone} /></TableCell>
                    <TableCell align="right">{typeof b.values.total === 'number' ? b.values.total : '—'}</TableCell>
                    <TableCell align="right">{typeof b.values.sent === 'number' ? b.values.sent : '—'}</TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {creating && <NewSend lists={lists} onClose={() => setCreating(false)} onDone={() => { setCreating(false); notifySuccess('Draft saved.'); list.reload(); }} />}
      {open && <SendDetail id={open} onClose={() => setOpen(null)} onChanged={list.reload} />}
    </Stack>
  );
}

/** The `broadcasts` section on its own (the lists come from the audience). */
export function BulkSendsPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const lists = useApi<{ items: AudienceList[] }>(listsPath(org.slug));
  return <BulkSends title={title} lists={lists.data?.items ?? []} />;
}

export function SafetyPanel() {
  const { org, session } = usePortal();
  const manager = session.user.admin || org.role === 'owner' || org.role === 'admin';
  const s = useApi<Safety>(safetyPath(org.slug));
  const form = useSchemaForm(safetySchema, {
    defaultValues: { dailyCap: 0, hourlyCap: 0, minGapSeconds: 0, maxGapSeconds: 0, quietStart: '', quietEnd: '', autoPause: false },
    values: s.data ? { ...s.data.policy, autoPause: s.data.autoPause } : undefined,
    onSubmit: async (checked) => {
      await saveSafety(org.slug, { ...s.data!.policy, ...checked });
      notifySuccess('Safety settings saved.');
      s.reload();
    },
  });
  if (s.error && !s.data) return <Problem error={s.error} retry={s.reload} />;
  if (!s.data) return <Loading />;
  const st = s.data.status;
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(130px, 1fr))', gap: 1 }}>
        <Stat label="Sent today" value={st.sentToday} />
        <Stat label="This hour" value={st.sentThisHour} />
        <Stat label="Failed today" value={st.failedToday} />
        <Stat label="Waiting" value={st.pending} />
      </Box>
      {st.quietNow && <Alert severity="info">Quiet hours now: sending waits until they end.</Alert>}
      {st.nextSendAt && <Typography variant="body2">Next message at {formatDateTime(st.nextSendAt)}.</Typography>}
      <FormControlLabel control={<Switch checked={s.data.policy.paused} onChange={(e) => void pauseAll(org.slug, e.target.checked).then(() => s.reload()).catch((err: unknown) => notifyError((err as Error).message))} />} label="Pause all bulk sends" />
      <Form form={form} label="Safety">
        <Stack direction="row" spacing={1}>
          <FormNumber name="dailyCap" label="Most a day" hint="0 = no cap" disabled={!manager} />
          <FormNumber name="hourlyCap" label="Most an hour" hint="0 = no cap" disabled={!manager} />
        </Stack>
        <Stack direction="row" spacing={1}>
          <FormNumber name="minGapSeconds" label="Shortest gap (seconds)" disabled={!manager} />
          <FormNumber name="maxGapSeconds" label="Longest gap (seconds)" disabled={!manager} />
        </Stack>
        <Stack direction="row" spacing={1}>
          <FormText name="quietStart" label="Quiet from" hint="HH:mm" disabled={!manager} />
          <FormText name="quietEnd" label="Quiet until" hint="The same time twice: no quiet hours." disabled={!manager} />
        </Stack>
        <FormSwitch name="autoPause" label={`Pause a send by itself when ${Math.round(s.data.highOptOut * 100)}% of at least ${s.data.minSentForRate} sent ask to stop`} disabled={!manager} />
        {manager ? <Box><FormSubmit color="primary" /></Box> : <Typography color="text.secondary">Only an owner or admin can change these.</Typography>}
      </Form>
    </Stack>
  );
}
