/**
 * Files on the pages without sign-in. The browser sends a file in pieces and gets a key for it; the form, or the chat
 * message, then names the key. The server reads the file's type from its bytes, so what is checked here only saves a
 * wait.
 */
import { ApiError, downloadBlob, errorMessage, PickedFiles, request, useFormField, useFormScope } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import { useRef, useState } from 'react';

/** A picked file; its key is there once it arrived. */
export type VisitorFile = { id: number; name: string; key?: string };
export type Purpose = 'problem' | 'sos' | 'chat';

const PICTURES = 'image/png,image/jpeg,image/gif,image/webp';
const ACCEPT: Record<Purpose, string> = { problem: PICTURES, sos: PICTURES, chat: `${PICTURES},.pdf,.doc,.docx,.xls,.xlsx,.ppt,.pptx` };
const TAP = { minHeight: 44 };

/** Sends `file`; its key. */
export async function sendFile(base: string, purpose: Purpose, file: File): Promise<string> {
  const { upload, partBytes } = await request<{ upload: string; partBytes: number }>(`${base}/files`, { method: 'POST', body: { for: purpose, name: file.name, size: file.size } });
  for (let at = 0, n = 0; at < file.size; at += partBytes, n += 1) {
    const sent = await fetch(`${base}/files/${upload}/${n}`, {
      method: 'POST', headers: { 'content-type': 'application/octet-stream', 'x-portal-request': '1' }, credentials: 'same-origin', body: file.slice(at, at + partBytes),
    });
    if (!sent.ok) throw new Error('The file could not be sent. Try again.');
  }
  await request(`${base}/files/${upload}/done`, { method: 'POST' });
  return upload;
}

const reason = (failure: unknown) => (failure instanceof ApiError && failure.fields.file) || errorMessage(failure);

/** The keys a form sends. */
export const keysOf = (files: VisitorFile[]): string[] => files.flatMap((f) => f.key ?? []);

/** The files of a form (its field `files`), sent as soon as they are picked. */
export function FormFiles({ base, purpose, label, hint, most, maxMb, disabled }: Readonly<{
  base: string;
  purpose: Purpose;
  label: string;
  hint?: string;
  most: number;
  maxMb: number;
  disabled?: boolean;
}>) {
  const { value, error } = useFormField<VisitorFile[]>('files');
  const form = useFormScope();
  const [problem, setProblem] = useState<string | null>(null);
  const count = useRef(0);
  // Files arrive while others are picked or taken off: always start from what the form holds now.
  const change = (by: (files: VisitorFile[]) => VisitorFile[]) => {
    form.setValue('files', by(form.getValues('files') as VisitorFile[]), { shouldDirty: true });
    form.clearErrors('files');
  };
  const add = async (picked: File[]) => {
    setProblem(null);
    const room = most - value.length;
    if (picked.length > room) setProblem(`Add at most ${most} ${most === 1 ? 'file' : 'files'}.`);
    for (const file of picked.slice(0, room)) {
      if (file.size > maxMb * 1024 * 1024) {
        setProblem(`${file.name} is too big: use a file of at most ${maxMb} MB.`);
        continue;
      }
      count.current += 1;
      const id = count.current;
      change((files) => [...files, { id, name: file.name }]);
      try {
        const key = await sendFile(base, purpose, file);
        change((files) => files.map((f) => (f.id === id ? { ...f, key } : f)));
      } catch (failure) {
        change((files) => files.filter((f) => f.id !== id));
        setProblem(`${file.name}: ${reason(failure)}`);
      }
    }
  };
  const wrong = problem ?? error;
  return (
    <PickedFiles
      label={label} accept={ACCEPT[purpose]} multiple={most > 1} size="small" disabled={disabled || value.length >= most} locked={disabled}
      files={value} onPick={(picked) => void add(picked)} onTakeOff={(f) => { setProblem(null); change((files) => files.filter((x) => x.id !== f.id)); }}
      hint={hint} problem={wrong}
    />
  );
}

/** A file of a message, as the server tells a visitor about it. */
export type ChatFile = { id: string; name: string | null; mime: string | null; size: number | null };

const asData = (blob: Blob) => new Promise<string>((done) => {
  const reader = new FileReader();
  reader.onload = () => done(String(reader.result));
  reader.readAsDataURL(blob);
});

/** A file of the visitor's own chat. The chat's key opens it and must not be in an address, so it is asked for with a button. */
export function ChatFileButton({ file, open }: Readonly<{ file: ChatFile; open: (id: string) => Promise<Response> }>) {
  const [picture, setPicture] = useState<string | null>(null);
  const [problem, setProblem] = useState(false);
  const name = file.name || 'File';
  const show = async () => {
    setProblem(false);
    try {
      const answer = await open(file.id);
      if (!answer.ok) throw new Error(name);
      const blob = await answer.blob();
      if (file.mime?.startsWith('image/')) setPicture(await asData(blob));
      else downloadBlob(blob, name);
    } catch {
      setProblem(true);
    }
  };
  if (picture) return <Box component="img" src={picture} alt={name} sx={{ display: 'block', maxWidth: 1, maxHeight: 320, borderRadius: 1, mt: 0.5 }} />;
  return (
    <Box>
      <Button size="small" color="inherit" onClick={() => void show()} sx={{ ...TAP, textTransform: 'none', overflowWrap: 'anywhere' }}>{name}</Button>
      {problem && <Alert severity="error">This file could not be opened.</Alert>}
    </Box>
  );
}
