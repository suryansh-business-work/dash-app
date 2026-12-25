import Add from '@mui/icons-material/Add';
import DeleteOutline from '@mui/icons-material/DeleteOutlineOutlined';
import MailOutline from '@mui/icons-material/MailOutlined';
import LockReset from '@mui/icons-material/LockReset';
import PhonelinkErase from '@mui/icons-material/PhonelinkEraseOutlined';
import {
  Alert, Box, Button, Card, Checkbox, Chip, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, FormControlLabel, IconButton,
  InputAdornment, Skeleton, Stack, Table, TableBody, TableCell, TableContainer, TableHead, TableRow, TextField, Tooltip, Typography,
} from '@mui/material';
import Search from '@mui/icons-material/Search';
import { useMemo, useState, type FormEvent } from 'react';
import type { SuperAdminAccess, SuperAdminList, SuperAdminView } from '../../server/platform/superAdmins.ts';
import { api, ApiError, useApi } from '../api.ts';
import { useAuth } from '../auth.tsx';
import { ResetTwoFactorDialog } from '../components/account/ResetTwoFactorDialog.tsx';
import { Page } from '../components/Page.tsx';
import { formatDate, formatRelative } from '../dates.tsx';
import { FormDrawer } from '../components/FormDrawer.tsx';

const message = (error: unknown, fallback: string) => (error instanceof Error ? error.message : fallback);

/** Field errors come back as "field: message"; the rest is shown above the buttons. */
function splitError(error: unknown, fields: string[]): { field: string | null; text: string } {
  const text = message(error, 'Could not save');
  const match = /^(\w+): (.*)$/.exec(text);
  if (error instanceof ApiError && match && fields.includes(match[1] ?? '')) return { field: match[1] ?? null, text: match[2] ?? text };
  return { field: null, text };
}

function AddDialog({ mailConfigured, onClose, onDone }: Readonly<{ mailConfigured: boolean; onClose: () => void; onDone: (result: SuperAdminAccess) => void }>) {
  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [sendEmail, setSendEmail] = useState(mailConfigured);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ field: string | null; text: string } | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onDone(await api<SuperAdminAccess>('/platform/super-admins', { method: 'POST', body: { name, email, sendEmail } }));
    } catch (err) {
      setError(splitError(err, ['name', 'email']));
      setBusy(false);
    }
  };

  return (
    <FormDrawer
      title="Add a super-admin" onClose={onClose} onSubmit={(event) => void submit(event)} busy={busy} validate
      actions={<Button type="submit" variant="contained" disabled={busy}>Add super-admin</Button>}
    >
      <Stack spacing={2.5}>
        <Typography variant="body2" color="text.secondary">
          They get the same access as you: every organization, app, integration and request. Without an account they get one with a temporary password.
        </Typography>
        <TextField label="Name" value={name} onChange={(event) => setName(event.target.value)} required autoFocus
          error={error?.field === 'name'} helperText={error?.field === 'name' ? error.text : undefined} slotProps={{ htmlInput: { maxLength: 80 } }} />
        <TextField label="Email" type="email" value={email} onChange={(event) => setEmail(event.target.value)} required
          error={error?.field === 'email'} helperText={error?.field === 'email' ? error.text : undefined} slotProps={{ htmlInput: { maxLength: 254 } }} />
        <FormControlLabel control={<Checkbox checked={sendEmail} onChange={(event) => setSendEmail(event.target.checked)} />}
          label={mailConfigured ? 'Email them the login details' : 'Email them the login details (email is not set up on this server)'} />
        {error && !error.field && <Alert severity="error">{error.text}</Alert>}
      </Stack>
    </FormDrawer>
  );
}

/** What happened after adding or resending: emailed, or the temporary password to pass on (shown once). */
function ResultDialog({ result, onClose }: Readonly<{ result: SuperAdminAccess; onClose: () => void }>) {
  const accountText = { created: 'An account was created.', existing: 'They already had an account and keep their password.', reset: 'Their password was reset and their sessions ended.' }[result.account];
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="super-admin-result-title">
      <DialogTitle id="super-admin-result-title">{result.admin.name || result.admin.email}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={2.5}>
          <DialogContentText>{result.admin.email} is a super-admin. {accountText}</DialogContentText>
          {result.emailed && <Alert severity="success">The login details were emailed to {result.admin.email}.</Alert>}
          {result.emailError && <Alert severity="warning">{result.emailError}</Alert>}
          {result.password && (
            <Alert severity="info">
              Temporary password (shown only now):{' '}
              <Box component="code" sx={{ fontFamily: 'monospace', fontSize: 16, fontWeight: 700 }}>{result.password}</Box>
              <br />Ask them to change it after signing in: Profile → Password.
            </Alert>
          )}
        </Stack>
      </DialogContent>
      <DialogActions>
        {result.password && <Button onClick={() => void navigator.clipboard?.writeText(result.password ?? '')}>Copy password</Button>}
        <Button variant="contained" onClick={onClose}>Done</Button>
      </DialogActions>
    </Dialog>
  );
}

type Confirm = { kind: 'remove' | 'resend' | 'reset'; admin: SuperAdminView };

function ConfirmDialog({ confirm, onClose, onDone }: Readonly<{ confirm: Confirm; onClose: () => void; onDone: (result: SuperAdminAccess | null) => void }>) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const who = confirm.admin.name || confirm.admin.email;
  const text = {
    remove: { title: `Remove ${who}?`, body: `${confirm.admin.email} will no longer be a super-admin. Their account stays, with access only to organizations they belong to.`, action: 'Remove', color: 'error' as const },
    resend: { title: `Email ${who} again?`, body: `Sends the sign-in link to ${confirm.admin.email}. Their password does not change.`, action: 'Send email', color: 'primary' as const },
    reset: { title: `Reset ${who}'s password?`, body: `They get a new temporary password, by email when possible, and are signed out everywhere.`, action: 'Reset password', color: 'warning' as const },
  }[confirm.kind];

  const run = async () => {
    setBusy(true);
    setError(null);
    const path = `/platform/super-admins/${encodeURIComponent(confirm.admin.email)}`;
    try {
      if (confirm.kind === 'remove') {
        await api(path, { method: 'DELETE' });
        onDone(null);
      } else {
        onDone(await api<SuperAdminAccess>(`${path}/resend`, { method: 'POST', body: { resetPassword: confirm.kind === 'reset' } }));
      }
    } catch (err) {
      setError(message(err, 'Could not do that'));
      setBusy(false);
    }
  };

  return (
    <Dialog open onClose={() => !busy && onClose()} fullWidth maxWidth="xs" aria-labelledby="super-admin-confirm-title">
      <DialogTitle id="super-admin-confirm-title">{text.title}</DialogTitle>
      <DialogContent>
        <DialogContentText>{text.body}</DialogContentText>
        {error && <Alert severity="error" sx={{ mt: 2 }}>{error}</Alert>}
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose} disabled={busy}>Cancel</Button>
        <Button variant="contained" color={text.color} onClick={() => void run()} disabled={busy}>{text.action}</Button>
      </DialogActions>
    </Dialog>
  );
}

export function SuperAdminsPage() {
  const { data, error, reload } = useApi<SuperAdminList>('/platform/super-admins');
  const auth = useAuth();
  const me = auth.state.status === 'signedIn' ? auth.state.user.email.toLowerCase() : '';
  const [adding, setAdding] = useState(false);
  const [result, setResult] = useState<SuperAdminAccess | null>(null);
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [query, setQuery] = useState('');
  const [secondStep, setSecondStep] = useState<{ email: string; done: boolean } | null>(null);

  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (data?.admins ?? []).filter((a) => !q || a.email.includes(q) || a.name.toLowerCase().includes(q));
  }, [data, query]);

  if (error) return <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>;
  if (!data) return <Skeleton variant="rounded" height={360} />;

  const done = (next: SuperAdminAccess | null) => {
    setAdding(false);
    setConfirm(null);
    setResult(next);
    void reload();
  };

  return (
    <Page
      title="Super-admins" description="One role, one set of data: every super-admin sees and manages the same organizations, apps, integrations and requests."
      actions={<Button variant="contained" startIcon={<Add />} onClick={() => setAdding(true)}>Add super-admin</Button>}
    >
      {!data.enforced && (
        <Alert severity="info">This portal runs locally, so everyone on this machine is a super-admin. The list applies when it is served publicly.</Alert>
      )}

      <Card>
        <Box sx={{ p: 2, display: 'flex', gap: 2, alignItems: 'center', flexWrap: 'wrap' }}>
          <TextField placeholder="Search name or email" value={query} onChange={(event) => setQuery(event.target.value)}
            slotProps={{ input: { startAdornment: <InputAdornment position="start"><Search fontSize="small" /></InputAdornment> } }} sx={{ minWidth: 260 }} />
          <Typography variant="body2" color="text.secondary">{data.admins.length} super-admin{data.admins.length === 1 ? '' : 's'}</Typography>
        </Box>
        <TableContainer>
          <Table aria-label="Super-admins">
            <TableHead>
              <TableRow>
                <TableCell>Name</TableCell>
                <TableCell>Email</TableCell>
                <TableCell>Source</TableCell>
                <TableCell>Added</TableCell>
                <TableCell>Last sign-in</TableCell>
                <TableCell align="right">Actions</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {shown.length === 0 && (
                <TableRow><TableCell colSpan={6}><Typography variant="body2" color="text.secondary" sx={{ py: 2 }}>{query ? 'No super-admin matches.' : 'No super-admins yet.'}</Typography></TableCell></TableRow>
              )}
              {shown.map((admin) => {
                const self = admin.email === me;
                const fixed = admin.source === 'environment';
                return (
                  <TableRow key={admin.email} hover>
                    <TableCell>
                      {admin.name || '—'} {self && <Chip size="small" label="You" sx={{ ml: 1 }} />}
                    </TableCell>
                    <TableCell>{admin.email}</TableCell>
                    <TableCell>
                      {fixed
                        ? <Tooltip title="Set in PORTAL_ALLOWED_EMAILS on the server; change it there."><Chip size="small" label="Server config" /></Tooltip>
                        : <Chip size="small" color="primary" variant="outlined" label="Added here" />}
                      {!admin.hasAccount && <Chip size="small" color="warning" variant="outlined" label="No account yet" sx={{ ml: 1 }} />}
                    </TableCell>
                    <TableCell>
                      {admin.addedAt ? <Tooltip title={admin.addedBy ? `by ${admin.addedBy}` : ''}><span>{formatDate(admin.addedAt)}</span></Tooltip> : '—'}
                    </TableCell>
                    <TableCell>{admin.lastSignInAt ? formatRelative(admin.lastSignInAt) : 'Never'}</TableCell>
                    <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>
                      <Tooltip title={admin.hasAccount ? 'Email the sign-in details again' : 'Create their account and email the details'}>
                        <IconButton size="small" aria-label={`Email ${admin.email}`} onClick={() => setConfirm({ kind: 'resend', admin })}><MailOutline fontSize="small" /></IconButton>
                      </Tooltip>
                      <Tooltip title={self ? 'Change your own password in Profile' : 'Reset password'}>
                        <span>
                          <IconButton size="small" aria-label={`Reset the password of ${admin.email}`} disabled={self || !admin.hasAccount} onClick={() => setConfirm({ kind: 'reset', admin })}><LockReset fontSize="small" /></IconButton>
                        </span>
                      </Tooltip>
                      <Tooltip title={self ? 'Change your own under Profile, Security' : 'Reset two-step sign-in'}>
                        <span>
                          <IconButton size="small" aria-label={`Reset two-step sign-in of ${admin.email}`} disabled={self || !admin.hasAccount} onClick={() => setSecondStep({ email: admin.email, done: false })}><PhonelinkErase fontSize="small" /></IconButton>
                        </span>
                      </Tooltip>
                      <Tooltip title={fixed ? 'Set in the server configuration' : self ? 'You cannot remove yourself' : 'Remove super-admin'}>
                        <span>
                          <IconButton size="small" color="error" aria-label={`Remove ${admin.email}`} disabled={fixed || self} onClick={() => setConfirm({ kind: 'remove', admin })}><DeleteOutline fontSize="small" /></IconButton>
                        </span>
                      </Tooltip>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </TableContainer>
      </Card>

      {secondStep?.done && <Alert severity="success" role="status" onClose={() => setSecondStep(null)}>Two-step sign-in of {secondStep.email} was reset.</Alert>}
      {secondStep && !secondStep.done && <ResetTwoFactorDialog email={secondStep.email} path="/platform/accounts/reset-two-factor" onClose={() => setSecondStep(null)} onDone={() => setSecondStep({ ...secondStep, done: true })} />}
      {adding && <AddDialog mailConfigured={data.mailConfigured} onClose={() => setAdding(false)} onDone={done} />}
      {confirm && <ConfirmDialog confirm={confirm} onClose={() => setConfirm(null)} onDone={done} />}
      {result && <ResultDialog result={result} onClose={() => setResult(null)} />}
    </Page>
  );
}
