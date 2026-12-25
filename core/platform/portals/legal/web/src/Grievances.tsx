/**
 * Grievance tickets: complaints raised with the grievance officer, logged with who raised them and how, and moved
 * from received to in review to resolved or rejected by an owner or admin, with the resolution on record.
 */
import { formatDateTime, FormDialog, FormText, KeyValues, LogView, type PortalRecord, StatusChip, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, str } from './api.ts';
import { OptionField, Row, toneOf, useLabel, useManager, useModule } from './common.tsx';
import { grievanceSchema, grievanceStatusSchema } from './schemas.ts';

export function Grievances({ title }: Readonly<{ title: string }>) {
  const module = useModule('grievances');
  const [logging, setLogging] = useState(false);
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const refresh = () => setReloadKey((k) => k + 1);
  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      <LogView
        module={module}
        tabs={{ field: 'status', all: 'All tickets' }}
        filters={['raisedVia']}
        columns={['subject', 'grievanceNo', 'name', 'email', 'phone', 'supportTicketRef', 'raisedVia', 'status']}
        tone={toneOf}
        reloadKey={reloadKey}
        onOpen={setOpen}
        empty="No grievances raised."
        actions={<Button variant="contained" color="inherit" onClick={() => setLogging(true)}>Log grievance</Button>}
      />
      {logging && <GrievanceForm onClose={() => setLogging(false)} onSaved={() => { setLogging(false); refresh(); }} />}
      {open && <GrievanceDetail key={open.id} grievance={open} onClose={() => setOpen(null)} onChanged={(g) => { refresh(); setOpen(g); }} />}
    </Stack>
  );
}

export function GrievanceForm({ onClose, onSaved }: Readonly<{ onClose: () => void; onSaved: (g: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(grievanceSchema, {
    defaultValues: { name: '', email: '', phone: '', address: '', supportTicketRef: '', subject: '', description: '', raisedVia: 'email' },
    onSubmit: async (values) => onSaved(await api.createGrievance(org.slug, values)),
  });
  return (
    <FormDialog
      title="Log grievance"
      description="A grievance that reached the officer outside the product."
      submitLabel="Log grievance"
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      <OptionField module="grievances" field="raisedVia" />
      <Row>
        <FormText name="name" label="Name" />
        <FormText name="email" label="Email" />
        <FormText name="phone" label="Phone" hint={form.watch('raisedVia') === 'email' && 'Optional for grievances that came by email.'} />
      </Row>
      <FormText name="subject" label="Subject" />
      <FormText name="description" label="Description" multiline minRows={4} />
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="address" label="Address" multiline minRows={2} />
          <FormText name="supportTicketRef" label="Support ticket reference" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function StatusDialog({ grievance, onClose, onSaved }: Readonly<{ grievance: PortalRecord; onClose: () => void; onSaved: (g: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(grievanceStatusSchema, {
    defaultValues: { status: str(grievance.values.status) || 'received', resolution: str(grievance.values.resolution) },
    onSubmit: async (values) => onSaved(await api.grievanceStatus(org.slug, grievance.id, { ...values, version: grievance.version })),
  });
  return (
    <FormDialog title="Update grievance status" submitLabel="Save" onClose={onClose} form={form}>
      <OptionField module="grievances" field="status" />
      <FormText name="resolution" label="Resolution" multiline minRows={3} />
    </FormDialog>
  );
}

export function GrievanceDetail({ grievance, onClose, onChanged }: Readonly<{ grievance: PortalRecord; onClose: () => void; onChanged: (g: PortalRecord) => void }>) {
  const manager = useManager();
  const [g, setG] = useState(grievance);
  const [updating, setUpdating] = useState(false);
  const via = useLabel('grievances', 'raisedVia');
  const statusLabel = useLabel('grievances', 'status');

  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="grievance-title">
      <DialogTitle id="grievance-title">{str(g.values.subject)}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={2}>
          <StatusChip label={statusLabel(g.values.status)} tone={toneOf('status', str(g.values.status))} />
          <KeyValues
            items={[
              ['Ticket', str(g.values.grievanceNo) || '—'],
              ['Raised', formatDateTime(g.createdAt)],
              ['Name', str(g.values.name)],
              ['Email', str(g.values.email)],
              ['Phone', str(g.values.phone) || '—'],
              ['Raised via', via(g.values.raisedVia) || '—'],
              ['Support ticket', str(g.values.supportTicketRef) || '—'],
              ['Address', str(g.values.address) || '—'],
              ['Handled by', str(g.values.handledBy) || '—'],
              ['Closed', g.values.resolvedAt ? formatDateTime(str(g.values.resolvedAt)) : '—'],
            ]}
          />
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{str(g.values.description)}</Typography>
          {str(g.values.resolution) && <Alert severity="info" icon={false}><strong>Resolution:</strong> {str(g.values.resolution)}</Alert>}
          {!manager && <Typography variant="caption" color="text.secondary">Only owners and admins can change a grievance's status.</Typography>}
        </Stack>
      </DialogContent>
      <DialogActions>
        {manager && <Button variant="contained" color="inherit" onClick={() => setUpdating(true)}>Update status</Button>}
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
      {updating && <StatusDialog grievance={g} onClose={() => setUpdating(false)} onSaved={(next) => { setG(next); setUpdating(false); onChanged(next); }} />}
    </Dialog>
  );
}
