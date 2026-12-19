/** Pieces the pages without sign-in share: one line of a conversation, the stars of a rating and a box for robots. */
import { Form, formatDateTime, FormField, FormText, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControl from '@mui/material/FormControl';
import FormHelperText from '@mui/material/FormHelperText';
import Rating, { type RatingProps } from '@mui/material/Rating';
import Stack from '@mui/material/Stack';
import type { TextFieldProps } from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { Words } from './common.tsx';
import { ChatFileButton, type ChatFile } from './files.tsx';
import { feedbackSchema } from './schemas.ts';

/** A message as the server gives it to a customer: the team by name, never by address. */
export type Said = { id: string; who: 'you' | 'team' | 'ai' | 'notice'; name: string | null; body: string | null; html?: string | null; files: number; attached?: ChatFile[]; at: string };

const nameOf = (said: Said) => (said.who === 'you' ? 'You' : said.who === 'ai' ? `${said.name} (AI)` : said.name);

export function Bubble({ said, read = false, open }: Readonly<{ said: Said; read?: boolean; open?: (file: string) => Promise<Response> }>) {
  if (said.who === 'notice') return <Typography variant="caption" color="text.secondary" sx={{ alignSelf: 'center', textAlign: 'center' }}>{said.body}</Typography>;
  const mine = said.who === 'you';
  return (
    <Box sx={{ alignSelf: mine ? 'flex-end' : 'flex-start', maxWidth: '85%', bgcolor: mine ? 'action.selected' : 'background.paper', border: 1, borderColor: 'divider', borderRadius: 1, px: 1.5, py: 1 }}>
      <Typography variant="caption" color="text.secondary" component="div">{nameOf(said)} · {formatDateTime(said.at)}{read ? ' · Read' : ''}</Typography>
      {said.body && <Words body={said.body} html={said.html} />}
      {open && said.attached ? said.attached.map((f) => <ChatFileButton key={f.id} file={f} open={open} />) : said.files > 0 && <Typography variant="caption" color="text.secondary" component="div">{said.files === 1 ? '1 file' : `${said.files} files`} added</Typography>}
    </Box>
  );
}

export const stars = (n: number) => `${n} ${n === 1 ? 'star' : 'stars'}`;

const ratingSchema = feedbackSchema('Pick 1 to 5 stars.');
const unrated: { rating: number | null; comment: string } = { rating: null, comment: '' };

/** The form of a rating: 1 to 5 stars and a comment, once. */
export const useRating = (onSubmit: (rating: number, comment: string) => unknown) =>
  useSchemaForm(ratingSchema, { defaultValues: unrated, onSubmit: ({ rating, comment }) => onSubmit(rating, comment) });

export const Stars = ({ size }: Pick<RatingProps, 'size'>) => (
  <FormField<number | null> name="rating">
    {({ value, onChange, error }) => (
      <FormControl error={Boolean(error)}>
        <Rating name="rating" size={size} value={value} onChange={(_, picked) => onChange(picked)} getLabelText={stars} />
        {error && <FormHelperText sx={{ mx: 0 }}>{error}</FormHelperText>}
      </FormControl>
    )}
  </FormField>
);

export const RatingComment = (props: Pick<TextFieldProps, 'size' | 'minRows'>) => (
  <FormText name="comment" label="Anything to add? (optional)" multiline slotProps={{ htmlInput: { maxLength: 1000 } }} {...props} />
);

/** The stars under a finished conversation; the comment comes with them. */
export function RateBox({ busy, onSend }: Readonly<{ busy: boolean; onSend: (rating: number, comment: string) => unknown }>) {
  const form = useRating(onSend);
  return (
    <Stack spacing={1} role="group" aria-label="How did we do?">
      <Typography variant="subtitle2">How did we do?</Typography>
      <Form form={form} spacing={1}>
        <Stars />
        {form.watch('rating') !== null && (
          <>
            <RatingComment size="small" minRows={2} />
            <Box><Button type="submit" size="small" disabled={busy || form.busy}>Send rating</Button></Box>
          </>
        )}
      </Form>
    </Stack>
  );
}

/** People never see this box; a program that fills every box gives itself away. */
export const Trap = () => (
  <FormField<string> name="website">
    {({ value, onChange }) => (
      <Box aria-hidden sx={{ position: 'absolute', left: -9999, width: 1, height: 1, overflow: 'hidden' }}>
        <label>Website<input name="website" tabIndex={-1} autoComplete="off" value={value} onChange={(e) => onChange(e.target.value)} /></label>
      </Box>
    )}
  </FormField>
);
