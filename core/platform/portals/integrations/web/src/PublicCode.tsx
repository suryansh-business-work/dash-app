/**
 * The public page where a person types the code they were sent (`/s/<token>`, no sign-in). The code goes to this
 * portal only, which checks it; the portal that asked hears whether it was right.
 */
import { ColorModeProvider, errorMessage, Form, FormSubmit, FormText, request, rules, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Avatar from '@mui/material/Avatar';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';

export type CodePage = {
  state: 'new' | 'open' | 'verified' | 'failed' | 'expired';
  /** The number or address it went to, in part. */
  to: string;
  channel: string;
  purpose: string;
  /** Digits of the code; null when the provider decides. */
  length: number | null;
  seconds: number;
  wait: number;
  triesLeft: number;
  sendsLeft: number;
  /** The ways another code can go, where the provider lets one choose. */
  ways: string[];
  back: string | null;
};
type Answer = { kind: string; org: { name: string; logo: string | null }; page: CodePage };

export const INVALID = 'This page is no longer there. Ask for a new code where you came from.';
const WAYS: Record<string, string> = { sms: 'by SMS', whatsapp: 'on WhatsApp', email: 'by email', voice: 'by a phone call' };
const ENDS: Record<string, { severity: 'success' | 'error' | 'warning'; title: string; text: string }> = {
  verified: { severity: 'success', title: 'That is right', text: 'You are confirmed.' },
  failed: { severity: 'error', title: 'Too many wrong codes', text: 'This code no longer works. Ask for a new one where you came from.' },
  expired: { severity: 'warning', title: 'This code has run out', text: 'Ask for a new one where you came from.' },
};

/** The token of a `/s/<token>` path, or null. */
export function codeToken(pathname: string): string | null {
  const m = /^\/s\/([A-Za-z0-9_-]+)\/?$/.exec(pathname);
  return m ? m[1]! : null;
}

/** "4:05". */
export const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;

export const codeSchema = (length: number | null) => y.object({
  code: y.string().transform((v: string) => v.replace(/[\s-]/g, '')).default('').required('Type the code').test('code', length ? `The code has ${length} digits` : 'Type the digits of the code', (v) => (length ? new RegExp(`^\\d{${length}}$`) : /^\d{4,9}$/).test(v)),
});

function Typing({ path, page, sent, onChange }: Readonly<{ path: string; page: CodePage; sent: boolean; onChange: (page: CodePage, sent: boolean) => void }>) {
  const [passed, setPassed] = useState(0);
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    const from = Date.now();
    const timer = setInterval(() => setPassed(Math.floor((Date.now() - from) / 1000)), 1000);
    return () => clearInterval(timer);
  }, []);
  const form = useSchemaForm(codeSchema(page.length), {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => {
      setProblem(null);
      onChange(await request<CodePage>(path, { method: 'POST', body: { code } }), false);
    },
  });
  const left = Math.max(0, page.seconds - passed);
  const wait = Math.max(0, page.wait - passed);
  const again = async (by: string) => {
    setSending(true);
    setProblem(null);
    try {
      onChange(await request<CodePage>(path, { method: 'POST', body: { again: true, by } }), true);
    } catch (e) {
      setProblem(errorMessage(e));
      setSending(false);
    }
  };
  // Where the provider lets one choose, each way is a button; else the code comes the way the first one did.
  const ways = page.ways.length > 0 ? page.ways : [''];
  return (
    <>
      {sent && <Alert severity="success" role="status">A new code is on its way.</Alert>}
      <Typography>We sent a code to <b>{page.to}</b> {WAYS[page.channel] ?? ''}. Type it here{left > 0 && <> within <Box component="span" sx={{ fontVariantNumeric: 'tabular-nums' }}>{clock(left)}</Box></>}.</Typography>
      <Form form={form} label="Type the code">
        <FormText
          name="code" label="Code" autoComplete="one-time-code" autoFocus required
          slotProps={{ htmlInput: { inputMode: 'numeric', maxLength: 16, style: { fontSize: 24, letterSpacing: 6 } } }}
        />
        <FormSubmit color="primary" busyLabel="Checking…" sx={{ minHeight: 44 }}>Confirm</FormSubmit>
      </Form>
      {problem && <Alert severity="error">{problem}</Alert>}
      {page.sendsLeft > 0 ? (
        <Box>
          <Typography variant="body2" color="text.secondary">
            {wait > 0 ? `Nothing came? You can ask for another code in ${clock(wait)}.` : 'Nothing came? Ask for another code. The one before stops working.'}
          </Typography>
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, mt: 1 }}>
            {ways.map((by) => (
              <Button key={by} variant="outlined" disabled={wait > 0 || sending} onClick={() => void again(by)} sx={{ minHeight: 44 }}>Send another code {WAYS[by] ?? ''}</Button>
            ))}
          </Stack>
        </Box>
      ) : (
        <Typography variant="body2" color="text.secondary">No further code can be sent here. If this one does not come, ask for a new one where you came from.</Typography>
      )}
    </>
  );
}

export function PublicCodePage({ token }: Readonly<{ token: string }>) {
  const path = `/api/t/${encodeURIComponent(token)}`;
  const [org, setOrg] = useState<Answer['org'] | null>(null);
  // A new answer starts its clocks again, so it has a number.
  const [shown, setShown] = useState<{ page: CodePage; n: number; sent: boolean } | null>(null);
  const [invalid, setInvalid] = useState(false);

  useEffect(() => {
    let live = true;
    request<Answer>(path).then(
      (d) => { if (live) { setOrg(d.org); setShown({ page: d.page, n: 0, sent: false }); } },
      () => { if (live) setInvalid(true); },
    );
    return () => { live = false; };
  }, [path]);

  const end = shown && ENDS[shown.page.state];
  return (
    <Box sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 6 }, px: 2 }}>
      <Paper variant="outlined" sx={{ maxWidth: 480, mx: 'auto', p: { xs: 2, sm: 4 } }} component="main">
        {!shown && !invalid && <Stack sx={{ alignItems: 'center', py: 6 }}><CircularProgress aria-label="Loading the page" /></Stack>}
        {invalid && <Alert severity="error">{INVALID}</Alert>}
        {shown && org && (
          <Stack spacing={2}>
            <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
              {org.logo ? <Avatar src={org.logo} alt={org.name} variant="rounded" /> : <Avatar variant="rounded">{org.name.slice(0, 1).toUpperCase()}</Avatar>}
              <Typography variant="subtitle1" component="p">{org.name}</Typography>
            </Stack>
            <Typography variant="h5" component="h1">{shown.page.purpose || 'Confirm it is you'}</Typography>
            {end ? (
              <Alert severity={end.severity} role="status"><b>{end.title}.</b> {end.text}</Alert>
            ) : (
              <Typing key={shown.n} path={path} page={shown.page} sent={shown.sent} onChange={(page, sent) => setShown({ page, n: shown.n + 1, sent })} />
            )}
            {shown.page.back && <Button href={shown.page.back} variant={end ? 'contained' : 'text'} sx={{ minHeight: 44, alignSelf: 'flex-start' }}>{end?.severity === 'success' ? 'Go on' : 'Go back'}</Button>}
          </Stack>
        )}
      </Paper>
    </Box>
  );
}

/** The page with the dashapp theme (light or dark, as the visitor's system prefers). */
export function PublicCode({ token }: Readonly<{ token: string }>) {
  return (
    <ColorModeProvider>
      <PublicCodePage token={token} />
    </ColorModeProvider>
  );
}
