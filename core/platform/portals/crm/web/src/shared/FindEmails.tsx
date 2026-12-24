/** "Find emails": the addresses on the website of a lead or a company, to tick and keep on the record. */
import { errorMessage, Loading, notifyError, notifySuccess, Problem, request, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { crmPath } from '../api.ts';

type Found = { pages: number; closed: number; emails: Array<{ email: string; page: string; known: boolean }> };
type Of = Readonly<{ module: 'leads' | 'companies'; id: string }>;

function FindEmailsDialog({ module, id, onClose, onKept }: Of & Readonly<{ onClose: () => void; onKept: () => void }>) {
  const { org } = usePortal();
  const path = `${crmPath(org.slug)}/${module}/${encodeURIComponent(id)}/website-emails`;
  const { data, error, reload } = useApi<Found>(path);
  const [picked, setPicked] = useState<string[]>([]);
  const keep = async () => {
    try {
      await request(path, { method: 'PUT', body: { emails: picked } });
      notifySuccess('Saved.');
      onKept();
      onClose();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="find-emails">
      <DialogTitle id="find-emails">Emails on the website</DialogTitle>
      <DialogContent dividers>
        {!data && !error && <Loading />}
        {error && !data && <Problem error={error} retry={reload} />}
        {data && (
          <Stack spacing={1}>
            <Typography variant="body2" color="text.secondary">
              Pages read: {data.pages}.{data.closed > 0 ? ` Pages the website keeps closed to programs: ${data.closed}.` : ''}
            </Typography>
            {data.emails.length === 0 && <Typography>No email address was found.</Typography>}
            {data.emails.map((e) => (
              <FormControlLabel
                key={e.email} disabled={e.known}
                control={<Checkbox checked={e.known || picked.includes(e.email)} onChange={(_, on) => setPicked((list) => (on ? [...list, e.email] : list.filter((x) => x !== e.email)))} />}
                label={<>{e.email}<Typography variant="caption" color="text.secondary" sx={{ display: 'block', overflowWrap: 'anywhere' }}>{e.known ? 'Already on the record' : e.page}</Typography></>}
              />
            ))}
          </Stack>
        )}
      </DialogContent>
      <DialogActions>
        <Button color="inherit" onClick={onClose}>Close</Button>
        <Button variant="contained" disabled={picked.length === 0} onClick={() => void keep()}>Save the picked</Button>
      </DialogActions>
    </Dialog>
  );
}

export function FindEmailsButton({ onKept, ...of }: Of & Readonly<{ onKept: () => void }>) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button color="inherit" variant="outlined" onClick={() => setOpen(true)}>Find emails</Button>
      {open && <FindEmailsDialog {...of} onClose={() => setOpen(false)} onKept={onKept} />}
    </>
  );
}
