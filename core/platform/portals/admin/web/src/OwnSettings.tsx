/**
 * What only a person sees about themselves, on their own page: where their sign-in codes go, their address book, and
 * a file with everything Admin holds about them. Nobody else gets these tabs, and the server refuses everybody else too.
 */
import {
  Card, DownloadButton, Empty, errorMessage, FormDialog, FormText, FormSwitch, Loading, notifyError, notifySuccess, Problem, StatusChip, useApi, useConfirm, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  addressesPath, codeWaysPath, defaultAddress, exportPath, placeDetails, removeAddress, saveAddress, searchPlaces, setCodeWay, verifyCodeWay,
  type CodeChannel, type CodeCheck, type CodeWay, type CodeWays, type MyAddress, type MyAddresses, type PlaceDetails, type PlaceHit,
} from './api.ts';
import { addressSchema } from './schemas.ts';

// ---- Where the sign-in codes go ----

const CHECK: Record<string, string> = {
  asked: 'We are asking for the code. Press "Check again" in a moment.',
  queued: 'The code is on its way. Press "Check again" in a moment.',
  verified: 'This number is confirmed. Codes can go there now.',
};

function Checking({ check, onAgain }: Readonly<{ check: CodeCheck; onAgain: () => void }>) {
  const failed = check.status === 'failed' || check.status === 'expired';
  const waiting = !failed && check.status !== 'verified';
  return (
    <Alert severity={failed ? 'error' : check.status === 'verified' ? 'success' : 'info'} action={waiting && <Button size="small" color="inherit" onClick={onAgain}>Check again</Button>}>
      {failed && (check.error ?? 'The code did not work. Ask for a new one.')}
      {check.status === 'sent' && (
        <>
          {'A code was sent. Type it on '}
          {check.page ? <Link href={check.page} target="_blank" rel="noopener noreferrer">this page</Link> : 'the page it came with'}
          {'. Then press "Check again".'}
        </>
      )}
      {CHECK[check.status]}
    </Alert>
  );
}

function Way({ way, busy, onSet, onVerify }: Readonly<{ way: CodeWay; busy: boolean; onSet: (channel: CodeChannel, on: boolean) => void; onVerify: (channel: CodeChannel) => void }>) {
  return (
    <Stack component="li" direction="row" sx={{ columnGap: 2, rowGap: 0.5, flexWrap: 'wrap', alignItems: 'center' }}>
      <FormControlLabel
        sx={{ flex: '1 1 240px', m: 0 }}
        control={<Switch checked={way.on} disabled={busy || !way.canToggle} onChange={(_, on) => onSet(way.channel, on)} />}
        label={<><Typography component="span" sx={{ fontWeight: 600 }}>{way.label}</Typography>{way.address && <Typography component="span" variant="body2" color="text.secondary">{` · ${way.address}`}</Typography>}</>}
      />
      {way.canVerify && <Button size="small" variant="outlined" color="inherit" disabled={busy} onClick={() => onVerify(way.channel)}>{`Confirm my ${way.label} number`}</Button>}
      {way.note && <Typography variant="caption" color="text.secondary" sx={{ flexBasis: '100%', pl: 6 }}>{way.note}</Typography>}
    </Stack>
  );
}

export function SignInCodes({ email }: Readonly<{ email: string }>) {
  const { org } = usePortal();
  const answer = useApi<CodeWays>(codeWaysPath(org.slug, email));
  const [changed, setChanged] = useState<CodeWays | null>(null);
  const [busy, setBusy] = useState(false);
  const ways = changed ?? answer.data;
  if (answer.error && !ways) return <Problem error={answer.error} retry={answer.reload} />;
  if (!ways) return <Loading />;
  const run = async (work: Promise<CodeWays>) => {
    setBusy(true);
    try {
      setChanged(await work);
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const again = () => {
    setChanged(null);
    answer.reload();
  };
  return (
    <Stack spacing={1.5}>
      <Card title="Where your sign-in codes go">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>
          Choose how you get the code when you sign in. Email always works. To use WhatsApp or SMS, confirm that the number is yours first.
        </Typography>
        <Stack component="ul" spacing={1.5} sx={{ listStyle: 'none', p: 0, m: 0 }}>
          {ways.channels.map((way) => (
            <Way key={way.channel} way={way} busy={busy} onSet={(channel, on) => void run(setCodeWay(org.slug, email, channel, on))} onVerify={(channel) => void run(verifyCodeWay(org.slug, email, channel))} />
          ))}
        </Stack>
      </Card>
      {ways.check && <Checking check={ways.check} onAgain={again} />}
    </Stack>
  );
}

// ---- The address book ----

const EMPTY = {
  label: '', name: '', phone: '', line1: '', line2: '', landmark: '', city: '', state: '', postalCode: '', country: '', lat: '', lng: '', placeId: '', isDefault: false,
};
const pin = (v: string) => (v.trim() ? Number(v) : null);
export const mapLink = (lat: number, lng: number) => `https://www.openstreetmap.org/?mlat=${lat}&mlon=${lng}#map=17/${lat}/${lng}`;
const lines = (a: MyAddress) => [a.line1, a.line2, a.landmark, [a.city, a.state, a.postalCode].filter(Boolean).join(', '), a.country].filter(Boolean).join('\n');

/** Looks for a place by a few words; a pick fills the lines and the pin of the address. */
export function PlaceSearch({ onPick }: Readonly<{ onPick: (place: PlaceDetails) => void }>) {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const [hits, setHits] = useState<PlaceHit[] | null>(null);
  const [busy, setBusy] = useState(false);
  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    try {
      await work();
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const search = () => attempt(async () => setHits((await searchPlaces(org.slug, q)).items));
  const pick = (hit: PlaceHit) =>
    attempt(async () => {
      onPick(await placeDetails(org.slug, hit.placeId));
      setHits(null);
      setQ('');
    });
  return (
    <Stack spacing={1}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
        <TextField
          size="small"
          fullWidth
          label="Find the place"
          helperText="Write a few words of it and pick it from the list. This fills the address and the pin."
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Enter') return;
            e.preventDefault();
            void search();
          }}
        />
        <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void search()}>Search</Button>
      </Stack>
      {hits?.length === 0 && <Typography variant="caption">No place found. Try other words.</Typography>}
      {hits && hits.length > 0 && (
        <Stack component="ul" sx={{ listStyle: 'none', p: 0, m: 0 }}>
          {hits.map((hit) => (
            <li key={hit.placeId}>
              <Button color="inherit" disabled={busy} onClick={() => void pick(hit)} sx={{ justifyContent: 'flex-start', textAlign: 'left' }}>{[hit.name, hit.line].filter(Boolean).join(', ')}</Button>
            </li>
          ))}
        </Stack>
      )}
    </Stack>
  );
}

/** Adds an address, or changes one. */
function AddressDialog({ email, address, onClose, onSaved }: Readonly<{ email: string; address: MyAddress | null; onClose: () => void; onSaved: (all: MyAddresses) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(addressSchema, {
    defaultValues: address
      ? { ...address, lat: address.lat === null ? '' : String(address.lat), lng: address.lng === null ? '' : String(address.lng) }
      : EMPTY,
    onSubmit: async (v) => {
      const all = await saveAddress(org.slug, email, address?.id ?? null, { ...v, lat: pin(v.lat), lng: pin(v.lng) });
      notifySuccess(address ? 'Address saved.' : 'Address added.');
      onSaved(all);
    },
  });
  const here = () => {
    if (!navigator.geolocation) return notifyError('This browser cannot tell where you are. Type the pin yourself.');
    navigator.geolocation.getCurrentPosition(
      ({ coords }) => {
        form.setValue('lat', coords.latitude.toFixed(6), { shouldDirty: true, shouldValidate: true });
        form.setValue('lng', coords.longitude.toFixed(6), { shouldDirty: true, shouldValidate: true });
      },
      () => notifyError('We could not find where you are. Allow the location, or type the pin yourself.'),
    );
  };
  const filled = (place: PlaceDetails) => {
    const keep = { shouldDirty: true, shouldValidate: true };
    form.setValue('lat', String(place.lat), keep);
    form.setValue('lng', String(place.lng), keep);
    form.setValue('placeId', place.placeId, keep);
    for (const key of ['line1', 'line2', 'landmark', 'city', 'state', 'postalCode', 'country'] as const) if (place[key]) form.setValue(key, place[key], keep);
  };
  const [lat, lng] = [pin(form.watch('lat')), pin(form.watch('lng'))];
  const shown = lat !== null && lng !== null && Number.isFinite(lat) && Number.isFinite(lng);
  return (
    <FormDialog title={address ? 'Change this address' : 'Add an address'} description="Only you see your addresses." submitLabel="Save address" form={form} onClose={onClose}>
      <PlaceSearch onPick={filled} />
      <FormText name="label" label="Name of the address" hint="Home, Work, Mum's flat. Empty means Home." />
      <FormText name="line1" label="House and street" />
      <FormText name="city" label="City" />
      <MoreFields title={t('More about the address')} defaultExpanded={Boolean(address)}>
        <Stack spacing={2}>
          <FormText name="line2" label="More of the address (optional)" />
          <FormText name="landmark" label="A place close by (optional)" />
          <FormText name="state" label="State (optional)" />
          <FormText name="postalCode" label="Postal code (optional)" />
          <FormText name="country" label="Country (optional)" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Who receives things there')} defaultExpanded={Boolean(address?.name || address?.phone)}>
        <Stack spacing={2}>
          <FormText name="name" label="Who receives things here (optional)" />
          <FormText name="phone" label="Phone of that person (optional)" hint="With the country code." />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Pin on a map')} defaultExpanded={Boolean(address?.lat)}>
        <Stack spacing={2}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
            <FormText name="lat" label="Pin: latitude (optional)" slotProps={{ htmlInput: { inputMode: 'decimal' } }} />
            <FormText name="lng" label="Pin: longitude (optional)" slotProps={{ htmlInput: { inputMode: 'decimal' } }} />
          </Stack>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <Button size="small" variant="outlined" color="inherit" onClick={here}>Use where I am now</Button>
            {shown && <Link href={mapLink(lat, lng)} target="_blank" rel="noopener noreferrer" variant="body2">See the pin on a map</Link>}
          </Stack>
        </Stack>
      </MoreFields>
      <FormSwitch name="isDefault" label="The address to offer first" />
    </FormDialog>
  );
}

function AddressCard({ address, busy, onChange, onDefault, onDelete }: Readonly<{ address: MyAddress; busy: boolean; onChange: () => void; onDefault: () => void; onDelete: () => void }>) {
  const { lat, lng } = address;
  return (
    <Stack component="li" direction="row" sx={{ columnGap: 2, rowGap: 1, flexWrap: 'wrap', alignItems: 'flex-start' }}>
      <Stack sx={{ flex: '1 1 240px', minWidth: 0 }} spacing={0.5}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Typography sx={{ fontWeight: 700 }}>{address.label}</Typography>
          {address.isDefault && <StatusChip label="Offered first" tone="good" />}
        </Stack>
        <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{lines(address)}</Typography>
        {(address.name || address.phone) && <Typography variant="caption">{[address.name, address.phone].filter(Boolean).join(' · ')}</Typography>}
        {lat !== null && lng !== null && <Link href={mapLink(lat, lng)} target="_blank" rel="noopener noreferrer" variant="caption">{`Pin ${lat}, ${lng}`}</Link>}
      </Stack>
      <Stack direction="row">
        <Button size="small" color="inherit" disabled={busy} onClick={onChange} aria-label={`Change ${address.label}`}>Change</Button>
        {!address.isDefault && <Button size="small" color="inherit" disabled={busy} onClick={onDefault} aria-label={`Offer ${address.label} first`}>Offer first</Button>}
        <Button size="small" color="error" disabled={busy} onClick={onDelete} aria-label={`Delete ${address.label}`}>Delete</Button>
      </Stack>
    </Stack>
  );
}

export function MyAddressBook({ email }: Readonly<{ email: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const answer = useApi<MyAddresses>(addressesPath(org.slug, email));
  const [changed, setChanged] = useState<MyAddresses | null>(null);
  const [open, setOpen] = useState<MyAddress | 'new' | null>(null);
  const [busy, setBusy] = useState(false);
  const book = changed ?? answer.data;
  if (answer.error && !book) return <Problem error={answer.error} retry={answer.reload} />;
  if (!book) return <Loading />;
  const run = async (work: Promise<MyAddresses>) => {
    setBusy(true);
    try {
      setChanged(await work);
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const drop = async (a: MyAddress) => {
    if (await confirm({ title: `Delete ${a.label}?`, message: 'The address is gone for good.', destructive: true })) await run(removeAddress(org.slug, email, a.id));
  };
  const full = book.items.length >= book.most;
  return (
    <Stack spacing={1.5}>
      <Card title="My addresses" action={<Button size="small" variant="outlined" color="inherit" disabled={full} onClick={() => setOpen('new')}>Add an address</Button>}>
        {full && <Typography variant="caption" color="text.secondary">{`You can keep ${book.most} addresses. Delete one you do not use to add another.`}</Typography>}
        {book.items.length === 0 ? <Empty>You have no addresses yet.</Empty> : (
          <Stack component="ul" spacing={2} sx={{ listStyle: 'none', p: 0, m: 0 }}>
            {book.items.map((a) => (
              <AddressCard key={a.id} address={a} busy={busy} onChange={() => setOpen(a)} onDefault={() => void run(defaultAddress(org.slug, email, a.id))} onDelete={() => void drop(a)} />
            ))}
          </Stack>
        )}
      </Card>
      {open && (
        <AddressDialog
          email={email}
          address={open === 'new' ? null : open}
          onClose={() => setOpen(null)}
          onSaved={(all) => {
            setChanged(all);
            setOpen(null);
          }}
        />
      )}
    </Stack>
  );
}

// ---- Download my data ----

export function MyData({ email }: Readonly<{ email: string }>) {
  const { org } = usePortal();
  return (
    <Card title="Download my data">
      <Stack spacing={2} sx={{ alignItems: 'flex-start' }}>
        <Typography variant="body2">
          A file with everything this organization holds about you in Admin: your details, your history, your badges, your addresses, your sign-in code choices and your team chat messages. Other portals hold their own data. The file says which ones you open.
        </Typography>
        <DownloadButton variant="outlined" path={exportPath(org.slug, email)} fileName={`my-data-${org.slug}.json`}>Download my data</DownloadButton>
      </Stack>
    </Card>
  );
}
