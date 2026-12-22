/**
 * Learnings: short help videos by topic. The table with how each one is doing; one learning in a player
 * (`?learning=<id>`), where it is published, taken back, changed, shared or deleted; and the form that adds or changes
 * one. The server checks it against the rules on the Settings page (length, formats, thumbnail, description).
 */
import {
  type ColumnFilter, errorMessage, type Field, fileUrl, FormDialog, FormNumber, FormRecordInput, FormSelect, FormText, KeyValues, notifySuccess, type PortalRecord, recordApi,
  type RecordPage, SectionHeader, useApi, useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useRef, useState } from 'react';
import { createLearning, deleteLearning, listPath, num, publishLearning, str, subtitlesFile, subtitlesPath, updateLearning, videoSrc, type LearningInput, type SubtitleTracks } from './api.ts';
import { Chip, filesOf, Loading, Problem, SelectField, useParam, type Option } from './common.tsx';
import { QueueTable, type Cells } from './QueueTable.tsx';
import { learningSchema } from './schemas.ts';
import { languageName, Subtitles } from './Subtitles.tsx';
import { VideoSection } from './VideoSection.tsx';

export const LANGUAGES = [
  { value: 'en', label: 'English' },
  { value: 'hi', label: 'Hindi' },
  { value: 'other', label: 'Other' },
];
const STATUSES = [
  { value: 'draft', label: 'Draft' },
  { value: 'published', label: 'Published' },
];
const SHOWN = ['title', 'topic', 'language', 'status', 'views', 'plays', 'likes', 'helpful'];
const ORDER = { field: 'sortOrder', dir: 'asc' } as const;

export function Learnings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [topic, setTopic] = useState('');
  const [open, setOpen] = useParam('learning');
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const topics = useApi<RecordPage>(listPath(org.slug, 'learning-topics', {}, '', { field: 'sortOrder', dir: 'asc' }));
  const options: Option[] = useMemo(() => (topics.data?.items ?? []).map((t) => ({ value: t.id, label: str(t.values.label) })), [topics.data]);
  const cells = useMemo<Cells>(() => ({
    topic: (l) => options.find((t) => t.value === l.values.topic)?.label ?? '—',
    status: (l) => <Chip value={l.values.status} />,
  }), [options]);
  const filters: ColumnFilter[] = topic ? [{ field: 'topic', op: 'eq', value: topic }] : [];

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Short help videos, grouped by topic."
        actions={<Button variant="contained" color="inherit" disabled={options.length === 0} onClick={() => setEditing('new')}>New learning</Button>}
      />
      {topics.data && options.length === 0 && <Typography variant="body2" color="text.secondary">Add a topic under Learning topics first.</Typography>}
      <QueueTable
        module="learnings"
        ariaLabel="Learnings"
        shown={SHOWN}
        cells={cells}
        createdLabel="Added"
        statuses={STATUSES}
        filters={filters}
        sort={ORDER}
        onOpen={setOpen}
        emptyText="No learnings yet."
        searchPlaceholder="Title or description"
        reloadRef={reload}
        extra={<Box sx={{ width: { xs: '100%', sm: 220 } }}><SelectField label="Topic" value={topic} onChange={setTopic} options={options} all="All topics" /></Box>}
      />
      {open && !editing && <Preview id={open} topics={options} onClose={() => setOpen(null)} onEdit={setEditing} onChanged={() => reload.current?.()} />}
      {editing && (
        <LearningDialog
          learning={editing === 'new' ? null : editing}
          topics={options}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            reload.current?.();
          }}
        />
      )}
    </Stack>
  );
}

/** One learning as a viewer sees it, with what can be done with it. */
function Preview({ id, topics, onClose, onEdit, onChanged }: Readonly<{ id: string; topics: Option[]; onClose: () => void; onEdit: (learning: PortalRecord) => void; onChanged: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const loaded = useApi<PortalRecord>(recordApi(org.slug, 'learnings', id));
  const subtitles = useApi<SubtitleTracks>(subtitlesPath(org.slug, id));
  const [fresh, setFresh] = useState<PortalRecord | null>(null);
  const [broken, setBroken] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const learning = fresh ?? loaded.data;

  const act = async (run: () => Promise<void>) => {
    setProblem(null);
    setBusy(true);
    try {
      await run();
      onChanged();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  if (!learning) {
    return (
      <Dialog open onClose={onClose} fullWidth maxWidth="sm" slotProps={{ paper: { 'aria-label': 'Learning' } }}>
        <DialogContent>{loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />}</DialogContent>
        <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
      </Dialog>
    );
  }
  const v = learning.values;
  const published = v.status === 'published';
  const cover = filesOf([v.thumbnail])[0];
  const sent = Boolean(str(v.videoFile));
  const remove = async () => {
    if (!await confirm({ title: `Delete “${str(v.title)}”?`, message: 'Nobody can watch it any more. What people watched stays in the insights.', destructive: true })) return;
    await act(async () => {
      await deleteLearning(org.slug, id);
      onClose();
    });
  };
  const copy = async () => {
    await navigator.clipboard.writeText(sent ? new URL(videoSrc(org.slug, id), window.location.origin).href : str(v.videoUrl));
    notifySuccess('The video link is copied.');
  };
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="learning-title">
      <DialogTitle id="learning-title">{str(v.title)}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={1.5}>
          {broken ? <Alert severity="warning">This video does not play here. Check that its link opens the video file itself, for everyone.</Alert> : (
            <Box
              component="video"
              controls
              playsInline
              preload="metadata"
              src={sent ? videoSrc(org.slug, id) : str(v.videoUrl)}
              poster={cover ? fileUrl(org.slug, cover.id) : undefined}
              onError={() => setBroken(true)}
              aria-label={`Video: ${str(v.title)}`}
              sx={{ width: '100%', maxHeight: 420, bgcolor: 'common.black', borderRadius: 1 }}
            >
              {subtitles.data?.items.map((t) => <track key={`${t.id}-${t.version}`} kind="subtitles" srcLang={t.language} label={languageName(t.language)} src={subtitlesFile(org.slug, id, t)} />)}
            </Box>
          )}
          {str(v.description) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{str(v.description)}</Typography>}
          <KeyValues
            items={[
              ['Status', <Chip key="status" value={v.status} />],
              ['Topic', topics.find((t) => t.value === v.topic)?.label ?? '—'],
              ['Length', `${num(v.durationSec) ?? 0} seconds`],
              ['Views', String(num(v.views) ?? 0)],
            ]}
          />
          {problem && <Alert severity="error">{problem}</Alert>}
          {subtitles.data ? <Subtitles learning={id} tracks={subtitles.data} onChanged={subtitles.reload} /> : subtitles.error && <Problem error={subtitles.error} retry={subtitles.reload} />}
        </Stack>
      </DialogContent>
      <DialogActions sx={{ flexWrap: 'wrap' }}>
        <Button color="error" disabled={busy} onClick={() => void remove()}>Delete</Button>
        <Button color="inherit" onClick={() => void copy()}>Copy video link</Button>
        <Button color="inherit" disabled={busy} onClick={() => onEdit(learning)}>Edit</Button>
        <Button color="inherit" onClick={onClose}>Close</Button>
        <Button variant="contained" color="inherit" disabled={busy} onClick={() => void act(async () => setFresh((await publishLearning(org.slug, id, published ? 'draft' : 'published')).learning))}>
          {published ? 'Take back to draft' : 'Publish'}
        </Button>
      </DialogActions>
    </Dialog>
  );
}

const THUMBNAIL: Field = { key: 'thumbnail', label: 'Thumbnail', type: 'file', accept: ['image/*'], maxSizeMb: 5 };

export function LearningDialog({ learning, topics, onClose, onDone }: Readonly<{
  learning: PortalRecord | null;
  topics: Array<{ value: string; label: string }>;
  onClose: () => void;
  onDone: () => void;
}>) {
  const { org } = usePortal();
  const v = learning?.values ?? {};
  const form = useSchemaForm(learningSchema, {
    defaultValues: {
      title: str(v.title),
      description: str(v.description),
      topic: str(v.topic) || str(topics[0]?.value),
      language: str(v.language) || 'en',
      videoUrl: str(v.videoUrl),
      videoFile: str(v.videoFile),
      durationSec: String(num(v.durationSec) ?? ''),
      status: str(v.status) === 'published' ? 'published' : 'draft',
      sortOrder: String(num(v.sortOrder) ?? 0),
      thumbnail: filesOf([v.thumbnail]),
    },
    onSubmit: async ({ thumbnail, ...values }) => {
      const body: LearningInput = { ...values, thumbnail: thumbnail[0] ?? null };
      if (learning) await updateLearning(org.slug, learning.id, { ...body, version: learning.version });
      else await createLearning(org.slug, body);
      onDone();
    },
  });

  return (
    <FormDialog form={form} title={learning ? 'Edit learning' : 'New learning'} submitLabel={learning ? 'Save' : 'Add learning'} onClose={onClose}>
      <FormText name="title" label="Title" size="small" />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormSelect name="topic" label="Topic" size="small" options={topics} />
        <FormSelect name="language" label="Language" size="small" options={LANGUAGES} />
      </Stack>
      <VideoSection held={str(v.videoFile) ? { bytes: num(v.videoBytes), width: num(v.videoWidth), height: num(v.videoHeight) } : null} />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormNumber name="sortOrder" label="Order" size="small" />
        <FormSelect name="status" label="Status" size="small" options={STATUSES} />
      </Stack>
      <FormText name="description" label="Description" size="small" multiline minRows={2} />
      <FormRecordInput field={THUMBNAIL} module="learnings" />
    </FormDialog>
  );
}
