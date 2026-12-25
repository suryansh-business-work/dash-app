/**
 * Map search: say a kind of business, put a circle on the map or draw an area, and see who is there with rating,
 * phone and website. The picked ones become leads or companies; what the CRM has already is marked and not offered.
 */
import { errorMessage, FormDialog, FormSelect, FormText, moduleApi, notifyError, notifySuccess, request, sectionPath, StatusChip, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import CardContent from '@mui/material/CardContent';
import Checkbox from '@mui/material/Checkbox';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Skeleton from '@mui/material/Skeleton';
import Slider from '@mui/material/Slider';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { lazy, Suspense, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { useOfferedLeadTypes } from '../common.tsx';
import { locate, RADIUS } from '../leads/Nearby.tsx';
import { placesPath, type Place as Town } from '../leads/api.ts';
import { placeLeadsSchema } from '../schemas.ts';
import type { Pin, Point } from './AreaMap.tsx';
import { pinLink } from '../leads/FindAddress.tsx';
import { addMissing, addPlaces, findPlaces, type FoundPlace } from './api.ts';

const AreaMap = lazy(() => import('./AreaMap.tsx'));
const START = { lat: 22.6, lng: 79.5, zoom: 5 }; // India
const MOST_CORNERS = 60;

const keyOf = (p: FoundPlace) => p.url ?? `${p.title}|${p.address ?? ''}`;

function PlaceRow({ place, org, picked, onPick }: Readonly<{ place: FoundPlace; org: string; picked: boolean; onPick: () => void }>) {
  const about = [place.category, place.rating ? `${place.rating} ★ from ${place.ratingCount ?? 0} reviews` : null, place.phoneNumber].filter(Boolean).join(' · ');
  const fill = (lead: string) => addMissing(org, lead, {
    category: place.category ?? '', website: place.website ?? '', mapLink: pinLink(place), phones: place.phoneNumber ? [place.phoneNumber] : [],
  }).then(notifySuccess, (e: unknown) => notifyError(errorMessage(e)));
  return (
    <Card variant="outlined" component="li" sx={{ listStyle: 'none' }}>
      <CardContent sx={{ display: 'flex', gap: 1, alignItems: 'flex-start', p: 1.5, '&:last-child': { pb: 1.5 } }}>
        <Checkbox checked={picked} disabled={Boolean(place.known)} onChange={onPick} slotProps={{ input: { 'aria-label': `Pick ${place.title}` } }} sx={{ p: 0.5 }} />
        <Stack spacing={0.5} sx={{ minWidth: 0, flexGrow: 1 }}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <Typography variant="subtitle2" sx={{ overflowWrap: 'anywhere' }}>{place.title}</Typography>
            {place.known && <StatusChip label={place.known.module === 'leads' ? 'Already a lead' : 'Already a company'} tone="info" />}
          </Stack>
          {about && <Typography variant="body2">{about}</Typography>}
          {place.address && <Typography variant="body2" color="text.secondary">{place.address}</Typography>}
          <Stack direction="row" spacing={2}>
            {place.url && <Link href={place.url} target="_blank" rel="noopener noreferrer" variant="body2">On the map</Link>}
            {place.website && <Link href={place.website} target="_blank" rel="noopener noreferrer" variant="body2">Website</Link>}
            {place.known && <Link component={RouterLink} to={`${sectionPath(org, place.known.module)}/${encodeURIComponent(place.known.id)}`} variant="body2">{`Open ${place.known.name}`}</Link>}
            {place.known?.module === 'leads' && <Link component="button" type="button" variant="body2" onClick={() => void fill(place.known!.id)}>Add missing details</Link>}
          </Stack>
        </Stack>
      </CardContent>
    </Card>
  );
}

function LeadsDialog({ places, category, onClose, onAdded }: Readonly<{ places: FoundPlace[]; category: string; onClose: () => void; onAdded: (added: string[], problems: string[]) => void }>) {
  const { org } = usePortal();
  const types = useOfferedLeadTypes();
  const form = useSchemaForm(placeLeadsSchema, {
    defaultValues: { leadType: types[0]!.value, city: '', category },
    onSubmit: async (about) => {
      const { added, problems } = await addPlaces(org.slug, places, about);
      onAdded(added.map((i) => keyOf(places[i]!)), problems);
    },
  });
  return (
    <FormDialog title={places.length === 1 ? 'Add 1 lead' : `Add ${places.length} leads`} submitLabel="Add" busyLabel="Adding…" form={form} onClose={onClose}>
      <FormSelect name="leadType" label="Lead type" options={types} />
      <FormText name="city" label="City" required />
      <FormText name="category" label="Category" required />
    </FormDialog>
  );
}

export function PlacesPanel({ org }: Readonly<{ org: string }>) {
  const towns = useApi<{ items: Town[] }>(placesPath(org)).data?.items ?? [];
  const [look, setLook] = useState(START);
  const [shape, setShape] = useState<'circle' | 'area'>('circle');
  const [middle, setMiddle] = useState<Point | null>(null);
  const [corners, setCorners] = useState<Point[]>([]);
  const [radiusKm, setRadius] = useState<number>(RADIUS.initial);
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<{ items: FoundPlace[]; page: number; more: boolean; outside: number } | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [adding, setAdding] = useState(false);
  const [problems, setProblems] = useState<string[]>([]);

  const go = (p: Point) => {
    setLook({ lat: p.lat, lng: p.lng, zoom: 13 });
    if (shape === 'circle') setMiddle({ lat: p.lat, lng: p.lng });
  };
  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setProblems([]);
    await work().catch((e: unknown) => setProblems([errorMessage(e)]));
    setBusy(false);
  };
  const onPoint = (p: Point) => {
    if (shape === 'circle') setMiddle(p);
    else setCorners((c) => (c.length < MOST_CORNERS ? [...c, p] : c));
  };
  const search = (page: number) => run(async () => {
    const where = shape === 'circle' ? { ...middle, radiusKm } : { area: corners.map((c): [number, number] => [c.lat, c.lng]) };
    const r = await findPlaces(org, { query, page, ...where });
    const before = page > 1 ? found!.items : [];
    const have = new Set(before.map(keyOf));
    setFound({ ...r, items: [...before, ...r.items.filter((p) => !have.has(keyOf(p)))], outside: r.outside + (page > 1 ? found!.outside : 0) });
    if (page === 1) setPicked([]);
  });
  const toggle = (key: string) => setPicked((list) => (list.includes(key) ? list.filter((k) => k !== key) : [...list, key]));
  const items = found?.items ?? [];
  const free = items.filter((p) => !p.known);
  const chosen = free.filter((p) => picked.includes(keyOf(p)));
  // What was added is known from now on, without another search.
  const added = (keys: string[], module: 'leads' | 'companies', trouble: string[]) => {
    setFound((f) => ({ ...f!, items: f!.items.filter((p) => !keys.includes(keyOf(p))) }));
    setPicked((list) => list.filter((k) => !keys.includes(k)));
    setProblems(trouble);
    const what = module === 'leads' ? ['lead', 'leads'] : ['company', 'companies'];
    if (keys.length > 0) notifySuccess(`${keys.length} ${keys.length === 1 ? what[0] : what[1]} added.`);
  };
  const companies = () => run(async () => {
    const [done, trouble]: [string[], string[]] = [[], []];
    for (const p of chosen) {
      const values = { name: p.title, status: 'prospect', phone: p.phoneNumber ?? '', website: p.website ?? '', industry: p.category ?? '', notes: p.address ?? '' };
      await request(moduleApi(org, 'companies'), { method: 'POST', body: { values } }).then(() => done.push(keyOf(p)), (e: unknown) => trouble.push(`${p.title}: ${errorMessage(e)}`));
    }
    added(done, 'companies', trouble);
  });
  const pins: Pin[] = free.map((p) => ({ key: keyOf(p), name: p.title, lat: p.lat, lng: p.lng, picked: picked.includes(keyOf(p)) }));
  const placed = shape === 'circle' ? middle !== null : corners.length >= 3;

  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={1} sx={{ alignItems: { md: 'center' } }}>
        <TextField size="small" label="What to look for" placeholder="cafe" value={query} onChange={(e) => setQuery(e.target.value)} slotProps={{ htmlInput: { maxLength: 120 } }} sx={{ flexGrow: 1 }} />
        {towns.length > 0 && (
          <TextField select size="small" label="Go to a city" value="" onChange={(e) => go(towns.find((t) => t.name === e.target.value)!)} sx={{ minWidth: 160 }}>
            {towns.map((t) => <MenuItem key={t.name} value={t.name}>{t.name}</MenuItem>)}
          </TextField>
        )}
        <Button onClick={() => void run(async () => go(await locate()))} disabled={busy}>Where I am</Button>
        <ToggleButtonGroup exclusive size="small" value={shape} onChange={(_, v: 'circle' | 'area' | null) => v && setShape(v)} aria-label="Where to search">
          <ToggleButton value="circle">Circle</ToggleButton>
          <ToggleButton value="area">Draw an area</ToggleButton>
        </ToggleButtonGroup>
      </Stack>
      <Suspense fallback={<Skeleton variant="rounded" height={460} />}>
        <AreaMap look={look} middle={shape === 'circle' ? middle : null} radiusKm={radiusKm} corners={shape === 'area' ? corners : NONE} pins={pins} onPoint={onPoint} onPin={toggle} />
      </Suspense>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
        {shape === 'circle' ? (
          <Stack sx={{ minWidth: 220 }}>
            <Typography id="map-radius" variant="body2">Radius: {radiusKm} km</Typography>
            <Slider size="small" aria-labelledby="map-radius" min={RADIUS.min} max={RADIUS.max} step={RADIUS.step} value={radiusKm} onChange={(_, v) => setRadius(v as number)} />
          </Stack>
        ) : (
          <Stack direction="row" spacing={1}>
            <Button size="small" disabled={corners.length === 0} onClick={() => setCorners(corners.slice(0, -1))}>Undo the last corner</Button>
            <Button size="small" disabled={corners.length === 0} onClick={() => setCorners([])}>Clear the area</Button>
          </Stack>
        )}
        <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>
          {shape === 'circle' ? 'Click the map to put the circle there.' : 'Click the map for each corner of the area, at least 3.'}
        </Typography>
        <Button variant="contained" disabled={busy || !placed || query.trim().length < 2} onClick={() => void search(1)}>{busy ? 'One moment…' : 'Search here'}</Button>
      </Stack>
      {problems.map((p) => <Alert key={p} severity="error">{p}</Alert>)}
      {found && (
        <>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
            <Typography role="status" sx={{ flexGrow: 1 }}>
              {items.length === 1 ? '1 place' : `${items.length} places`}{found.outside > 0 ? `, ${found.outside} more lie outside` : ''}
            </Typography>
            <Button size="small" disabled={free.length === 0} onClick={() => setPicked(chosen.length === free.length ? [] : free.map(keyOf))}>{chosen.length === free.length && free.length > 0 ? 'Pick none' : 'Pick all'}</Button>
            <Button size="small" variant="contained" disabled={busy || chosen.length === 0} onClick={() => setAdding(true)}>{`Add as leads (${chosen.length})`}</Button>
            <Button size="small" variant="outlined" disabled={busy || chosen.length === 0} onClick={() => void companies()}>{`Add as companies (${chosen.length})`}</Button>
          </Stack>
          <Stack component="ul" spacing={1} aria-label="Places found" sx={{ m: 0, p: 0 }}>
            {items.map((p) => <PlaceRow key={keyOf(p)} place={p} org={org} picked={picked.includes(keyOf(p))} onPick={() => toggle(keyOf(p))} />)}
          </Stack>
          {found.more && <Button disabled={busy} onClick={() => void search(found.page + 1)}>Show more</Button>}
        </>
      )}
      {adding && <LeadsDialog places={chosen} category={query.trim()} onClose={() => setAdding(false)} onAdded={(keys, trouble) => { setAdding(false); added(keys, 'leads', trouble); }} />}
    </Stack>
  );
}

const NONE: Point[] = [];
