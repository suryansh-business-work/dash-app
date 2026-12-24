/**
 * The lead page's Meetings tab: the meetings of the AI portal about this lead (waiting, live, done, failed), "Send a
 * note taker" for a Google Meet call, and the reviewed notes with a choice of what to keep on the lead: a note, and
 * tasks from the action items. The manual log of calls stays in Manual Logs.
 */
import { Card, Empty, errorMessage, Loading, notifyError, notifySuccess, Problem, Stat, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { KeepNotesDialog } from './KeepNotesDialog.tsx';
import { kindLabel, MeetingStatus, notesLabel, OpenInAi, whenText } from './meetingParts.tsx';
import { dismissRequest, meetingsPath, type LeadMeetings, type MeetingItem, type MeetingNotes } from './meetingsApi.ts';
import { NoteTakerDialog } from './NoteTakerDialog.tsx';

function Lines({ title, lines }: Readonly<{ title: string; lines: string[] }>) {
  if (lines.length === 0) return null;
  return (
    <Stack spacing={0.25}>
      <Typography variant="subtitle2">{title}</Typography>
      {lines.map((l, i) => <Typography key={`${l}-${i}`} variant="body2">• {l}</Typography>)}
    </Stack>
  );
}

/** What was said: the summary, decisions, action items (owner and day), follow-ups and blockers. */
export function NotesView({ notes }: Readonly<{ notes: MeetingNotes }>) {
  return (
    <Stack spacing={1.25}>
      {notes.summary && <Typography variant="body2">{notes.summary}</Typography>}
      <Lines title="Decisions" lines={notes.decisions} />
      <Lines title="Action items" lines={notes.actionItems.map((a) => [a.text, a.owner && `for ${a.owner}`, a.due && `by ${a.due}`].filter(Boolean).join(' · '))} />
      <Lines title="Follow-ups" lines={notes.followUps} />
      <Lines title="Blockers" lines={notes.blockers} />
    </Stack>
  );
}

function Saved({ item }: Readonly<{ item: MeetingItem }>) {
  const kept = item.kept;
  if (!kept?.everKept) return null;
  const tasks = kept.tasks.length;
  return (
    <Typography variant="caption" color="text.secondary" role="status">
      {[kept.note && `Saved as a note by ${kept.noteBy}`, tasks > 0 && (tasks === 1 ? '1 task created' : `${tasks} tasks created`)].filter(Boolean).join(' · ')}
    </Typography>
  );
}

function Meeting({ item, onKeep, onDismiss }: Readonly<{ item: MeetingItem; onKeep: () => void; onDismiss: () => void }>) {
  const notes = notesLabel(item);
  const closable = item.kind === 'request' && (item.status === 'failed' || item.stale);
  return (
    <Card title={item.title || 'Meeting'} action={<MeetingStatus item={item} />}>
      <Stack spacing={1.25}>
        <Typography variant="body2">
          {[whenText(item), kindLabel(item.use), item.askedBy && `asked by ${item.askedBy}`].filter(Boolean).join(' · ')}
        </Typography>
        {item.error && <Typography variant="body2" color="error" role="alert">{item.error}</Typography>}
        {item.stale && <Typography variant="body2" color="text.secondary">No answer for a while. The note taker may be switched off. You can remove this request and ask again.</Typography>}
        {item.kind === 'meeting' && <Stack direction="row"><StatusChip label={notes.label} tone={notes.tone} /></Stack>}
        {item.hasNotes && item.notes && <NotesView notes={item.notes} />}
        {item.kind === 'meeting' && item.status === 'completed' && !item.reviewed && (
          <Typography variant="body2" color="text.secondary">Review the notes in the AI portal first. Then you can save them on the lead.</Typography>
        )}
        <Saved item={item} />
        <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
          {item.hasNotes && <Button size="small" variant="contained" color="inherit" onClick={onKeep}>Save to the lead</Button>}
          <OpenInAi item={item} />
          {closable && <Button size="small" color="error" onClick={onDismiss}>Remove this request</Button>}
        </Stack>
      </Stack>
    </Card>
  );
}

export function MeetingsTab({ leadId, leadName, onChanged }: Readonly<{ leadId: string; leadName: string; onChanged?: () => void }>) {
  const { org } = usePortal();
  const data = useApi<LeadMeetings>(meetingsPath(org.slug, leadId));
  const [sending, setSending] = useState(false);
  const [keeping, setKeeping] = useState<MeetingItem | null>(null);
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const d = data.data!;
  const changed = () => { data.reload(); onChanged?.(); };
  const remove = async (item: MeetingItem) => {
    try {
      await dismissRequest(org.slug, item.id);
      notifySuccess('The request was removed');
      changed();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={2} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(3, minmax(120px, 1fr))', gap: 1.5, flexGrow: 1 }}>
          <Stat label="Meetings" value={d.counts.total} />
          <Stat label="Still to come" value={d.counts.upcoming + d.counts.live} />
          <Stat label="Notes to review" value={d.counts.toReview} />
        </Box>
        <Button variant="contained" color="inherit" onClick={() => setSending(true)}>Send a note taker</Button>
      </Stack>
      {d.items.length === 0
        ? <Empty>No meetings yet. Send a note taker to a Google Meet call, or meetings of the AI portal that name this lead show here.</Empty>
        : d.items.map((m) => <Meeting key={`${m.kind}-${m.id}`} item={m} onKeep={() => setKeeping(m)} onDismiss={() => void remove(m)} />)}
      {sending && <NoteTakerDialog leadId={leadId} leadName={leadName} onClose={() => setSending(false)} onSent={() => { setSending(false); changed(); }} />}
      {keeping && <KeepNotesDialog leadId={leadId} meeting={keeping} onClose={() => setKeeping(null)} onSaved={() => { setKeeping(null); changed(); }} />}
    </Stack>
  );
}
