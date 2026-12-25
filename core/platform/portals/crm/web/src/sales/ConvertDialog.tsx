/** Turns a lead into a contact, a company and a deal; what the CRM already has of them is linked, not made again. */
import { errorMessage, Loaded, notifySuccess, sectionPath, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { convertLead, convertPath, type ConvertBody, type ConvertPreview } from './api.ts';

function Form({ lead, found, onClose, onDone }: Readonly<{ lead: string; found: ConvertPreview; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const navigate = useNavigate();
  const [body, setBody] = useState<ConvertBody>({
    company: found.found.company?.name ?? found.company ?? '', contact: found.found.contact?.name ?? found.contact,
    withDeal: !found.found.deal, deal: found.deal, value: found.value, expectedClose: '',
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const set = (part: Partial<ConvertBody>) => setBody((b) => ({ ...b, ...part }));
  const there = (what: 'company' | 'contact', typed: string) =>
    (found.found[what]?.name.toLowerCase() === typed.trim().toLowerCase() ? `Already in the CRM: it is linked, not made again.` : undefined);
  const save = async () => {
    setBusy(true);
    setError('');
    try {
      const made = await convertLead(org.slug, lead, body);
      notifySuccess('The lead is converted.');
      onDone();
      const [section, id] = made.deal ? ['deals', made.deal.id] : ['contacts', made.contact!.id];
      navigate(`${sectionPath(org.slug, section!)}/${id}`);
    } catch (problem) {
      setError(errorMessage(problem));
      setBusy(false);
    }
  };
  return (
    <>
      <DialogContent dividers>
        <Stack spacing={2}>
          {found.converted && <Alert severity="info">This lead is already won. Its contact, company and deal are not made twice.</Alert>}
          <TextField label="Contact" required value={body.contact} onChange={(e) => set({ contact: e.target.value })} helperText={there('contact', body.contact) ?? ([found.phone, found.email].filter(Boolean).join(' · ') || undefined)} />
          <TextField label="Company" value={body.company} onChange={(e) => set({ company: e.target.value })} helperText={there('company', body.company) ?? 'Leave empty for a private customer.'} />
          {found.found.deal
            ? <Alert severity="info">The deal “{found.found.deal.name}” came from this lead.</Alert>
            : <FormControlLabel control={<Switch checked={body.withDeal} onChange={(e) => set({ withDeal: e.target.checked })} />} label="Open a deal" />}
          {body.withDeal && (
            <>
              <TextField label="Deal" value={body.deal} onChange={(e) => set({ deal: e.target.value })} />
              <TextField label="Value" type="number" value={body.value ?? ''} onChange={(e) => set({ value: e.target.value === '' ? null : Number(e.target.value) })} slotProps={{ htmlInput: { min: 0 } }} />
              <TextField label="Expected close" type="date" value={body.expectedClose} onChange={(e) => set({ expectedClose: e.target.value })} slotProps={{ inputLabel: { shrink: true } }} />
            </>
          )}
          {error && <Alert severity="error">{error}</Alert>}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" onClick={onClose}>Cancel</Button>
        <Button variant="contained" disabled={busy || !body.contact.trim()} onClick={() => void save()}>{busy ? 'Converting…' : 'Convert'}</Button>
      </DialogActions>
    </>
  );
}

export function ConvertDialog({ lead, onClose, onDone }: Readonly<{ lead: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const preview = useApi<ConvertPreview>(convertPath(org.slug, lead));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="convert-title">
      <DialogTitle id="convert-title">Convert this lead</DialogTitle>
      <Loaded state={preview}>{(found) => <Form lead={lead} found={found} onClose={onClose} onDone={onDone} />}</Loaded>
    </Dialog>
  );
}
