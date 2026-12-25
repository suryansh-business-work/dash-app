/**
 * "Find address" beside a lead's map link: a typed address is looked up through the maps connection of Integrations and
 * the place picked becomes the map link, so Nearby and road distances start from the exact spot.
 */
import { Problem, request, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import List from '@mui/material/List';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { crmPath } from '../api.ts';

export type FoundAddress = { name: string; lat: number; lng: number };
type Answer = { items: FoundAddress[]; provider: string };
export const pinLink = (p: Pick<FoundAddress, 'lat' | 'lng'>) => `https://www.google.com/maps?q=${p.lat},${p.lng}`;

function FindDialog({ start, onClose, onPick }: Readonly<{ start: string; onClose: () => void; onPick: (link: string) => void }>) {
  const { org } = usePortal();
  const [address, setAddress] = useState(start);
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [problem, setProblem] = useState<Error | null>(null);
  const [busy, setBusy] = useState(false);
  const find = async () => {
    setBusy(true);
    setProblem(null);
    try {
      setAnswer(await request<Answer>(`${crmPath(org.slug)}/places/find`, { method: 'POST', body: { address: address.trim() } }));
    } catch (e) {
      setAnswer(null);
      setProblem(e as Error);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="find-address-title">
      <DialogTitle id="find-address-title">Find address</DialogTitle>
      <DialogContent>
        <Stack spacing={2} sx={{ pt: 1 }}>
          <TextField label="Address" value={address} onChange={(e) => setAddress(e.target.value)} multiline minRows={2} helperText="Building, street, area and city. The maps connection in Integrations may charge for a search." />
          <Button variant="contained" disabled={busy || address.trim().length < 3} onClick={() => void find()} sx={{ alignSelf: 'flex-start' }}>{busy ? 'Searching…' : 'Find'}</Button>
          {problem && <Problem error={problem} />}
          {answer && answer.items.length === 0 && <Typography color="text.secondary">Nothing found. Add the city, or leave out the flat number.</Typography>}
          {answer && answer.items.length > 0 && (
            <List dense aria-label="Places found">
              {answer.items.map((p) => (
                <ListItemButton key={`${p.lat},${p.lng},${p.name}`} onClick={() => onPick(pinLink(p))}>
                  <ListItemText primary={p.name} secondary={`${p.lat.toFixed(5)}, ${p.lng.toFixed(5)}`} />
                </ListItemButton>
              ))}
            </List>
          )}
        </Stack>
      </DialogContent>
      <DialogActions><Button onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

export function FindAddress({ start, onPick }: Readonly<{ start: string; onPick: (link: string) => void }>) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button color="inherit" variant="outlined" onClick={() => setOpen(true)} sx={{ alignSelf: 'flex-start' }}>Find address</Button>
      {open && <FindDialog start={start} onClose={() => setOpen(false)} onPick={(link) => { onPick(link); setOpen(false); }} />}
    </>
  );
}
