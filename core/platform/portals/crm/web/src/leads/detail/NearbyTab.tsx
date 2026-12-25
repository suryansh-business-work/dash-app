/**
 * The lead page's Nearby tab: the other leads of the CRM around this lead, nearest first, by straight-line distance
 * between the two map points (a pin, else an area's or a city's centre: then the distance is approximate). A street
 * map shows them around the lead inside the radius, coloured by type, with a card on a click; a member keeps a shortlist and downloads the list as CSV. The
 * nearest ones are measured by road when somebody asks: the maps connection of Integrations may charge for it.
 */
import {
  Card, DataTable, downloadBlob, Empty, errorMessage, exportFileName, Form, FormSelect, FormSwitch, Loading, notifyError, Problem, request, sectionPath, Stat, StatusChip,
  toCsv, useApi, usePortal, useSchemaForm, y, type DataColumn,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { crmPath } from '../../api.ts';
import { useLeadTypes } from '../../common.tsx';
import type { PinTone, Point } from '../../research/AreaMap.tsx';

const AreaMap = lazy(() => import('../../research/AreaMap.tsx'));

export type NearbyLead = {
  id: string; name: string; company: string; leadType: string; leadTypeLabel: string; stage: string; city: string; area: string;
  phone: string; email: string; lat: number; lng: number; precision: string; distanceKm: number; approximate: boolean; shortlisted: boolean;
};
export type NearbyAnswer = {
  centre: { id: string; name: string; lat: number; lng: number; precision: string } | null;
  radiusKm: number; items: NearbyLead[]; total: number; truncated: boolean; unlocated: number; shortlisted?: number; why?: string;
};
export type RoadAnswer = { items: Array<{ id: string; name: string; roadKm: number | null; minutes: number | null; approximate: boolean }>; provider: string | null };
type Roads = Record<string, string>;

export const RADII = ['1', '2', '5', '10', '25', '50'] as const;
const schema = y.object({
  radiusKm: y.string().oneOf([...RADII], 'Pick a radius').required('Pick a radius'),
  leadType: y.string().default(''),
  shortlisted: y.boolean().default(false),
});
type Ask = { radiusKm: string; leadType: string; shortlisted: boolean };

const enc = encodeURIComponent;
export const nearbyPath = (org: string, id: string, ask: Ask) => {
  const q = new URLSearchParams({ radiusKm: ask.radiusKm });
  if (ask.leadType) q.set('leadType', ask.leadType);
  if (ask.shortlisted) q.set('shortlisted', 'true');
  return `${crmPath(org)}/leads/${enc(id)}/nearby?${q.toString()}`;
};
const roadsPath = (org: string, id: string) => `${crmPath(org)}/leads/${enc(id)}/nearby/roads`;
const keepPath = (org: string, id: string, other: string) => `${crmPath(org)}/leads/${enc(id)}/nearby/${enc(other)}`;

/** One colour per lead type, in the order the types first appear; more types than colours share them. */
const TONES: readonly PinTone[] = ['warning', 'info', 'success', 'secondary', 'error'];
const NONE: readonly Point[] = [];

/** The streets around the lead with every lead found on them, coloured by type; a click opens the lead's card. */
function StreetMap({ answer, leadsPath, onKeep }: Readonly<{
  answer: NearbyAnswer & { centre: NonNullable<NearbyAnswer['centre']> }; leadsPath: string; onKeep: (l: NearbyLead) => void;
}>) {
  const { centre, items, radiusKm } = answer;
  const [open, setOpen] = useState<string | null>(null);
  const { lat, lng } = centre;
  const look = useMemo(() => ({ lat, lng, zoom: Math.round(13.5 - Math.log2(radiusKm)) }), [lat, lng, radiusKm]);
  const kinds = useMemo(() => [...new Set(items.map((l) => l.leadTypeLabel))], [items]);
  const toneOf = (kind: string) => TONES[kinds.indexOf(kind) % TONES.length]!;
  const pins = items.map((l) => ({ key: l.id, name: `${l.name} · ${km(l)}`, lat: l.lat, lng: l.lng, picked: l.shortlisted || l.id === open, tone: toneOf(l.leadTypeLabel) }));
  const shown = items.find((l) => l.id === open);
  return (
    <Stack spacing={1}>
      <Suspense fallback={<Loading />}>
        <AreaMap label={`Map of the leads within ${radiusKm} km of ${centre.name}`} look={look} middle={centre} radiusKm={radiusKm} corners={NONE} pins={pins} onPin={setOpen} />
      </Suspense>
      <Stack direction="row" spacing={2} useFlexGap sx={{ flexWrap: 'wrap' }}>
        {kinds.map((kind) => (
          <Stack key={kind} direction="row" spacing={0.75} sx={{ alignItems: 'center' }}>
            <Box sx={{ width: 12, height: 12, borderRadius: '50%', bgcolor: `${toneOf(kind)}.main` }} />
            <Typography variant="body2">{kind || 'No type'}</Typography>
          </Stack>
        ))}
        <Typography variant="body2" color="text.secondary">Shortlisted leads are filled.</Typography>
      </Stack>
      {shown && (
        <Card title={shown.name} action={<Button size="small" color="inherit" onClick={() => setOpen(null)}>Close</Button>}>
          <Stack spacing={0.5}>
            <Typography variant="body2">{[shown.leadTypeLabel, shown.stage, km(shown)].filter(Boolean).join(' · ')}</Typography>
            <Typography variant="body2" color="text.secondary">{[shown.area, shown.city, shown.phone, shown.email].filter(Boolean).join(' · ')}</Typography>
            <Stack direction="row" spacing={1}>
              <Button size="small" component={RouterLink} to={`${leadsPath}/${shown.id}`}>Open lead</Button>
              <Button size="small" color="inherit" onClick={() => onKeep(shown)}>{shown.shortlisted ? 'Take off the shortlist' : 'Add to the shortlist'}</Button>
            </Stack>
          </Stack>
        </Card>
      )}
    </Stack>
  );
}

const road = (r: RoadAnswer['items'][number]) => (r.roadKm === null ? 'No road' : `${r.approximate ? '≈ ' : ''}${r.roadKm} km, ${r.minutes} min`);
const km = (l: NearbyLead) => `${l.approximate ? '≈ ' : ''}${l.distanceKm} km`;

export function NearbyTab({ leadId }: Readonly<{ leadId: string }>) {
  const { org } = usePortal();
  const types = useLeadTypes();
  const [ask, setAsk] = useState<Ask>({ radiusKm: '5', leadType: '', shortlisted: false });
  const path = nearbyPath(org.slug, leadId, ask);
  const data = useApi<NearbyAnswer>(path);
  const [roads, setRoads] = useState<Roads>({});
  const [measuring, setMeasuring] = useState(false);
  // Another lead is another start.
  useEffect(() => setRoads({}), [leadId]);
  const measure = async () => {
    setMeasuring(true);
    try {
      const body = { radiusKm: Number(ask.radiusKm), leadType: ask.leadType || null, shortlisted: ask.shortlisted };
      const said = await request<RoadAnswer>(roadsPath(org.slug, leadId), { method: 'POST', body });
      setRoads(Object.fromEntries(said.items.map((r) => [r.id, road(r)])));
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setMeasuring(false);
    }
  };
  // The same question again reads the list again.
  const form = useSchemaForm(schema, { defaultValues: ask, onSubmit: async (v) => (nearbyPath(org.slug, leadId, v) === path ? data.reload() : setAsk(v)) });
  const keep = async (l: NearbyLead) => {
    try {
      await request(keepPath(org.slug, leadId, l.id), { method: 'PUT', body: { shortlisted: !l.shortlisted } });
      data.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  const columns: Array<DataColumn<NearbyLead>> = [
    { field: 'name', header: 'Lead', hideable: false, render: (l) => <Link component={RouterLink} to={`${sectionPath(org.slug, 'leads')}/${l.id}`}>{l.name}</Link>, value: (l) => l.name },
    { field: 'leadTypeLabel', header: 'Type' },
    { field: 'stage', header: 'Stage' },
    { field: 'place', header: 'Place', value: (l) => [l.area, l.city].filter(Boolean).join(', ') },
    { field: 'distanceKm', header: 'Distance', align: 'right', render: km, value: (l) => l.distanceKm },
    ...(Object.keys(roads).length > 0 ? [{ field: 'road', header: 'By road', align: 'right' as const, value: (l: NearbyLead) => roads[l.id] ?? '' }] : []),
    { field: 'phone', header: 'Phone' },
    { field: 'email', header: 'Email' },
    { field: 'lat', header: 'Latitude', hidden: true },
    { field: 'lng', header: 'Longitude', hidden: true },
    {
      field: 'shortlisted', header: 'Shortlist', value: (l) => l.shortlisted,
      render: (l) => <Button size="small" color="inherit" aria-label={`${l.shortlisted ? 'Remove' : 'Shortlist'} ${l.name}`} onClick={(e) => { e.stopPropagation(); void keep(l); }}>{l.shortlisted ? 'Remove' : 'Shortlist'}</Button>,
    },
  ];
  const d = data.data;
  const body = () => {
    if (data.error && !d) return <Problem error={data.error} retry={data.reload} />;
    if (!d) return <Loading />;
    const centre = d.centre;
    if (!centre) return <Empty>{d.why}</Empty>;
    const download = () => downloadBlob(new Blob([toCsv(d.items, columns)], { type: 'text/csv' }), exportFileName(`nearby ${centre.name}`, 'csv'));
    return (
      <Stack spacing={2}>
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
          <Stat label={`Within ${d.radiusKm} km`} value={d.total} />
          <Stat label="Shortlisted" value={d.shortlisted ?? 0} />
          <Stat label="Leads with no place" value={d.unlocated} />
        </Box>
        <StreetMap answer={{ ...d, centre }} leadsPath={sectionPath(org.slug, 'leads')} onKeep={(l) => void keep(l)} />
        <Typography variant="body2" color="text.secondary">
          Straight-line distances from {centre.name}{centre.precision === 'pin' ? '' : ' (its place is only an area or a city)'}. ≈ marks a distance from an area or a city, not a pin. Measure by road asks the Google Maps or Mapbox connection in Integrations for the 24 nearest, by car without traffic, and may cost money.
        </Typography>
        {d.truncated && <StatusChip label={`Only the nearest ${d.items.length} are listed`} tone="warn" />}
        <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
          <Button variant="outlined" disabled={d.items.length === 0 || measuring} onClick={() => void measure()}>{measuring ? 'Measuring…' : 'Measure by road'}</Button>
          <Button variant="outlined" disabled={d.items.length === 0} onClick={download}>Download CSV</Button>
        </Stack>
        <DataTable<NearbyLead> tableId="crm-lead-nearby" ariaLabel="Nearby leads" columns={columns} rows={d.items} getRowId={(l) => l.id} searchable={false} emptyText="No leads with a place inside this radius." />
      </Stack>
    );
  };
  return (
    <Stack spacing={2}>
      <Form form={form}>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5} sx={{ alignItems: { sm: 'center' } }}>
          <FormSelect name="radiusKm" label="Radius" size="small" required options={RADII.map((r) => ({ value: r, label: `${r} km` }))} sx={{ minWidth: 120 }} />
          <FormSelect name="leadType" label="Lead type" size="small" none="Every type" options={types} sx={{ minWidth: 160 }} />
          <FormSwitch name="shortlisted" label="Only the shortlist" />
          <Button variant="contained" onClick={() => void form.submit()}>Show</Button>
        </Stack>
      </Form>
      {body()}
    </Stack>
  );
}
