/** Pieces the gig pages share: what a freelancer says about themselves, and the dialog that shows a contact. */
import { Card, FormDialog, FormText, KeyValues, StatusChip, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useId, useState, type ReactNode } from 'react';
import { post } from '../api.ts';
import { many, useSite } from '../common.tsx';
import { REASON, where, type Contact, type Freelancer } from './model.ts';

/** Text as it was typed, with its line breaks. */
export function Prose({ children }: Readonly<{ children: ReactNode }>) {
  return <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{children}</Typography>;
}

/** A dialog that only shows something. */
export function Panel({ title, width = 'sm', onClose, children }: Readonly<{ title: string; width?: 'sm' | 'md'; onClose: () => void; children: ReactNode }>) {
  const id = useId();
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth={width} aria-labelledby={id}>
      <DialogTitle id={id}>{title}</DialogTitle>
      <DialogContent dividers>{children}</DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

export function PersonCard({ person: p, note, actions, children }: Readonly<{ person: Freelancer; note: string; actions?: ReactNode; children?: ReactNode }>) {
  return (
    <Card title={p.name} action={actions}>
      <Stack spacing={1.25}>
        <Stack direction="row" sx={{ gap: 0.75, flexWrap: 'wrap' }}>
          {p.blocked && <StatusChip label="Blocked" tone="bad" />}
          <StatusChip label={p.available ? 'Takes work now' : 'Busy now'} tone={p.available ? 'good' : 'neutral'} />
          {p.categories.map((c) => <StatusChip key={c} label={c} tone="info" />)}
        </Stack>
        <Typography variant="body2">{where(p)} · {p.experienceYears ? many(p.experienceYears, 'year of experience', 'years of experience') : 'New to this work'}</Typography>
        <Typography variant="body2" color="text.secondary">{p.skills.join(', ')}</Typography>
        {p.bio && <Prose>{p.bio}</Prose>}
        {p.portfolioUrl && <Link variant="body2" href={p.portfolioUrl} target="_blank" rel="noopener noreferrer nofollow">See their work</Link>}
        {children}
        <Typography variant="caption" color="text.secondary">{note}</Typography>
      </Stack>
    </Card>
  );
}

/** Whose contact: a freelancer, or without one the partner who posted `gig`. */
export type Whose = { freelancer?: string; gig?: string; name: string };

/** Asks why, then shows the phone number and the email. The server writes the look down before it answers. */
export function ContactDialog({ whose: { name, ...whose }, onClose }: Readonly<{ whose: Whose; onClose: () => void }>) {
  const { org } = useSite();
  const [contact, setContact] = useState<Contact | null>(null);
  const form = useSchemaForm(REASON, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => setContact(await post<Contact>(org, 'gig-contacts', { ...whose, reason })),
  });
  if (contact) {
    return (
      <Panel title={contact.name} onClose={onClose}>
        <KeyValues items={[
          ['Phone', contact.phone && <Link key="p" href={`tel:${contact.phone.replace(/[^\d+]/g, '')}`}>{contact.phone}</Link>],
          ['Email', <Link key="e" href={`mailto:${contact.email}`}>{contact.email}</Link>],
        ]} />
      </Panel>
    );
  }
  return (
    <FormDialog title={`Show the contact of ${name}`} description="Your name, the time and your reason are written down for the owners and admins." submitLabel="Show contact" busyLabel="Opening…" form={form} onClose={onClose}>
      <FormText name="reason" label="Why do you need it?" required autoFocus multiline minRows={2} />
    </FormDialog>
  );
}
