/** Files sent along with a question: pictures, PDF and Word files, tables and texts. They upload as soon as they are chosen; the assistant keeps them with the chat. */
import { errorMessage, uploadFile, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import { useRef, useState, type ChangeEvent } from 'react';

export type Sent = { id: string; name: string };
export const MOST_FILES = 4;
const TYPES = '.png,.jpg,.jpeg,.webp,.pdf,.docx,.csv,.xlsx,.xls,.txt';
const MAX_MB = 5;

type Props = Readonly<{ files: readonly Sent[]; onChange: (files: Sent[]) => void; problem: string | null; onProblem: (why: string | null) => void; disabled: boolean }>;

export function Attachments({ files, onChange, problem, onProblem, disabled }: Props) {
  const { org } = usePortal();
  const input = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const choose = async (e: ChangeEvent<HTMLInputElement>) => {
    const chosen = Array.from(e.target.files!);
    e.target.value = '';
    onProblem(null);
    if (files.length + chosen.length > MOST_FILES) {
      onProblem(`Attach at most ${MOST_FILES} files.`);
      return;
    }
    const large = chosen.find((f) => f.size > MAX_MB * 1024 * 1024);
    if (large) {
      onProblem(`${large.name} is larger than ${MAX_MB} MB.`);
      return;
    }
    setBusy(true);
    const added: Sent[] = [];
    for (const file of chosen) {
      try {
        const { id, name } = await uploadFile(org.slug, file, null);
        added.push({ id, name });
      } catch (err) {
        onProblem(`${file.name}: ${errorMessage(err)}`);
        break;
      }
    }
    setBusy(false);
    if (added.length > 0) onChange([...files, ...added]);
  };
  return (
    <Stack spacing={0.5} role="group" aria-label="Files">
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Button color="inherit" variant="outlined" disabled={disabled || busy || files.length >= MOST_FILES} aria-describedby="attach-help" onClick={() => input.current!.click()}>
          {busy ? 'Uploading…' : 'Attach files'}
        </Button>
        {files.map((f) => <Chip key={f.id} label={f.name} onDelete={() => onChange(files.filter((x) => x !== f))} sx={{ maxWidth: '100%' }} />)}
      </Stack>
      <Box
        component="input" ref={input} type="file" multiple accept={TYPES} tabIndex={-1} aria-hidden aria-label="Choose files" onChange={(e: ChangeEvent<HTMLInputElement>) => void choose(e)}
        sx={{ position: 'absolute', width: '1px', height: '1px', opacity: 0, overflow: 'hidden', pointerEvents: 'none' }}
      />
      <FormHelperText id="attach-help" error={problem !== null} role={problem ? 'alert' : undefined}>
        {problem ?? `Up to ${MOST_FILES} pictures (3 MB), PDF, Word, Excel, CSV or text files (${MAX_MB} MB). Passwords and keys in them are hidden from the AI.`}
      </FormHelperText>
    </Stack>
  );
}
