/**
 * Files of a message: photos and videos show in the conversation, everything else is a link that opens or saves it. In
 * the composer a file is sent as soon as it is picked; the message then names it.
 */
import { ApiError, errorMessage, fileSize, PickedFiles, request, t, uploadTo, useFormField, useFormScope, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { type ChatFile, fileApi, threadApi } from './api.ts';
import type { Recorded } from './recorder.ts';
import { type Added, MOST_FILES, MOST_MB } from './schema.ts';
import { VoiceButton, VoiceNote } from './Voice.tsx';

const ACCEPT = 'image/png,image/jpeg,image/gif,image/webp,video/mp4,video/webm,video/quicktime,.pdf,.doc,.docx,.xls,.xlsx,.ppt,.pptx,.csv,.txt';
const MEDIA = { display: 'block', maxWidth: 'min(100%, 360px)', maxHeight: 280, borderRadius: 1 };

function OneFile({ file }: Readonly<{ file: ChatFile }>) {
  const { org } = usePortal();
  const url = fileApi(org.slug, file.id);
  if (file.voice) return <VoiceNote file={file} />;
  if (file.mime.startsWith('image/')) {
    return <Link href={url} target="_blank" rel="noopener"><Box component="img" src={url} alt={file.name} loading="lazy" sx={MEDIA} /></Link>;
  }
  if (file.mime.startsWith('video/')) return <Box component="video" controls preload="metadata" src={url} aria-label={file.name} sx={MEDIA} />;
  return (
    <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>
      <Link href={url} target="_blank" rel="noopener">{file.name}</Link>
      <Typography component="span" variant="caption" color="text.secondary">{` · ${fileSize(file.size)}`}</Typography>
    </Typography>
  );
}

/** What came with a message. */
export function MessageFiles({ files }: Readonly<{ files: ChatFile[] }>) {
  if (files.length === 0) return null;
  return (
    <Stack spacing={0.5} sx={{ my: 0.5 }} aria-label={t('Files')}>
      {files.map((f) => <OneFile key={f.id} file={f} />)}
    </Stack>
  );
}

const reason = (e: unknown) => (e instanceof ApiError && e.fields.file) || errorMessage(e);

/** The files of the message being written (the form's field `files`). */
export function useAdded(thread: string) {
  const { org } = usePortal();
  const form = useFormScope();
  const { value, error } = useFormField<Added[]>('files');
  const [problem, setProblem] = useState<string | null>(null);
  const count = useRef(0);
  // Files arrive while others are picked or taken off: always start from what the form holds now.
  const change = (by: (files: Added[]) => Added[]) => {
    form.setValue('files', by(form.getValues('files') as Added[]), { shouldDirty: true });
    form.clearErrors(['files', 'text']);
  };
  /** Sends one file; `query` says more of a voice note. */
  const send = async (file: File, query = '') => {
    count.current += 1;
    const id = count.current;
    change((files) => [...files, { id, name: file.name }]);
    try {
      const kept = await uploadTo(`${threadApi(org.slug, thread, '/files')}${query}`, file) as ChatFile;
      change((files) => files.map((f) => (f.id === id ? { ...f, key: kept.id, file: kept } : f)));
    } catch (e) {
      change((files) => files.filter((f) => f.id !== id));
      setProblem(`${file.name}: ${reason(e)}`);
    }
  };
  const add = async (picked: File[]) => {
    const room = MOST_FILES - value.length;
    setProblem(picked.length > room ? t('Send at most {{n}} files at once.', { n: MOST_FILES }) : null);
    await Promise.all(picked.slice(0, room).map(async (file) => {
      if (file.size > MOST_MB * 1024 * 1024) setProblem(t('{{name}} is too big: use a file of at most {{mb}} MB.', { name: file.name, mb: MOST_MB }));
      else await send(file);
    }));
  };
  const addVoice = (file: File, note: Recorded) => {
    setProblem(null);
    return send(file, `?${new URLSearchParams({ seconds: String(note.seconds), peaks: note.peaks.join(',') }).toString()}`);
  };
  const takeOff = (file: { id: number; key?: string }) => {
    setProblem(null);
    change((files) => files.filter((f) => f.id !== file.id));
    // A file left behind is removed by the server after a day.
    if (file.key) void request(fileApi(org.slug, file.key), { method: 'DELETE' }).catch(Boolean);
  };
  return { files: value, add, addVoice, takeOff, problem: problem ?? error ?? null };
}

/** The buttons that add files and a voice note to the message, and what was added so far. */
export function AddFiles({ thread }: Readonly<{ thread: string }>) {
  const { files, add, addVoice, takeOff, problem } = useAdded(thread);
  const full = files.length >= MOST_FILES;
  return (
    <Stack spacing={1}>
      {files.map((f) => f.file?.voice && <VoiceNote key={f.id} file={f.file} />)}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'flex-start' }}>
        <PickedFiles
          label={t('Add files')} accept={ACCEPT} multiple size="small" disabled={full} files={files}
          onPick={(picked) => void add(picked)} onTakeOff={takeOff} problem={problem}
        />
        <VoiceButton disabled={full} onDone={(file, note) => void addVoice(file, note)} />
      </Stack>
    </Stack>
  );
}
