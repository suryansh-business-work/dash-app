/**
 * "Already a member or customer" on the lead page: the people of the organization this lead's email or phone matches
 * (told by the other portals), why it matched, and a way to say by hand that two are the same person, or are not.
 */
import { Card, errorMessage, formatDate, notifyError, notifySuccess, StatusChip, usePortal } from '@dashapp/platform-ui';
import PhoneAndroidOutlined from '@mui/icons-material/PhoneAndroidOutlined';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { findPeople, setSamePerson, type KnownPeople, type KnownPerson, type SignedIn } from './meetingsApi.ts';
import { useFind } from './useFind.ts';

/** "Already a member", "Already a customer", "Already a team member": what the badge on the lead says. */
export const knownLabel = (p: Pick<KnownPerson, 'kind' | 'label'>) => `Already a ${p.label.toLowerCase()}`;

/** The app and the phone somebody is signed in on: "Shop, Pixel 9". */
export const deviceName = (d: SignedIn) => [d.app, d.device].filter(Boolean).join(', ');

const VIA: Record<string, string> = { email: 'Same email address', phone: 'Same phone number', hand: 'You said this is the same person' };

const nameOf = (p: KnownPerson) => p.name || p.email || p.phone;

function Person({ p, action }: Readonly<{ p: KnownPerson; action?: ReactNode }>) {
  return (
    <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
      <StatusChip label={p.label} tone={p.kind === 'customer' ? 'info' : 'good'} />
      <Stack sx={{ flexGrow: 1, minWidth: 0 }}>
        <Typography variant="body2" sx={{ fontWeight: 600 }}>{nameOf(p)}</Typography>
        <Typography variant="caption" color="text.secondary">{[p.email, p.phone, VIA[p.via], p.lastSeen && `Last seen ${formatDate(p.lastSeen)}`].filter(Boolean).join(' · ')}</Typography>
        {p.devices.length > 0 && (
          <Stack direction="row" spacing={0.5} useFlexGap sx={{ flexWrap: 'wrap', mt: 0.5 }}>
            {p.devices.map((d) => <Chip key={deviceName(d)} size="small" variant="outlined" icon={<PhoneAndroidOutlined />} label={deviceName(d)} />)}
          </Stack>
        )}
      </Stack>
      {action}
    </Stack>
  );
}

/** Looks for people by name, email address or phone number and says which is the same as the lead. */
function LinkDialog({ leadId, onClose, onLinked }: Readonly<{ leadId: string; onClose: () => void; onLinked: (k: KnownPeople) => void }>) {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const find = useCallback((typed: string, signal: AbortSignal) => findPeople(org.slug, typed, signal).then((r) => r.items), [org.slug]);
  const { found, error } = useFind(q, find);
  const link = async (p: KnownPerson) => {
    try {
      onLinked(await setSamePerson(org.slug, leadId, p.key, true));
      notifySuccess('Saved: this is the same person');
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="link-person-title">
      <DialogTitle id="link-person-title">This is the same person</DialogTitle>
      <DialogContent>
        <Stack spacing={1.5} sx={{ pt: 1 }}>
          <TextField label="Search the people of this organization" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Name, email address or phone number" autoFocus fullWidth />
          {error && <Typography variant="body2" color="error" role="alert">{error}</Typography>}
          {found?.length === 0 && <Typography variant="body2" color="text.secondary">Nobody found.</Typography>}
          {found?.map((p) => <Person key={p.key} p={{ ...p, via: '' }} action={<Button size="small" onClick={() => void link(p)} aria-label={`This is ${nameOf(p)}`}>Same person</Button>} />)}
        </Stack>
      </DialogContent>
      <DialogActions><Button onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

export function KnownPeopleBox({ leadId, known, onChanged }: Readonly<{ leadId: string; known: KnownPeople | undefined; onChanged: () => void }>) {
  const { org } = usePortal();
  const [linking, setLinking] = useState(false);
  const [now, setNow] = useState<KnownPeople | null>(null);
  const shown = now ?? known ?? { items: [], rejected: [] };
  useEffect(() => setNow(null), [known]);
  const say = async (p: KnownPerson, same: boolean) => {
    try {
      setNow(await setSamePerson(org.slug, leadId, p.key, same));
      onChanged();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Card title="Member or customer" action={<Button size="small" onClick={() => setLinking(true)}>This is the same person as…</Button>}>
      <Stack spacing={1.25}>
        {shown.items.length === 0 && <Typography variant="body2" color="text.secondary">Not a known member or customer. The email address and phone number are matched with the people other portals tell the CRM about.</Typography>}
        {shown.items.map((p) => <Person key={p.key} p={p} action={<Button size="small" color="inherit" onClick={() => void say(p, false)} aria-label={`${nameOf(p)} is not the same person`}>Not the same person</Button>} />)}
        {shown.rejected.length > 0 && <Typography variant="subtitle2">You said these are not the same person</Typography>}
        {shown.rejected.map((p) => <Person key={p.key} p={p} action={<Button size="small" onClick={() => void say(p, true)} aria-label={`${nameOf(p)} is the same person`}>It is the same person</Button>} />)}
      </Stack>
      {linking && <LinkDialog leadId={leadId} onClose={() => setLinking(false)} onLinked={(k) => { setLinking(false); setNow(k); onChanged(); }} />}
    </Card>
  );
}
