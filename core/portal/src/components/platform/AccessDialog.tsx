import { Alert, Button, Checkbox, Dialog, DialogActions, DialogContent, DialogTitle, FormControlLabel, MenuItem, Stack, TextField, Typography } from '@mui/material';
import { useState, type FormEvent } from 'react';
import { api, ApiError } from '../../api.ts';
import { AccessResultView } from './AccessResultView.tsx';
import type { AccessResult, Member } from './shared.tsx';
import { FormDrawer } from '../FormDrawer.tsx';

type Props = Readonly<{ slug: string; orgName: string; member: Member | null; onClose: () => void; onDone: () => void }>;

/**
 * Gives a person owner or admin access: they get an account with a temporary password (or keep theirs), and the
 * login details by email. For an existing member it sends the details again, with a new password when asked.
 */
export function AccessDialog({ slug, orgName, member, onClose, onDone }: Props) {
  const [name, setName] = useState('');
  const [email, setEmail] = useState(member?.email ?? '');
  const [role, setRole] = useState<'owner' | 'admin'>(member?.role === 'admin' ? 'admin' : 'owner');
  const [sendEmail, setSendEmail] = useState(true);
  const [resetPassword, setResetPassword] = useState(member !== null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<AccessResult | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setErrors({});
    setFormError(null);
    try {
      setResult(await api<AccessResult>(`/platform/orgs/${slug}/access`, { method: 'POST', body: { name: name || email.split('@')[0], email, role, sendEmail, resetPassword } }));
    } catch (error) {
      if (error instanceof ApiError && Object.keys(error.fields).length > 0) setErrors(error.fields);
      else setFormError(error instanceof Error ? error.message : 'Could not give access');
    } finally {
      setBusy(false);
    }
  };

  if (result) {
    return (
      <Dialog open onClose={onDone} fullWidth maxWidth="sm" aria-labelledby="access-title">
        <DialogTitle id="access-title">Access for {result.email}</DialogTitle>
        <DialogContent><AccessResultView result={result} /></DialogContent>
        <DialogActions><Button variant="contained" onClick={onDone}>Done</Button></DialogActions>
      </Dialog>
    );
  }

  return (
    <FormDrawer
      title={member ? `Send login details to ${member.email}` : `Give admin access to ${orgName}`} onClose={onClose} onSubmit={(event) => void submit(event)} busy={busy}
      changed={name !== '' || email !== (member?.email ?? '')}
      actions={<Button type="submit" variant="contained" disabled={busy || !email.trim()}>{busy ? 'Giving access…' : member ? 'Send' : 'Give access'}</Button>}
    >
      <Stack spacing={1.5} sx={{ pt: 0.5 }}>
        <Typography variant="body2" color="text.secondary">
          They can open every portal of {orgName} and the DashApp app. Someone new gets an account with a temporary password.
        </Typography>
        {formError && <Alert severity="error">{formError}</Alert>}
        {!member && (
          <TextField label="Name" autoFocus value={name} error={!!errors.name} helperText={errors.name ?? 'Shown in the email and on their account.'} onChange={(e) => setName(e.target.value)} />
        )}
        <TextField
          label="Email" type="email" required value={email} disabled={member !== null} error={!!errors.email} helperText={errors.email}
          onChange={(e) => setEmail(e.target.value)} slotProps={{ htmlInput: { autoComplete: 'off', spellCheck: false } }}
        />
        <TextField select label="Role" value={role} onChange={(e) => setRole(e.target.value as 'owner' | 'admin')}>
          <MenuItem value="owner">Owner</MenuItem>
          <MenuItem value="admin">Admin</MenuItem>
        </TextField>
        <FormControlLabel control={<Checkbox checked={sendEmail} onChange={(_, v) => setSendEmail(v)} />} label="Email the login details" />
        <FormControlLabel control={<Checkbox checked={resetPassword} onChange={(_, v) => setResetPassword(v)} />} label="Set a new temporary password if they already have an account" />
      </Stack>
    </FormDrawer>
  );
}
