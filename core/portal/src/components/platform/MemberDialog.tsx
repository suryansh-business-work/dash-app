import { Alert, Button, ListItemText, MenuItem, Stack, TextField, Typography } from '@mui/material';
import { useState, type FormEvent } from 'react';
import { api, ApiError } from '../../api.ts';
import { PortalPicker } from './PortalPicker.tsx';
import { ROLES, type Catalog, type Member, type Role } from './shared.tsx';
import { FormDrawer } from '../FormDrawer.tsx';

type Props = Readonly<{ slug: string; orgName: string; member: Member | null; catalog: Catalog | null; onClose: () => void; onSaved: () => void }>;

/** Invite a person (or change one): email, role, and for members the portals they may open. */
export function MemberDialog({ slug, orgName, member, catalog, onClose, onSaved }: Props) {
  const [email, setEmail] = useState(member?.email ?? '');
  const [role, setRole] = useState<Role>(member?.role ?? 'member');
  const [portals, setPortals] = useState<string[]>(member?.portals ?? []);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setErrors({});
    setFormError(null);
    try {
      await api(`/platform/orgs/${slug}/members`, { method: 'PUT', body: { email, role, portals: role === 'member' ? portals : [] } });
      onSaved();
    } catch (error) {
      if (error instanceof ApiError && Object.keys(error.fields).length > 0) setErrors(error.fields);
      else setFormError(error instanceof Error ? error.message : 'Could not save');
      setBusy(false);
    }
  };

  return (
    <FormDrawer
      title={member ? `Edit ${member.email}` : `Invite a person to ${orgName}`} onClose={onClose} onSubmit={(event) => void submit(event)} busy={busy}
      changed={email !== (member?.email ?? '') || role !== (member?.role ?? 'member') || portals.join() !== (member?.portals ?? []).join()}
      actions={<Button type="submit" variant="contained" disabled={busy || !email.trim()}>{busy ? 'Saving…' : member ? 'Save' : 'Invite'}</Button>}
    >
      <Stack spacing={1.5} sx={{ pt: 0.5 }}>
        {!member && (
          <Typography variant="body2" color="text.secondary">
            They sign up at this site with this email, then see {orgName} and open its portals.
          </Typography>
        )}
        {formError && <Alert severity="error">{formError}</Alert>}
        <TextField
          label="Email" type="email" required autoFocus={!member} disabled={!!member} value={email} onChange={(event) => setEmail(event.target.value)}
          error={!!errors.email} helperText={errors.email} slotProps={{ htmlInput: { autoComplete: 'off', spellCheck: false } }}
        />
        <TextField
          select label="Role" value={role} onChange={(event) => setRole(event.target.value as Role)} error={!!errors.role} helperText={errors.role}
          slotProps={{ select: { renderValue: (value) => ROLES.find((r) => r.value === value)?.label } }}
        >
          {ROLES.map((r) => (
            <MenuItem key={r.value} value={r.value}><ListItemText primary={r.label} secondary={r.hint} /></MenuItem>
          ))}
        </TextField>
        {role === 'member' && (catalog
          ? <PortalPicker catalog={catalog} value={portals} onChange={setPortals} error={errors.portals} />
          : <Alert severity="warning">The portal catalog did not load, so portals cannot be chosen.</Alert>)}
        {role !== 'member' && <Typography variant="body2" color="text.secondary">Owners and admins open every portal of the organization.</Typography>}
      </Stack>
    </FormDrawer>
  );
}
