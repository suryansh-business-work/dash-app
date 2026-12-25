/** Pieces several pages of the booking page use. */
import { errorMessage, Form, FormSubmit, FormText, msg, request, rules, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { useVisit, withKey, type Place, type Policy } from './page.ts';

/** Text written by the business, with its line breaks. */
export const Words = ({ children }: Readonly<{ children: string }>) => (children ? <Typography sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{children}</Typography> : null);

/** The title of a page, also of the browser's tab. */
export function Title({ children, sub }: Readonly<{ children: string; sub?: ReactNode }>) {
  const { facts } = useVisit();
  useEffect(() => { document.title = `${children} · ${facts.name}`; }, [children, facts.name]);
  return (
    <div>
      <Typography variant="h1" sx={{ fontSize: { xs: '1.5rem', sm: '1.875rem' }, overflowWrap: 'anywhere' }}>{children}</Typography>
      {sub && <Typography color="text.secondary" sx={{ mt: 0.5 }}>{sub}</Typography>}
    </div>
  );
}

/** A block of a page with its heading. */
export const Block = ({ title, children }: Readonly<{ title: string; children: ReactNode }>) => (
  <Box component="section" aria-label={title} sx={{ bgcolor: 'background.paper', border: 1, borderColor: 'divider', borderRadius: 'var(--corner)', p: { xs: 2, sm: 3 } }}>
    <Typography variant="h2" sx={{ fontSize: '1.125rem', mb: 2 }}>{title}</Typography>
    <Stack spacing={2}>{children}</Stack>
  </Box>
);

export type Fact = string | false | null | undefined;
/** What can be said about something, in one line. */
export const FactLine = ({ of }: Readonly<{ of: Fact[] }>) => <Typography variant="body2" color="text.secondary">{of.filter(Boolean).join(' · ')}</Typography>;

export const PlaceText = ({ place, full = false }: Readonly<{ place: Place; full?: boolean }>) => (
  <div>
    <Typography sx={{ fontWeight: 600 }}>{place.name}</Typography>
    <Typography variant="body2" color="text.secondary">{[place.address, place.city].filter(Boolean).join(', ')}</Typography>
    {place.phone && <Typography variant="body2"><Link href={`tel:${place.phone}`}>{place.phone}</Link></Typography>}
    {place.facilities.length > 0 && <Typography variant="body2">There is: {place.facilities.join(', ')}</Typography>}
    {full && <Words>{place.directions}</Words>}
    {place.map && <Link variant="body2" href={place.map} target="_blank" rel="noopener noreferrer">Show on a map</Link>}
  </div>
);

export const Rules = ({ policy }: Readonly<{ policy: Policy }>) => (
  <div>
    <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{policy.lines.map((line) => <li key={line}><Typography variant="body2">{line}</Typography></li>)}</Box>
    <Words>{policy.text}</Words>
  </div>
);

/**
 * Text that has to be read to its end, in a box that scrolls when it is long. The box can be scrolled with the keys; the button after the last line
 * does the same for whoever listens to it.
 */
export function ReadAll({ label, read, onRead, children }: Readonly<{ label: string; read: boolean; onRead: () => void; children: ReactNode }>) {
  const look = (box: HTMLElement) => { if (!read && box.scrollTop + box.clientHeight >= box.scrollHeight - 8) onRead(); };
  // Short text is in sight at once.
  const start = useCallback((box: HTMLElement | null) => { if (box) look(box); }, []);
  return (
    <Box
      ref={start} role="region" aria-label={label} tabIndex={0} onScroll={(e) => look(e.currentTarget)}
      sx={{ position: 'relative', maxHeight: 280, overflowY: 'auto', p: 2, border: 1, borderColor: 'divider', borderRadius: 'var(--corner)' }}
    >
      {children}
      {!read && <Button color="inherit" variant="outlined" sx={{ mt: 2, minHeight: 44 }} onClick={(e) => { e.currentTarget.parentElement!.focus(); onRead(); }}>I have read it to the end</Button>}
    </Box>
  );
}

/** A field no person sees. Who fills it in is a robot. */
export const Trap = () => (
  <Box aria-hidden sx={{ position: 'absolute', left: -9999, width: 1, height: 1, overflow: 'hidden' }}>
    <FormText name="website2" label="Leave this empty" autoComplete="off" slotProps={{ htmlInput: { tabIndex: -1 } }} />
  </Box>
);

export const Note = ({ text }: Readonly<{ text: string }>) => <Alert severity="info">{text}</Alert>;

function Code({ email, ticket, again, other }: Readonly<{ email: string; ticket: string; again: () => Promise<void>; other: () => void }>) {
  const { api, show } = useVisit();
  const [said, setSaid] = useState('');
  const form = useSchemaForm(y.object({ code: y.string().trim().required('Enter the code from the email.').matches(/^[0-9 ]{6,9}$/, msg('The code has 6 digits.')) }), {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => show({ email, ...await request<{ proof: string }>(`${api}/verify`, { method: 'POST', body: { ticket, code } }) }),
  });
  return (
    <Form form={form} label="Your code">
      <Typography>We sent a code to <strong>{email}</strong>. It can take a minute.</Typography>
      <FormText name="code" label="Code" required autoComplete="one-time-code" autoFocus slotProps={{ htmlInput: { inputMode: 'numeric' } }} sx={{ maxWidth: 240 }} />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <FormSubmit busyLabel="Checking…">Confirm</FormSubmit>
        <Button color="inherit" onClick={() => void again().then(() => setSaid('A new code is on its way.'), (error: unknown) => setSaid(errorMessage(error)))}>Send a new code</Button>
        <Button color="inherit" onClick={other}>Use another address</Button>
      </Stack>
      <div role="status">{said}</div>
    </Form>
  );
}

/** The link to an online visit. Opening it near the time also says that this person is there. */
export function JoinLink({ href, path, secret }: Readonly<{ href: string; path: 'my/join' | 'invite/join'; secret: string }>) {
  const { api } = useVisit();
  // The visit opens all the same when nobody could be told.
  const here = () => void withKey(`${api}/${path}`, secret, {}).catch(() => undefined);
  return <Link href={href} target="_blank" rel="noopener noreferrer" onClick={here}>{href}</Link>;
}

/** Asks for an email address and the code sent to it; then shows what it was needed for. */
export function WithEmail({ why, children }: Readonly<{ why: string; children: (shown: { email: string; proof: string }) => ReactNode }>) {
  const { api, shown } = useVisit();
  const [sent, setSent] = useState<{ email: string; ticket: string } | null>(null);
  const ask = async (email: string, website2: string) => setSent({ email, ...await request<{ ticket: string }>(`${api}/code`, { method: 'POST', body: { email, website2 } }) });
  const form = useSchemaForm(y.object({ email: rules.email().required('Enter your email address.'), website2: y.string().default('') }), {
    defaultValues: { email: '', website2: '' }, onSubmit: ({ email, website2 }) => ask(email, website2),
  });
  if (shown) return <>{children(shown)}</>;
  if (sent) return <Code key={sent.ticket} email={sent.email} ticket={sent.ticket} again={() => ask(sent.email, '')} other={() => setSent(null)} />;
  return (
    <Form form={form} label="Your email address">
      <Typography>{why}</Typography>
      <FormText name="email" label="Email" required type="email" autoComplete="email" sx={{ maxWidth: 420 }} />
      <Trap />
      <div><FormSubmit busyLabel="Sending…">Send me a code</FormSubmit></div>
    </Form>
  );
}
