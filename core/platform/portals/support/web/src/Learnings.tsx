/**
 * Learnings: short help videos by topic. The table with how each one is doing; one learning in a player
 * (`?learning=<id>`), where it is published, taken back, changed, shared or deleted; and the form that adds or changes
 * one. The server checks it against the rules on the Settings page (length, formats, thumbnail, description).
 */
import {
  type ColumnFilter, errorMessage, type Field, fileUrl, FormCheckboxes, FormDialog, FormNumber, FormRecordInput, FormRows, FormSelect, FormTags, FormText, KeyValues, notifySuccess, type PortalRecord,
  recordApi, type RecordPage, SectionHeader, useApi, useChoices, useConfirm, useFormField, usePortal, useSchemaForm, MoreFields, t,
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
import {
  chaptersOf, createLearning, deleteLearning, listPath, num, publishLearning, str, subtitlesFile, subtitlesPath, updateLearning, versionsOf, versionSrc, videoSrc, type Audience, type LearningInput,
  type SubtitleTracks,
} from './api.ts';
import { Chip, filesOf, Loading, Problem, SelectField, useParam, type Option } from './common.tsx';
import { LearningComments } from './LearningComments.tsx';
import { QueueTable, type Cells } from './QueueTable.tsx';
import { clockOf, learningSchema, MOST_CHAPTERS, MOST_VERSIONS, msOf } from './schemas.ts';
import { Subtitles } from './Subtitles.tsx';
import { VideoSection } from './VideoSection.tsx';
import { WatchPlayer } from './WatchPlayer.tsx';

export const LANGUAGES = [
  { value: 'en', label: 'English' },
  { value: 'hi', label: 'Hindi' },
  { value: 'other', label: 'Other' },
];
/** The name of a language of the list (its code when it is not on the list). */
export const languageLabel = (code: string) => LANGUAGES.find((l) => l.value === code)?.label ?? code;
const STATUSES = [
  { value: 'draft', label: 'Draft' },
  { value: 'published', label: 'Published' },
];
export const AUDIENCE_OPTIONS: Array<{ value: Audience; label: string }> = [
  { value: 'everyone', label: 'Everyone' },
  { value: 'staff', label: 'Staff' },
  { value: 'customers', label: 'Customers' },
  { value: 'chosen', label: 'Chosen people and roles' },
];
const ROLE_OPTIONS = [
  { value: 'owner', label: 'Owners' },
  { value: 'admin', label: 'Admins' },
  { value: 'member', label: 'Members' },
];
const SHOWN = ['title', 'topic', 'audience', 'area', 'language', 'status', 'views', 'plays', 'likes', 'helpful'];
const ORDER = { field: 'sortOrder', dir: 'asc' } as const;

export function Learnings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [topic, setTopic] = useState('');
  const [open, setOpen] = useParam('learning');
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const topics = useApi<RecordPage>(listPath(org.slug, 'learning-topics', {}, '', { field: 'sortOrder', dir: 'asc' }));
  const options: Option[] = useMemo(() => (topics.data?.items ?? []).map((t) => ({ value: t.id, label: str(t.values.label) })), [topics.data]);
  const lists = useApi<RecordPage>(listPath(org.slug, 'learning-playlists', {}, '', { field: 'sortOrder', dir: 'asc' }));
  const playlists: Option[] = useMemo(() => (lists.data?.items ?? []).map((p) => ({ value: p.id, label: str(p.values.title) })), [lists.data]);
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
      {open && !editing && <Preview id={open} topics={options} playlists={playlists} onClose={() => setOpen(null)} onEdit={setEditing} onChanged={() => reload.current?.()} />}
      {editing && (
        <LearningDialog
          learning={editing === 'new' ? null : editing}
          topics={options}
          playlists={playlists}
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
function Preview({ id, topics, playlists, onClose, onEdit, onChanged }: Readonly<{ id: string; topics: Option[]; playlists: Option[]; onClose: () => void; onEdit: (learning: PortalRecord) => void; onChanged: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const areas = useChoices('learnings', 'area');
  const loaded = useApi<PortalRecord>(recordApi(org.slug, 'learnings', id));
  const subtitles = useApi<SubtitleTracks>(subtitlesPath(org.slug, id));
  const [fresh, setFresh] = useState<PortalRecord | null>(null);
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
  const sent = Boolean(str(v.videoFile));
  const others = versionsOf(v.audioVersions);
  const chapters = chaptersOf(v.chapters);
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
          <LearningPlayer id={id} learning={learning} tracks={subtitles.data} />
          {str(v.description) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{str(v.description)}</Typography>}
          <KeyValues
            items={[
              ['Status', <Chip key="status" value={v.status} />],
              ['Topic', topics.find((t) => t.value === v.topic)?.label ?? '—'],
              ['Length', `${num(v.durationSec) ?? 0} seconds`],
              ['Language', languageLabel(str(v.language))],
              ['Other languages', others.map((o) => `${languageLabel(o.language)} (${o.kind === 'audio' ? 'sound' : 'video'})`).join(', ') || '—'],
              ['Who may watch', audienceText(v)],
              ['Area', areas.label(v.area) || 'No area'],
              ['Playlist', playlists.find((p) => p.value === v.playlist)?.label ?? 'No playlist'],
              ['Chapters', chapters.length === 1 ? '1 chapter' : `${chapters.length || 'No'} chapters`],
              ['Views', String(num(v.views) ?? 0)],
            ]}
          />
          {problem && <Alert severity="error">{problem}</Alert>}
          {(num(v.comments) ?? 0) > 0 && <LearningComments learning={id} onChanged={loaded.reload} />}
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

/** What the learning's audience is, in words. */
function audienceText(v: Record<string, unknown>): string {
  const audience = AUDIENCE_OPTIONS.find((a) => a.value === v.audience) ?? AUDIENCE_OPTIONS[0]!;
  if (audience.value !== 'chosen') return audience.label;
  const roles = (Array.isArray(v.audienceRoles) ? v.audienceRoles : []).map((r) => ROLE_OPTIONS.find((o) => o.value === r)?.label ?? String(r));
  return `Chosen: ${[...(Array.isArray(v.audienceEmails) ? v.audienceEmails : []), ...roles].join(', ')}`;
}

/** The learning's video as an editor previews it: with its subtitles, chapters and the other languages it is heard in. */
function LearningPlayer({ id, learning, tracks }: Readonly<{ id: string; learning: PortalRecord; tracks: SubtitleTracks | null }>) {
  const { org } = usePortal();
  const v = learning.values;
  const cover = filesOf([v.thumbnail])[0];
  const own = str(v.videoFile) ? videoSrc(org.slug, id) : str(v.videoUrl);
  const versions = versionsOf(v.audioVersions).map((o) => ({ language: o.language, label: languageLabel(o.language), url: o.file ? versionSrc(org.slug, id, o.language) : o.url, kind: o.kind }));
  return (
    <WatchPlayer
      title={str(v.title)}
      src={own}
      label={languageLabel(str(v.language))}
      poster={cover ? fileUrl(org.slug, cover.id) : undefined}
      versions={versions}
      tracks={(tracks?.items ?? []).map((t) => ({ key: `${t.id}-${t.version}`, language: t.language, src: subtitlesFile(org.slug, id, t) }))}
      chapters={chaptersOf(v.chapters)}
    />
  );
}

type VersionRow = { language: string; url: string; file: string; durationSec: string };

/** One other language in the form: which one, and its link or sent video with its length. */
function OtherLanguage({ nameOf, index }: Readonly<{ nameOf: (field: string) => string; index: number }>) {
  const main = useFormField<string>('language');
  return (
    <Stack spacing={1.5}>
      <FormSelect name={nameOf('language')} label="Spoken in" size="small" options={LANGUAGES.filter((l) => l.value !== main.value)} />
      <VideoSection
        held={null}
        place={{
          file: nameOf('file'), url: nameOf('url'), length: nameOf('durationSec'), link: 'Link to the video or sound',
          hint: 'An https link to a video, or a sound file (mp3, m4a, aac, ogg, wav), of the same recording.',
          lengthLabel: 'Its length (seconds)', send: 'Send its video', picker: `Video file for language ${index + 1}`,
        }}
      />
    </Stack>
  );
}

const THUMBNAIL: Field = { key: 'thumbnail', label: 'Thumbnail', type: 'file', accept: ['image/*'], maxSizeMb: 5 };

type ChapterRow = { time: string; title: string };

/** Who may watch: the audience, and for a chosen one the people and roles. */
function WhoMayWatch() {
  const audience = useFormField<string>('audience');
  return (
    <Stack spacing={1.5}>
      <FormSelect name="audience" label="Who may watch" size="small" options={AUDIENCE_OPTIONS} />
      {audience.value === 'chosen' && (
        <>
          <FormTags name="audienceEmails" label="People (email addresses)" hint="Type an email address and press Enter to add" />
          <FormCheckboxes name="audienceRoles" label="Roles" options={ROLE_OPTIONS} />
        </>
      )}
    </Stack>
  );
}

export function LearningDialog({ learning, topics, playlists, onClose, onDone }: Readonly<{
  learning: PortalRecord | null;
  topics: Array<{ value: string; label: string }>;
  playlists: Array<{ value: string; label: string }>;
  onClose: () => void;
  onDone: () => void;
}>) {
  const { org } = usePortal();
  const areas = useChoices('learnings', 'area');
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
      audioVersions: versionsOf(v.audioVersions).map((o) => ({ language: o.language, url: o.url, file: o.file ?? '', durationSec: String(o.durationSec) })),
      audience: AUDIENCE_OPTIONS.find((a) => a.value === v.audience)?.value ?? 'everyone',
      audienceEmails: Array.isArray(v.audienceEmails) ? v.audienceEmails.map(String) : [],
      audienceRoles: Array.isArray(v.audienceRoles) ? v.audienceRoles.map(String) : [],
      area: str(v.area),
      playlist: str(v.playlist),
      chapters: chaptersOf(v.chapters).map((c) => ({ time: clockOf(c.startSec * 1000), title: c.title })),
    },
    onSubmit: async ({ thumbnail, chapters, audienceEmails, audienceRoles, ...values }) => {
      const chosen = values.audience === 'chosen';
      const body: LearningInput = {
        ...values, thumbnail: thumbnail[0] ?? null, audienceEmails: chosen ? audienceEmails : [], audienceRoles: chosen ? audienceRoles : [],
        chapters: chapters.map((c) => ({ startSec: msOf(c.time)! / 1000, title: c.title })),
      };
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
      <FormSelect name="status" label="Status" size="small" options={STATUSES} />
      <MoreFields title={t('Description and picture')}>
        <Stack spacing={2.5}>
          <FormText name="description" label="Description" size="small" multiline minRows={2} />
          <FormRecordInput field={THUMBNAIL} module="learnings" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Audience')}>
        <Stack spacing={2.5}>
          <WhoMayWatch />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Placement')}>
        <Stack spacing={2.5}>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
            <FormSelect name="area" label="Area" size="small" none="No area" options={areas.offered(str(v.area))} />
            <FormSelect name="playlist" label="Playlist" size="small" none="No playlist" options={playlists} />
          </Stack>
          <FormNumber name="sortOrder" label="Order" size="small" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Chapters and languages')}>
        <Stack spacing={2.5}>
          <FormRows<ChapterRow>
            name="chapters"
            label="Chapters"
            newRow={() => ({ time: '', title: '' })}
            max={MOST_CHAPTERS}
            addLabel="Add a chapter"
            rowTitle={(_, i) => `Chapter ${i + 1}`}
          >
            {(nameOf) => (
              <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
                <FormText name={nameOf('time')} label="Starts at" size="small" placeholder="1:05" />
                <FormText name={nameOf('title')} label="Chapter title" size="small" />
              </Stack>
            )}
          </FormRows>
          <FormRows<VersionRow>
            name="audioVersions"
            label="Other languages"
            newRow={() => ({ language: '', url: '', file: '', durationSec: '' })}
            max={MOST_VERSIONS}
            addLabel="Add a language"
            rowTitle={(_, i) => `Language ${i + 1}`}
          >
            {(nameOf, index) => <OtherLanguage nameOf={nameOf} index={index} />}
          </FormRows>
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
