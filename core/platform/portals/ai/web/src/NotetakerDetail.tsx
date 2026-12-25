import {
  ActionButton, DetailHero, DetailPage, downloadBlob, Loading, Problem, sectionPath, StatTile, StatusChip, useApi, useChoices, useConfirm, usePolling, usePortal, type TabItem,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { count, useAct, when } from './common.tsx';
import { ShareDialog, WordsDialog } from './meetingForms.tsx';
import { DeliveriesTab } from './MeetingDeliveries.tsx';
import { ActionItemsTab, ActivityTab, NotesTab, SpeakersTab, TranscriptTab } from './meetingTabs.tsx';
import { exportMeeting, meetingAction, meetingPath, removeMeeting, removeWords, type MeetingDetail } from './notetakerApi.ts';
import { lengthOf, MeetingStatus, NotesStatus } from './notetakerParts.tsx';

type Open = Readonly<{ onOpen: (id: string | null) => void }>;
type Page = Readonly<{ meeting: MeetingDetail; reload: () => void }>;

/** What a person is told while a meeting is on its way. */
const NOW: Record<string, string> = {
  queued: 'Waiting for the note taker to be free. It joins as soon as it can.',
  joining: 'The note taker is opening the Google Meet.',
  'waiting-admission': 'The note taker is waiting to be let in. Let it in from the Google Meet.',
  recording: 'The note taker is in the meeting and listening.',
  processing: 'The meeting is over. The notes are being written.',
};
/** The meeting changes by itself while it is in one of these. */
const BUSY = Object.keys(NOW);

/** Join, stop, cancel, try again, write the notes again, review, export, add or remove the words, delete: what this person may do now. */
function Actions({ meeting, reload, onOpen }: Page & Open) {
  const { org } = usePortal();
  const act = useAct();
  const confirm = useConfirm();
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  const [adding, setAdding] = useState(false);
  const [sharing, setSharing] = useState(false);
  const { canShare, enabled, sharedWith } = meeting.sharing;
  const has = (action: string) => meeting.canChange && meeting.actions.includes(action);
  const step = async (action: string, done: string) => {
    if (await act(() => meetingAction(org.slug, meeting.id, action), done)) reload();
  };
  const sure = async (title: string, message: string, confirmLabel: string, run: () => Promise<unknown>, destructive = false) => {
    if (await confirm({ title, message, confirmLabel, destructive })) await run();
  };
  const download = async (format: 'markdown' | 'text', transcript: boolean) => {
    setMenu(null);
    await act(async () => {
      const file = await exportMeeting(org.slug, meeting.id, format, transcript);
      downloadBlob(new Blob([file.content], { type: file.mime }), file.fileName);
    }, 'The file is ready.');
  };
  return (
    <>
      {meeting.meetUrl && <ActionButton label="Open Google Meet" href={meeting.meetUrl} />}
      {has('join-now') && <Button variant="contained" onClick={() => void step('join', 'The note taker will join shortly.')}>Join now</Button>}
      {has('stop') && (
        <Button color="inherit" variant="outlined" onClick={() => void sure('Stop the note taker?', 'It leaves the meeting and writes the notes from what it heard so far.', 'Stop and write the notes', () => step('stop', 'Stopped. The notes are being written.'))}>
          Stop
        </Button>
      )}
      {has('retry') && <Button variant="contained" onClick={() => void step('retry', 'The note taker will try again.')}>Try again</Button>}
      {has('add-transcript') && <Button color="inherit" variant="outlined" onClick={() => setAdding(true)}>Add the words</Button>}
      {has('regenerate') && (
        <Button color="inherit" variant="outlined" onClick={() => void sure('Write the notes again?', 'The notes saved now are replaced, and so are the changes made to them.', 'Write them again', () => step('regenerate', 'The notes were written again.'))}>
          Write notes again
        </Button>
      )}
      {has('review') && <Button color="inherit" variant="outlined" onClick={() => void step('review', 'The notes are marked as reviewed.')}>Mark as reviewed</Button>}
      {meeting.actions.includes('export') && (
        <>
          <Button color="inherit" variant="outlined" aria-haspopup="menu" onClick={(e) => setMenu(e.currentTarget)}>Export</Button>
          <Menu anchorEl={menu} open={menu !== null} onClose={() => setMenu(null)}>
            <MenuItem onClick={() => void download('markdown', false)}>Notes as Markdown</MenuItem>
            <MenuItem onClick={() => void download('text', false)}>Notes as plain text</MenuItem>
            {meeting.transcriptLines > 0 && <MenuItem onClick={() => void download('markdown', true)}>Notes and words as Markdown</MenuItem>}
          </Menu>
        </>
      )}
      {canShare && (enabled || sharedWith.length > 0) && <Button color="inherit" variant="outlined" onClick={() => setSharing(true)}>Share</Button>}
      {has('cancel') && (
        <Button color="inherit" onClick={() => void sure('Cancel this meeting?', 'The note taker will not join it.', 'Cancel the meeting', () => step('cancel', 'The meeting is cancelled.'))}>Cancel</Button>
      )}
      {has('remove-transcript') && (
        <Button
          color="inherit"
          onClick={() => void sure('Remove the words?', 'The words are deleted for good. The notes are kept.', 'Remove the words', async () => {
            if (await act(() => removeWords(org.slug, meeting.id), 'The words are removed.')) reload();
          }, true)}
        >
          Remove the words
        </Button>
      )}
      {has('delete') && (
        <Button
          color="error"
          onClick={() => void sure(`Delete ${meeting.title}?`, 'The notes and the words are deleted for good.', 'Delete', async () => {
            if (await act(() => removeMeeting(org.slug, meeting.id), 'The meeting is deleted.')) onOpen(null);
          }, true)}
        >
          Delete
        </Button>
      )}
      {sharing && <ShareDialog meeting={meeting} onClose={() => setSharing(false)} onDone={() => { setSharing(false); reload(); }} />}
      {adding && <WordsDialog id={meeting.id} title={meeting.title} onClose={() => setAdding(false)} onDone={() => { setAdding(false); reload(); }} />}
    </>
  );
}

function Opened({ meeting, reload, onOpen }: Page & Open) {
  const { org } = usePortal();
  const uses = useChoices('meetings', 'use');
  const languages = useChoices('meetings', 'language');
  const tab = { meeting, reload };
  const open = meeting.notes ? meeting.notes.actionItems.filter((item) => !item.done).length : null;
  const tabs: TabItem[] = [
    { value: 'notes', label: 'Notes', content: <NotesTab {...tab} /> },
    { value: 'actions', label: 'Action items', count: open, content: <ActionItemsTab {...tab} /> },
    { value: 'words', label: 'Transcript', content: <TranscriptTab {...tab} /> },
    { value: 'speakers', label: 'Speakers', content: <SpeakersTab {...tab} /> },
    ...(meeting.canChange ? [{ value: 'sent', label: 'Sent', content: <DeliveriesTab {...tab} /> }] : []),
    { value: 'activity', label: 'Activity', content: <ActivityTab {...tab} /> },
  ];
  const now = NOW[meeting.status];
  return (
    <DetailPage
      backTo={sectionPath(org.slug, 'notetaker')} backLabel="All meetings" tabs={tabs} tabsLabel="Meeting sections"
      hero={(
        <Stack spacing={1.5}>
          <DetailHero
            title={meeting.title}
            subtitle={[uses.label(meeting.use), languages.label(meeting.language), meeting.linked && `About ${meeting.linked.label || meeting.linked.id}`, meeting.guests.length > 0 && `With ${meeting.guests.join(', ')}`].filter(Boolean).join(' · ')}
            chips={<><MeetingStatus status={meeting.status} /><NotesStatus status={meeting.notesStatus} />{meeting.reviewedAt && <StatusChip label="Reviewed" tone="good" />}{meeting.sharing.sharedWith.length > 0 && <StatusChip label={`Shared with ${meeting.sharing.sharedWith.length}`} tone="info" />}</>}
            actions={<Actions {...tab} onOpen={onOpen} />}
            stats={(
              <>
                <StatTile label="When" value={when(meeting.scheduledAt)} />
                <StatTile label="Length" value={lengthOf(meeting.durationSeconds)} hint={meeting.segmentsTotal > 0 ? `${meeting.segmentsDone} of ${meeting.segmentsTotal} parts heard` : undefined} />
                <StatTile label="Words" value={`${count(meeting.transcriptLines)} lines`} />
                <StatTile label="Booked by" value={meeting.owner} />
              </>
            )}
          />
          {meeting.sharedWithMe && <Alert severity="info">{`${meeting.owner} shared this meeting with you. You can read it but not change it.`}</Alert>}
          {now && <Alert severity="info">{now}</Alert>}
          {meeting.failureReason && <Alert severity={meeting.status === 'failed' ? 'error' : 'warning'}>{meeting.failureReason}</Alert>}
        </Stack>
      )}
    />
  );
}

/** One meeting on its own page; it reads itself again while it is on its way. */
export function NotetakerDetail({ id, onOpen }: Readonly<{ id: string }> & Open) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<MeetingDetail>(meetingPath(org.slug, id));
  usePolling(reload, { intervalMs: 5000, enabled: data !== null && (BUSY.includes(data.status) || data.notesStatus === 'generating') });
  return (
    <>
      {error && <Problem error={error} retry={reload} />}
      {data ? <Opened meeting={data} reload={reload} onOpen={onOpen} /> : error ? <Button color="inherit" onClick={() => onOpen(null)}>All meetings</Button> : <Loading />}
    </>
  );
}
