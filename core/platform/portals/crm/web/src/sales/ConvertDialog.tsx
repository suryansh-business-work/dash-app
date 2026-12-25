/** Turns a lead into a contact, a company and a deal; what the CRM already has of them is linked, not made again. */
import { errorMessage, Loaded, notifySuccess, sectionPath, useApi, usePortal, FormDrawer, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { convertLead, convertPath, type ConvertBody, type ConvertPreview } from './api.ts';

type Props = Readonly<{ lead: string; onClose: () => void; onDone: () => void }>;

const startOf = (found: ConvertPreview): ConvertBody => ({
  company: found.found.company?.name ?? found.company ?? '', contact: found.found.contact?.name ?? found.contact,
  withDeal: !found.found.deal, deal: found.deal, value: found.value, expectedClose: '',
});

export function ConvertDialog({ lead, onClose, onDone }: Props) {
  const { org } = usePortal();
  const navigate = useNavigate();
  const preview = useApi<ConvertPreview>(convertPath(org.slug, lead));
  const [typed, setTyped] = useState<Partial<ConvertBody>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const found = preview.data;
  const body = found ? { ...startOf(found), ...typed } : null;
  const ready = !busy && Boolean(body?.contact.trim());
  const set = (part: Partial<ConvertBody>) => setTyped((now) => ({ ...now, ...part }));
  const there = (what: 'company' | 'contact', value: string) =>
    (found!.found[what]?.name.toLowerCase() === value.trim().toLowerCase() ? `Already in the CRM: it is linked, not made again.` : undefined);
  const save = async () => {
    setBusy(true);
    setError('');
    try {
      const made = await convertLead(org.slug, lead, body!);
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
    <FormDrawer
      title={t('Convert this lead')} onClose={onClose} busy={busy} changed={Object.keys(typed).length > 0}
      onSubmit={(event) => { event.preventDefault(); if (ready) void save(); }}
      actions={body && <Button type="submit" variant="contained" disabled={!ready}>{busy ? t('Converting…') : t('Convert')}</Button>}
    >
      <Loaded state={preview}>
        {(shown) => (
          <Stack spacing={2}>
            {shown.converted && <Alert severity="info">This lead is already won. Its contact, company and deal are not made twice.</Alert>}
            <TextField label="Contact" required value={body!.contact} onChange={(e) => set({ contact: e.target.value })} helperText={there('contact', body!.contact) ?? ([shown.phone, shown.email].filter(Boolean).join(' · ') || undefined)} />
            <TextField label="Company" value={body!.company} onChange={(e) => set({ company: e.target.value })} helperText={there('company', body!.company) ?? 'Leave empty for a private customer.'} />
            {shown.found.deal
              ? <Alert severity="info">The deal “{shown.found.deal.name}” came from this lead.</Alert>
              : <FormControlLabel control={<Switch checked={body!.withDeal} onChange={(e) => set({ withDeal: e.target.checked })} />} label="Open a deal" />}
            {body!.withDeal && (
              <>
                <TextField label="Deal" value={body!.deal} onChange={(e) => set({ deal: e.target.value })} />
                <TextField label="Value" type="number" value={body!.value ?? ''} onChange={(e) => set({ value: e.target.value === '' ? null : Number(e.target.value) })} slotProps={{ htmlInput: { min: 0 } }} />
                <TextField label="Expected close" type="date" value={body!.expectedClose} onChange={(e) => set({ expectedClose: e.target.value })} slotProps={{ inputLabel: { shrink: true } }} />
              </>
            )}
            {error && <Alert severity="error">{error}</Alert>}
          </Stack>
        )}
      </Loaded>
    </FormDrawer>
  );
}
