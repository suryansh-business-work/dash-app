/** The tabs of a meeting: its notes, the action items, the words that were said, and what happened to it. */
import { Card, Empty, FormDialog, FormRows, FormSwitch, FormText, notifySuccess, useApi, useDebounced, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Loaded, Loading, Problem, Rows, useAct, when } from './common.tsx';
import { activityPath, NOTE_LISTS, renameSpeaker, saveNotes, speakersPath, transcriptPath, type ActionItem, type MeetingDetail, type Notes, type Speaker, type Speakers, type Step, type TranscriptPage } from './notetakerApi.ts';
import { clock, lengthOf } from './notetakerParts.tsx';
import { notesSchema, speakerSchema } from './notetakerSchemas.ts';

type Tab = Readonly<{ meeting: MeetingDetail; reload: () => void }>;
type ListKey = (typeof NOTE_LISTS)[number][0];

const ENDED = 'completed';

/** Every part of the notes at once, in a form: one point to a line, and the action items as cards. */
function NotesDialog({ meeting, notes, onDone, onClose }: Readonly<{ meeting: MeetingDetail; notes: Notes; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const lists = Object.fromEntries(NOTE_LISTS.map(([key]) => [key, notes[key].join('\n')])) as Record<ListKey, string>;
  const form = useSchemaForm(notesSchema, {
    defaultValues: { summary: notes.summary, actionItems: notes.actionItems, ...lists },
    onSubmit: async (values) => {
      await saveNotes(org.slug, meeting.id, values);
      onDone();
    },
  });
  return (
    <FormDialog title={`Edit the notes of ${meeting.title}`} maxWidth="md" onClose={onClose} form={form}>
      <FormText name="summary" label="Summary" multiline minRows={4} />
      <MoreFields title={t('Action items')} defaultExpanded={notes.actionItems.length > 0}>
        <FormRows<ActionItem> name="actionItems" label="Action item" addLabel="Add an action item" max={60} newRow={() => ({ text: '', owner: '', due: '', done: false })}>
          {(nameOf) => (
            <Stack spacing={1.5}>
              <FormText name={nameOf('text')} label="What needs doing" required />
              <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 1.5 }}>
                <FormText name={nameOf('owner')} label="Who" />
                <FormText name={nameOf('due')} label="By when" hint="As it was said, for example Monday" />
              </Stack>
              <FormSwitch name={nameOf('done')} label="Done" />
            </Stack>
          )}
        </FormRows>
      </MoreFields>
      <MoreFields title={t('Points')} defaultExpanded={NOTE_LISTS.some(([key]) => notes[key].length > 0)}>
        <Stack spacing={2.5}>
          {NOTE_LISTS.map(([key, label]) => <FormText key={key} name={key} label={label} hint="One point to a line." multiline minRows={2} />)}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Points({ title, items }: Readonly<{ title: string; items: readonly string[] }>) {
  if (items.length === 0) return null;
  return (
    <Box>
      <Typography variant="subtitle2" component="h3">{title}</Typography>
      <Box component="ul" sx={{ my: 0.5, pl: 3 }}>{items.map((p, i) => <li key={`${i}-${p}`}><Typography variant="body2">{p}</Typography></li>)}</Box>
    </Box>
  );
}

/** What the meeting was about: the summary, what was decided and what was left open. */
export function NotesTab({ meeting, reload }: Tab) {
  const [editing, setEditing] = useState(false);
  const notes = meeting.notes;
  const canEdit = meeting.canChange && meeting.status === ENDED && notes !== null;
  return (
    <Stack spacing={2}>
      {meeting.notesStatus === 'failed' && <Alert severity="error">{meeting.notesError || 'The notes could not be written.'} Use "Write notes again" to try once more.</Alert>}
      {meeting.notesStatus === 'generating' && <Alert severity="info">The notes are being written. This page updates by itself.</Alert>}
      {notes === null ? <Empty>There are no notes yet.</Empty> : (
        <Card title="Summary" action={canEdit && <Button color="inherit" variant="outlined" onClick={() => setEditing(true)}>Edit the notes</Button>}>
          <Stack spacing={2}>
            <Typography variant="body1" sx={{ whiteSpace: 'pre-wrap' }}>{notes.summary || 'No summary.'}</Typography>
            {NOTE_LISTS.map(([key, label]) => <Points key={key} title={label} items={notes[key]} />)}
            <Typography variant="caption" color="text.secondary">
              {meeting.reviewedAt ? `Reviewed by ${meeting.reviewedBy} on ${when(meeting.reviewedAt)}.` : 'Not reviewed yet.'}
            </Typography>
          </Stack>
        </Card>
      )}
      {editing && notes && <NotesDialog meeting={meeting} notes={notes} onClose={() => setEditing(false)} onDone={() => { setEditing(false); reload(); }} />}
    </Stack>
  );
}

/** The things people agreed to do; a person who may change the meeting ticks them off. */
export function ActionItemsTab({ meeting, reload }: Tab) {
  const { org } = usePortal();
  const act = useAct();
  const notes = meeting.notes;
  const items = notes?.actionItems ?? [];
  const canTick = meeting.canChange && meeting.status === ENDED;
  const tick = async (at: number, done: boolean) => {
    const changed = items.map((item, i) => (i === at ? { ...item, done } : item));
    if (await act(() => saveNotes(org.slug, meeting.id, { ...notes!, actionItems: changed }), done ? 'Marked as done.' : 'Marked as not done.')) reload();
  };
  if (items.length === 0) return <Empty>No action items were found in this meeting.</Empty>;
  return (
    <Card title="Action items">
      <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {items.map((item, i) => (
          <li key={`${i}-${item.text}`}>
            <FormControlLabel
              disabled={!canTick}
              control={<Checkbox checked={item.done} onChange={(e) => void tick(i, e.target.checked)} />}
              label={(
                <>
                  <Typography component="span" variant="body2" sx={{ textDecoration: item.done ? 'line-through' : 'none' }}>{item.text}</Typography>
                  {(item.owner || item.due) && <Typography component="span" variant="caption" color="text.secondary">{` ${[item.owner, item.due && `by ${item.due}`].filter(Boolean).join(' · ')}`}</Typography>}
                </>
              )}
            />
          </li>
        ))}
      </Stack>
    </Card>
  );
}

const FROM: Record<string, string> = { bot: 'recorded by the note taker', pasted: 'pasted by a person', uploaded: 'from an uploaded file' };

/** Everything that was said, searched and paged on the server. */
export function TranscriptTab({ meeting }: Tab) {
  const { org } = usePortal();
  const [typed, setTyped] = useState('');
  const [page, setPage] = useState(0);
  const q = useDebounced(typed.trim());
  const shown = !meeting.transcriptPurgedAt && meeting.transcriptLines > 0;
  const { data, error, reload } = useApi<TranscriptPage>(shown ? transcriptPath(org.slug, meeting.id, { q, page }) : null);
  if (meeting.transcriptPurgedAt) {
    return <Alert severity="info">{`The words were removed on ${when(meeting.transcriptPurgedAt)}, as the organization keeps them for ${meeting.transcriptDays} days. The notes are kept.`}</Alert>;
  }
  if (!shown) return <Empty>There are no words for this meeting yet.</Empty>;
  const pages = data ? Math.ceil(data.total / data.pageSize) : 0;
  return (
    <Card title="Words of the meeting">
      <Stack spacing={1.5}>
        <TextField size="small" label="Search the words" value={typed} onChange={(e) => { setTyped(e.target.value); setPage(0); }} sx={{ maxWidth: 360 }} />
        {error && <Problem error={error} retry={reload} />}
        {!data ? !error && <Loading /> : (
          <>
            <Typography variant="caption" color="text.secondary">{`${data.total} lines, ${FROM[data.from] ?? data.from}.`}</Typography>
            {data.items.length === 0 ? <Empty>No line has those words.</Empty> : (
              <Stack component="ol" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
                {data.items.map((l) => (
                  <Stack component="li" key={`${l.seg}-${l.n}`} direction="row" sx={{ gap: 1.5, alignItems: 'baseline' }}>
                    <Typography variant="caption" color="text.secondary" sx={{ minWidth: 48, fontVariantNumeric: 'tabular-nums' }}>{clock(l.startMs)}</Typography>
                    <Typography variant="body2">{l.speaker && <strong>{`${l.speaker}: `}</strong>}{l.text}</Typography>
                  </Stack>
                ))}
              </Stack>
            )}
            {pages > 1 && <Pagination count={pages} page={page + 1} onChange={(_, p) => setPage(p - 1)} />}
          </>
        )}
      </Stack>
    </Card>
  );
}

/** A speaker's new name, for every line they said. */
function RenameDialog({ meeting, speaker, onDone, onClose }: Readonly<{ meeting: MeetingDetail; speaker: Speaker; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(speakerSchema, {
    defaultValues: { to: speaker.name },
    onSubmit: async (values) => {
      await renameSpeaker(org.slug, meeting.id, speaker.name, values.to);
      notifySuccess('The speaker was renamed.');
      onDone();
    },
  });
  return (
    <FormDialog title={`Rename ${speaker.name}`} onClose={onClose} form={form} submitLabel="Rename" description="Every line this speaker said gets the new name. A name that is already there joins the two speakers.">
      <FormText name="to" label="New name" required />
    </FormDialog>
  );
}

/** Who spoke: each name on the transcript with its lines, words and time. Whoever may change the meeting can give a name another one. */
export function SpeakersTab({ meeting }: Tab) {
  const { org } = usePortal();
  const [renaming, setRenaming] = useState<Speaker | null>(null);
  const canRename = meeting.canChange && ['completed', 'failed', 'cancelled'].includes(meeting.status);
  if (meeting.transcriptPurgedAt) return <Alert severity="info">The words were removed, so there is nobody to list. The notes are kept.</Alert>;
  if (meeting.transcriptLines === 0) return <Empty>There are no words for this meeting yet, so nobody is listed.</Empty>;
  return (
    <Loaded<Speakers> path={speakersPath(org.slug, meeting.id)}>
      {(data, again) => (
        <Stack spacing={2}>
          <Card title="Who spoke">
            <Stack spacing={1.5}>
              <Rows
                label="Speakers" rows={data.items} id={(s) => s.name} empty="Nobody was named on the transcript."
                cols={[
                  { head: 'Speaker', cell: (s) => s.name },
                  { head: 'Lines', cell: (s) => s.lines, num: true },
                  { head: 'Words', cell: (s) => s.words, num: true },
                  { head: 'Time spoken', cell: (s) => lengthOf(s.seconds), num: true },
                  { head: 'Share', cell: (s) => `${s.share}%`, num: true },
                  ...(canRename ? [{ head: '', cell: (s: Speaker) => <Button size="small" color="inherit" onClick={() => setRenaming(s)} aria-label={`Rename ${s.name}`}>Rename</Button> }] : []),
                ]}
              />
              {data.unnamed.lines > 0 && <Typography variant="caption" color="text.secondary">{`${data.unnamed.lines} of ${data.lines} lines have no name, so they are not counted above.`}</Typography>}
              {canRename && data.items.length > 0 && <Typography variant="caption" color="text.secondary">Notes written before a rename keep the old name until you write them again.</Typography>}
            </Stack>
          </Card>
          {renaming && <RenameDialog meeting={meeting} speaker={renaming} onClose={() => setRenaming(null)} onDone={() => { setRenaming(null); again(); }} />}
        </Stack>
      )}
    </Loaded>
  );
}

const humanize = (action: string) => `${action.charAt(0).toUpperCase()}${action.slice(1).replaceAll('-', ' ')}`;

/** Who did what to the meeting, newest first. */
export function ActivityTab({ meeting }: Tab) {
  const { org } = usePortal();
  return (
    <Loaded<{ items: Step[] }> path={activityPath(org.slug, meeting.id)}>
      {(trail) => (
        <Rows
          label="Activity" rows={trail.items} id={(s) => `${s.at}-${s.action}`} empty="Nothing has happened to this meeting yet."
          cols={[
            { head: 'When', cell: (s) => when(s.at) },
            { head: 'What', cell: (s) => humanize(s.action) },
            { head: 'Who', cell: (s) => s.by },
            { head: 'Note', cell: (s) => s.note || '—' },
          ]}
        />
      )}
    </Loaded>
  );
}
