/** Pieces the application page and the partner's own side share. */
import { ColorModeProvider, ConfirmProvider, errorMessage, Form, formatDateTime, FormSubmit, FormText, msg, StatusChip, t, ToastHost, useFormField, useSchemaForm, type AnyForm, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useId, useState, type ReactNode } from 'react';
import type { Line, SentFile } from './api.ts';
import { replySchema } from './schemas.ts';

/** A page without the portal around it, in the theme the visitor's system prefers. */
export function Frame({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <ColorModeProvider>
      <Box component="main" sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 6 }, px: 2, '& .MuiButton-root': { minHeight: 44 } }}>
        <ConfirmProvider><Stack spacing={2} sx={{ maxWidth: 840, mx: 'auto' }}>{children}</Stack></ConfirmProvider>
      </Box>
      <ToastHost />
    </ColorModeProvider>
  );
}

export function Head({ org, logo, title, intro }: Readonly<{ org: string; logo: string | null; title: string; intro?: string }>) {
  return (
    <Box>
      {logo && <Box component="img" src={logo} alt="" sx={{ maxHeight: 48, maxWidth: 200, mb: 1 }} />}
      <Typography variant="subtitle1" component="p">{org}</Typography>
      <Typography variant="h1" sx={{ overflowWrap: 'anywhere' }}>{title}</Typography>
      {intro && <Typography variant="body2" color="text.secondary" sx={{ mt: 0.5, whiteSpace: 'pre-wrap' }}>{intro}</Typography>}
    </Box>
  );
}

/** How long to wait for another portal's answer before asking again. */
const SOON = 2000;

/** Loads again after a moment while something `waits` for an answer; `seen` is what was loaded last. */
export function useAnswer(waits: boolean, seen: unknown, reload: () => void) {
  useEffect(() => {
    const timer = waits ? setTimeout(reload, SOON) : undefined;
    return () => clearTimeout(timer);
  }, [waits, seen, reload]);
}

const STATES: Record<string, [string, Tone]> = {
  open: [msg('Sent'), 'info'],
  'in-review': [msg('Being checked'), 'info'],
  waiting: [msg('Waiting for your answer'), 'warn'],
  approved: [msg('Approved'), 'good'],
  declined: [msg('Declined'), 'bad'],
  closed: [msg('Answered'), 'good'],
  withdrawn: [msg('Taken back'), 'neutral'],
  missing: [msg('Not sent yet'), 'warn'],
};
export function State({ of }: Readonly<{ of: string }>) {
  const [label, tone] = STATES[of] ?? [of, 'neutral' as Tone];
  return <StatusChip label={t(label)} tone={tone} />;
}

/** A field people never see: only a robot fills it in. */
export const RobotTrap = ({ form }: Readonly<{ form: AnyForm }>) => (
  <Box aria-hidden sx={{ position: 'absolute', left: -9999 }}><input {...form.register('website')} tabIndex={-1} autoComplete="off" /></Box>
);

export type Sending = { send: (file: File) => Promise<SentFile>; maxMb: number; maxFiles: number };

/** Files, sent as soon as they are chosen. */
export function FormFiles({ name, label, hint, send, maxMb, maxFiles }: Readonly<{ name: string; label: string; hint?: string } & Sending>) {
  const { value, onChange, error, inputRef } = useFormField<SentFile[]>(name);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const help = useId();
  const add = async (chosen: File[]) => {
    setProblem('');
    if (value.length + chosen.length > maxFiles) return setProblem(t('Add at most {{n}} files.', { n: String(maxFiles) }));
    if (chosen.some((f) => f.size > maxMb * 1024 * 1024 || f.size === 0)) return setProblem(t('Use a file of at most {{n}} MB that is not empty.', { n: String(maxMb) }));
    setBusy(true);
    let all = value;
    try {
      for (const file of chosen) onChange(all = [...all, await send(file)]);
    } catch (failed) {
      setProblem(errorMessage(failed));
    } finally {
      setBusy(false);
    }
  };
  const wrong = problem || error;
  return (
    <Box>
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, alignItems: 'center' }}>
        <Button component="label" variant="outlined" color="inherit" disabled={busy} sx={{ '&:focus-within': { outline: '2px solid', outlineOffset: 2 } }}>
          {busy ? t('Sending the file…') : label}
          <Box
            component="input" type="file" multiple ref={inputRef} aria-describedby={help} aria-invalid={Boolean(wrong)} disabled={busy}
            onChange={(e: React.ChangeEvent<HTMLInputElement>) => { void add([...e.target.files!]); e.target.value = ''; }}
            sx={{ position: 'absolute', width: 1, height: 1, opacity: 0, cursor: 'pointer' }}
          />
        </Button>
        {value.map((f) => (
          <Button key={f.id} color="inherit" onClick={() => onChange(value.filter((x) => x.id !== f.id))} aria-label={t('Remove {{name}}', { name: f.name })} sx={{ overflowWrap: 'anywhere' }}>{f.name} ×</Button>
        ))}
      </Stack>
      <FormHelperText id={help} error={Boolean(wrong)} role={wrong ? 'alert' : undefined}>{wrong || hint || t('Up to {{files}} files of {{mb}} MB', { files: String(maxFiles), mb: String(maxMb) })}</FormHelperText>
    </Box>
  );
}

/** What was said, oldest first; the team's lines carry the organization's name. */
export function Thread({ lines, org }: Readonly<{ lines: Line[]; org: string }>) {
  return (
    <Stack component="ol" aria-label={t('Messages')} spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {lines.map((l) => (
        <Box component="li" key={l.at + l.from} sx={{ p: 1.5, borderRadius: 1, border: 1, borderColor: 'divider', ml: l.from === 'team' ? 0 : { sm: 4 } }}>
          <Typography variant="caption" color="text.secondary">{l.from === 'team' ? org : l.by} · {formatDateTime(l.at)}</Typography>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{l.text}</Typography>
        </Box>
      ))}
    </Stack>
  );
}

export function ReplyForm({ onSend, files }: Readonly<{ onSend: (said: { text: string; files: string[] }) => Promise<unknown>; files: Sending }>) {
  const form = useSchemaForm(replySchema, {
    defaultValues: { text: '', files: [] as SentFile[] },
    onSubmit: async (said) => {
      await onSend({ text: said.text, files: said.files.map((f) => f.id) });
      form.reset();
    },
  });
  return (
    <Form form={form} label={t('Write a message')}>
      <FormText name="text" label={t('Your message')} required multiline minRows={3} />
      <FormFiles name="files" label={t('Add files')} {...files} />
      <FormSubmit busyLabel={t('Sending…')} sx={{ alignSelf: 'flex-start' }}>{t('Send')}</FormSubmit>
    </Form>
  );
}
