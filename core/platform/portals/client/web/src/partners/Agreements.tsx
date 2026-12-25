/** The agreements of the application form: each is read to its end, and one typed name signs them all. */
import { FormField, FormText, t, type FormFieldState } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Agreement, Signature } from './api.ts';

const words = { whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' } as const;

/** One text in a box. It counts as read when its end was in sight, or by the button after the last line, for whoever listens to it. */
function Reading({ one, field }: Readonly<{ one: Agreement; field: FormFieldState<string[]> }>) {
  const read = field.value.includes(one.hash);
  const done = () => field.onChange([...field.value, one.hash]);
  const look = (box: HTMLElement) => { if (!read && box.scrollHeight - box.scrollTop - box.clientHeight < 8) done(); };
  return (
    <Stack component="section" spacing={0.5}>
      <Typography variant="h3">{one.title}{one.version && ` (${one.version})`}</Typography>
      <Box role="region" aria-label={one.title} tabIndex={0} onScroll={(e) => look(e.currentTarget)} sx={{ maxHeight: 300, overflowY: 'auto', p: 2, border: 1, borderColor: 'divider', borderRadius: 1 }}>
        <Typography variant="body2" sx={words}>{one.text}</Typography>
        {!read && <Button variant="outlined" color="inherit" sx={{ mt: 2 }} onClick={(e) => { e.currentTarget.parentElement!.focus(); done(); }}>{t('I have read it to the end')}</Button>}
      </Box>
      {read && <Typography role="status" variant="body2" color="text.secondary">{t('Read to the end.')}</Typography>}
    </Stack>
  );
}

export function Agreements({ all }: Readonly<{ all: Agreement[] }>) {
  return (
    <FormField<string[]> name="agreement.hashes">
      {(field) => (
        <Stack spacing={2}>
          {all.map((a) => <Reading key={a.hash} one={a} field={field} />)}
          {field.error && <FormHelperText error role="alert">{field.error}</FormHelperText>}
          <FormText name="agreement.name" label={t('Your full name, as your signature')} autoComplete="name" required hint={t('By typing your name you sign what you read above. We keep the text, your name and the time.')} />
        </Stack>
      )}
    </FormField>
  );
}

/** What somebody signed, to read again. */
export const Signed = ({ all }: Readonly<{ all: Signature[] }>) => all.map((s) => (
  <Box component="details" key={s.hash} sx={{ '& summary': { minHeight: 44, py: 1.25, cursor: 'pointer', fontWeight: 600 } }}>
    <summary>{t('Read what you signed: {{title}}', { title: s.title })}</summary>
    <Typography variant="body2" sx={words}>{s.text}</Typography>
  </Box>
));
