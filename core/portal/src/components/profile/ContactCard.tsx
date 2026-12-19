import { Alert, Box, Button, Card, CardContent, Dialog, DialogActions, DialogContent, DialogTitle, Stack, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import type { ContactStarted } from '../../../server/account/contact.ts';
import { api, type PublicUser } from '../../api.ts';
import { confirmContactForm, contactForms } from '../../forms/account.ts';
import { ConfirmDialog } from '../account/ConfirmDialog.tsx';
import { useAccountForm } from '../account/useAccountForm.ts';
import { FormError } from '../login/fields.tsx';

type Kind = 'email' | 'phone';
const WORDS = {
  email: { title: 'Change your email', label: 'New email', hint: 'You sign in with it, and your access moves with it.', type: 'email', complete: 'email' },
  phone: { title: 'Change your phone number', label: 'New phone number', hint: 'With the country, such as +919876543210', type: 'tel', complete: 'tel' },
} as const;

/** The email and phone of the account. A change takes the password and a code from the old and the new place. */
export function ContactCard({ user, onSaved }: Readonly<{ user: PublicUser; onSaved: (user: PublicUser) => void }>) {
  const [open, setOpen] = useState<Kind | 'remove' | null>(null);
  const [codes, setCodes] = useState<ContactStarted | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const start = (kind: Kind | 'remove') => {
    setDone(null);
    setOpen(kind);
  };
  const saved = (next: PublicUser, text: string) => {
    onSaved(next);
    setOpen(null);
    setCodes(null);
    setDone(text);
  };

  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 1 }}>Email and phone</Typography>
        <Line label="Email" value={user.email}><Button variant="outlined" onClick={() => start('email')}>Change email</Button></Line>
        <Line label="Phone" value={user.phone ?? 'Not added'}>
          <Button variant="outlined" onClick={() => start('phone')}>{user.phone ? 'Change phone' : 'Add phone'}</Button>
          {user.phone && <Button color="error" onClick={() => start('remove')}>Remove</Button>}
        </Line>
        {done && <Alert severity="success" role="status" sx={{ mt: 2 }}>{done}</Alert>}
      </CardContent>
      {(open === 'email' || open === 'phone') && (
        <ConfirmDialog
          title={WORDS[open].title} action="Send the codes" onClose={() => setOpen(null)} text="We send one code to your old address and one to the new one."
          extra={{
            schema: contactForms[open], values: { value: '' },
            fields: (form) => <TextField label={WORDS[open].label} type={WORDS[open].type} autoComplete={WORDS[open].complete} {...form.field('value', WORDS[open].hint)} />,
          }}
          onConfirm={async (values) => {
            setCodes(await api<ContactStarted>('/profile/contact/start', { method: 'POST', body: { ...values, kind: open } }));
            setOpen(null);
          }}
        />
      )}
      {open === 'remove' && (
        <ConfirmDialog title="Remove your phone number?" action="Remove" danger onClose={() => setOpen(null)} onConfirm={async (proof) => saved(await api('/profile/phone/remove', { method: 'POST', body: proof }), 'Your phone number was removed.')} />
      )}
      {codes && <CodesDialog started={codes} onClose={() => setCodes(null)} onDone={(next) => saved(next, codes.kind === 'email' ? `You now sign in with ${next.email}.` : `Your number is now ${next.phone ?? ''}.`)} />}
    </Card>
  );
}

function Line({ label, value, children }: Readonly<{ label: string; value: string; children: React.ReactNode }>) {
  return (
    <Box sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1.5, py: 1.5, borderTop: 1, borderColor: 'divider' }}>
      <Box sx={{ flex: '1 1 200px', minWidth: 0 }}>
        <Typography variant="body2" color="text.secondary">{label}</Typography>
        <Typography sx={{ overflowWrap: 'anywhere' }}>{value}</Typography>
      </Box>
      <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 1 }}>{children}</Box>
    </Box>
  );
}

function CodesDialog({ started, onClose, onDone }: Readonly<{ started: ContactStarted; onClose: () => void; onDone: (user: PublicUser) => void }>) {
  const form = useAccountForm(confirmContactForm, { kind: started.kind, challenge: started.challenge, oldCode: '', newCode: '' }, async (values) => {
    onDone(await api<PublicUser>('/profile/contact/confirm', { method: 'POST', body: values }));
  });
  const props = { autoComplete: 'one-time-code', slotProps: { htmlInput: { inputMode: 'numeric' as const, maxLength: 7 } } };
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="xs" aria-labelledby="contact-title">
      <DialogTitle id="contact-title">Enter both codes</DialogTitle>
      <form onSubmit={form.onSubmit} noValidate>
        <DialogContent sx={{ pt: 0 }}>
          <Stack spacing={2.5}>
            <Typography variant="body2" color="text.secondary">They work for 10 minutes. Did one not arrive? Look in spam, and check the address.</Typography>
            <TextField label={`Code sent to ${started.oldTo}`} {...props} {...form.field('oldCode')} />
            <TextField label={`Code sent to ${started.newTo}`} {...props} {...form.field('newCode')} />
            <FormError>{form.problem}</FormError>
          </Stack>
        </DialogContent>
        <DialogActions sx={{ px: 3, pb: 2.5 }}>
          <Button onClick={onClose} disabled={form.busy}>Cancel</Button>
          <Button type="submit" variant="contained" disabled={form.busy}>{form.busy ? 'Checking…' : 'Confirm'}</Button>
        </DialogActions>
      </form>
    </Dialog>
  );
}
