/**
 * The subtitles of one learning, a track per language: from a file, typed line by line, translated by AI, or written
 * from what a speech service hears. What a machine wrote says so until somebody checked and saved it.
 */
import {
  errorMessage, formatDateTime, FormDialog, FormRows, FormSelect, FormText, notifySuccess, uiLocale, useConfirm, useFormField, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ChangeEvent } from 'react';
import { deleteSubtitles, listenForSubtitles, saveSubtitles, subtitlesFile, translateSubtitles, type SubtitleTrack, type SubtitleTracks } from './api.ts';
import type { Option } from './common.tsx';
import { clockOf, msOf, MOST_SUBTITLE_BYTES, subtitleFileSchema, subtitleLinesSchema, translateSchema } from './schemas.ts';

/** Languages offered first; a track in any other one keeps its own. */
const CODES = [
  'en', 'ar', 'bn', 'bg', 'ca', 'zh-Hans', 'zh-Hant', 'hr', 'cs', 'da', 'nl', 'et', 'fil', 'fi', 'fr', 'de', 'el', 'gu', 'he', 'hi', 'hu', 'id', 'it', 'ja', 'kn', 'ko', 'lv', 'lt', 'ms', 'ml',
  'mr', 'ne', 'no', 'fa', 'pl', 'pt', 'pt-BR', 'pa', 'ro', 'ru', 'sr', 'si', 'sk', 'sl', 'es', 'sw', 'sv', 'ta', 'te', 'th', 'tr', 'uk', 'ur', 'vi',
];
/** Longer tracks are changed in their file. */
const MOST_ROWS = 200;

/** A code the browser does not take for one (an imported record may hold any text) is shown as it is. */
export function languageName(code: string): string {
  try {
    return new Intl.DisplayNames(uiLocale(), { type: 'language' }).of(code)!;
  } catch {
    return code;
  }
}
const languages = (without: readonly string[]): Option[] =>
  CODES.filter((c) => !without.includes(c)).map((value) => ({ value, label: languageName(value) })).sort((a, b) => a.label.localeCompare(b.label));

const MADE_BY = { person: 'Written by a person', translation: 'Translated by AI', speech: 'Written from the video' };

type Props = Readonly<{ learning: string; tracks: SubtitleTracks; onChanged: () => void }>;

export function Subtitles({ learning, tracks: { items, canListen }, onChanged }: Props) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [open, setOpen] = useState<{ as: 'file' | 'lines' | 'translate'; track?: SubtitleTrack } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState('');

  const act = async (what: string, run: () => Promise<unknown>) => {
    setProblem(null);
    setBusy(what);
    try {
      await run();
      onChanged();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy('');
    }
  };
  const remove = async (t: SubtitleTrack) => {
    if (!await confirm({ title: `Delete the subtitles in ${languageName(t.language)}?`, message: 'The player does not offer this language any more.', destructive: true })) return;
    await act('Deleting…', () => deleteSubtitles(org.slug, learning, t.language));
  };
  const done = () => {
    setOpen(null);
    onChanged();
  };
  return (
    <Box component="section" aria-label="Subtitles">
      <Typography component="h3" variant="subtitle2" sx={{ mb: 1 }}>Subtitles</Typography>
      <Stack spacing={1}>
        {items.length === 0 && <Typography variant="body2" color="text.secondary">None yet. They help people who watch without sound, or in another language.</Typography>}
        {items.map((t) => (
          <Box key={t.id} role="group" aria-label={`Subtitles in ${languageName(t.language)}`} sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 1 }}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{languageName(t.language)}</Typography>
            <Typography variant="caption" color="text.secondary" component="p">
              {t.cues.length} {t.cues.length === 1 ? 'line' : 'lines'} · {MADE_BY[t.madeBy]} · {formatDateTime(t.updatedAt)}
            </Typography>
            {!t.checked && <Alert severity="warning" sx={{ my: 0.5 }}>Nobody checked these yet.{t.madeBy === 'speech' && ' The times are a guess.'} Read them, then save them.</Alert>}
            {t.videoChanged && <Alert severity="warning" sx={{ my: 0.5 }}>The video was changed after these were made.</Alert>}
            <Stack direction="row" sx={{ flexWrap: 'wrap', alignItems: 'center', gap: 0.5 }}>
              {t.cues.length <= MOST_ROWS && <Button disabled={Boolean(busy)} onClick={() => setOpen({ as: 'lines', track: t })}>{t.checked ? 'Change' : 'Check and change'}</Button>}
              <Button disabled={Boolean(busy)} onClick={() => setOpen({ as: 'translate', track: t })}>Translate</Button>
              <Link href={subtitlesFile(org.slug, learning, t)} download={`subtitles-${t.language}.vtt`} variant="button" sx={{ px: 1, py: 1.25 }}>Download</Link>
              <Button color="error" disabled={Boolean(busy)} onClick={() => void remove(t)}>Delete</Button>
            </Stack>
          </Box>
        ))}
        {problem && <Alert severity="error">{problem}</Alert>}
        <Box role="status" sx={{ typography: 'caption', color: 'text.secondary' }}>{busy}</Box>
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
          <Button color="inherit" disabled={Boolean(busy)} onClick={() => setOpen({ as: 'file' })}>Upload subtitles</Button>
          <Button color="inherit" disabled={Boolean(busy)} onClick={() => setOpen({ as: 'lines' })}>Type subtitles</Button>
          {canListen && <Button color="inherit" disabled={Boolean(busy)} onClick={() => void act('Listening to the video. This can take a minute.', () => listenForSubtitles(org.slug, learning))}>Write them from the video</Button>}
        </Stack>
      </Stack>
      {open?.as === 'file' && <UploadDialog learning={learning} tracks={items} onClose={() => setOpen(null)} onDone={done} />}
      {open?.as === 'lines' && <LinesDialog learning={learning} track={open.track} tracks={items} onClose={() => setOpen(null)} onDone={done} />}
      {open?.as === 'translate' && <TranslateDialog learning={learning} track={open.track!} tracks={items} onClose={() => setOpen(null)} onDone={done} />}
    </Box>
  );
}

type DialogProps = Readonly<{ learning: string; tracks: SubtitleTrack[]; onClose: () => void; onDone: () => void }>;

/** Reads a subtitle file into the form: the server checks and stores its text. */
function SubtitleFile({ name }: Readonly<{ name: string }>) {
  const { value, error, onChange } = useFormField<string>(name);
  const [picked, setPicked] = useState('');
  const [wrong, setWrong] = useState('');
  const pick = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    const big = file.size > MOST_SUBTITLE_BYTES;
    setWrong(big ? `Use a file of at most ${MOST_SUBTITLE_BYTES / 1000} KB` : '');
    setPicked(big ? '' : file.name);
    onChange(big ? '' : await file.text());
  };
  const message = wrong || error;
  return (
    <Box>
      <Button component="label" variant="outlined" color="inherit">
        {value ? 'Choose another file' : 'Choose a file'}
        <input type="file" hidden name={name} accept=".vtt,.srt,text/vtt,application/x-subrip" aria-label="Subtitle file" onChange={(e) => void pick(e)} />
      </Button>
      <FormHelperText error={Boolean(message)}>{message || picked || 'A .vtt or .srt file. Only its text and times are kept.'}</FormHelperText>
    </Box>
  );
}

function UploadDialog({ learning, tracks, onClose, onDone }: DialogProps) {
  const { org } = usePortal();
  const form = useSchemaForm(subtitleFileSchema, {
    defaultValues: { language: '', file: '' },
    onSubmit: async ({ language, file }) => {
      await saveSubtitles(org.slug, learning, language, { file, version: tracks.find((t) => t.language === language)?.version });
      notifySuccess('Subtitles saved.');
      onDone();
    },
  });
  const there = tracks.some((t) => t.language === form.watch('language'));
  return (
    <FormDialog form={form} title="Upload subtitles" submitLabel="Save" onClose={onClose}>
      <FormSelect name="language" label="Language" size="small" options={languages([])} hint={there ? 'The subtitles in this language are replaced.' : undefined} />
      <SubtitleFile name="file" />
    </FormDialog>
  );
}

type Row = { start: string; end: string; text: string };

function LinesDialog({ learning, track, tracks, onClose, onDone }: DialogProps & Readonly<{ track?: SubtitleTrack }>) {
  const { org } = usePortal();
  const form = useSchemaForm(subtitleLinesSchema, {
    defaultValues: {
      language: track?.language ?? '',
      cues: track?.cues.map((c): Row => ({ start: clockOf(c.start), end: clockOf(c.end), text: c.text })) ?? [{ start: '0:00', end: '0:03', text: '' }],
    },
    onSubmit: async ({ language, cues }) => {
      const lines = cues.map((c) => ({ start: msOf(c.start)!, end: msOf(c.end)!, text: c.text })).sort((a, b) => a.start - b.start);
      await saveSubtitles(org.slug, learning, language, { cues: lines, version: track?.version });
      notifySuccess('Subtitles saved.');
      onDone();
    },
  });
  const options = track ? [{ value: track.language, label: languageName(track.language) }] : languages(tracks.map((t) => t.language));
  const next = (): Row => {
    const last = msOf(form.getValues('cues').at(-1)!.end) ?? 0;
    return { start: clockOf(last), end: clockOf(last + 3000), text: '' };
  };
  return (
    <FormDialog form={form} title={track ? `Subtitles in ${languageName(track.language)}` : 'Type subtitles'} description="Times are minutes and seconds from the start of the video, such as 1:05.5. The lines are put in order when you save." maxWidth="md" submitLabel="Save" onClose={onClose}>
      <FormSelect name="language" label="Language" size="small" options={options} disabled={Boolean(track)} />
      <FormRows<Row> name="cues" label="Lines" newRow={next} rowTitle={(_, i) => `Line ${i + 1}`} addLabel="Add a line" min={1} max={MOST_ROWS}>
        {(nameOf) => (
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
            <Stack direction="row" spacing={1.5}>
              <FormText name={nameOf('start')} label="From" size="small" sx={{ minWidth: 100 }} />
              <FormText name={nameOf('end')} label="To" size="small" sx={{ minWidth: 100 }} />
            </Stack>
            <FormText name={nameOf('text')} label="What is said" size="small" multiline />
          </Stack>
        )}
      </FormRows>
    </FormDialog>
  );
}

function TranslateDialog({ learning, track, tracks, onClose, onDone }: DialogProps & Readonly<{ track: SubtitleTrack }>) {
  const { org } = usePortal();
  const form = useSchemaForm(translateSchema, {
    defaultValues: { to: '' },
    onSubmit: async ({ to }) => {
      await translateSubtitles(org.slug, learning, track.language, to);
      notifySuccess(`Translated to ${languageName(to)}. Read it before you rely on it.`);
      onDone();
    },
  });
  // What somebody checked is never written over.
  const taken = tracks.filter((t) => t.checked || t.language === track.language).map((t) => t.language);
  return (
    <FormDialog form={form} title={`Translate from ${languageName(track.language)}`} description="AI translates every line and keeps the times. A long video can take a minute." submitLabel="Translate" onClose={onClose}>
      <FormSelect name="to" label="To" size="small" options={languages(taken)} />
    </FormDialog>
  );
}
