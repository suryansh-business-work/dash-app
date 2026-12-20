/** Pop-ups and in-app messages: how one looks on a phone, a tablet and a computer, and what people did with it. */
import { Card, fileUrl, listQuery, moduleApi, ScrollBox, Stat, TrendChart, useApi, usePortal, withQuery, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { str, type Page } from './api.ts';
import { popupReportPath, type PopupCount, type PopupReport } from './engagementApi.ts';
import { Empty, Loading, Problem } from './common.tsx';

const NAMES: Record<string, string> = { phone: 'Phone', tablet: 'Tablet', computer: 'Computer', web: 'Browsers', ios: 'iPhones and iPads', android: 'Android phones' };
/** The width and height of each screen in the preview. */
const SCREENS = { phone: [220, 400], tablet: [340, 420], computer: [520, 320] } as const;
type Screen = keyof typeof SCREENS;

export function PopupCard() {
  const { org } = usePortal();
  const list = (kind: string) => withQuery(moduleApi(org.slug, 'notifications'), listQuery({ filters: { kind }, pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } }));
  const popups = useApi<Page>(list('popup'));
  const inApp = useApi<Page>(list('in-app'));
  const [picked, setPicked] = useState('');
  const error = popups.error ?? inApp.error;
  if (error) return <Problem error={error} retry={() => { popups.reload(); inApp.reload(); }} />;
  if (!popups.data || !inApp.data) return <Loading />;
  const all = [...popups.data.items, ...inApp.data.items];
  const message = all.find((n) => n.id === picked) ?? all[0];
  return (
    <Card title="Pop-ups and in-app messages">
      {!message ? <Empty>Make a pop-up or an in-app message below to see how it looks and what people do with it.</Empty> : (
        <Stack spacing={2}>
          <TextField select label="Message" value={message.id} onChange={(e) => setPicked(e.target.value)} sx={{ maxWidth: 420 }}>
            {all.map((n) => <MenuItem key={n.id} value={n.id}>{str(n.values.title)}</MenuItem>)}
          </TextField>
          <Box sx={{ display: 'grid', gap: 3, gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'minmax(0, 560px) minmax(0, 1fr)' }, alignItems: 'start' }}>
            <PopupPreview key={message.id} message={message} />
            <Results id={message.id} />
          </Box>
        </Stack>
      )}
    </Card>
  );
}

/** A pop-up lies over the page, an in-app message at its top. */
export function PopupPreview({ message }: Readonly<{ message: PortalRecord }>) {
  const { org } = usePortal();
  const v = message.values;
  const target = str(v.device);
  const [screen, setScreen] = useState<Screen>(target in SCREENS ? target as Screen : 'phone');
  const [width, height] = SCREENS[screen];
  const image = v.image as { id: string } | null | undefined;
  const popup = v.kind === 'popup';
  const shown = target in SCREENS ? target === screen : true;
  return (
    <Stack spacing={1.5}>
      <ToggleButtonGroup exclusive value={screen} onChange={(_, s: Screen | null) => s && setScreen(s)} aria-label="Screen of the preview" sx={{ flexWrap: 'wrap' }}>
        {Object.keys(SCREENS).map((s) => <ToggleButton key={s} value={s} sx={{ minHeight: 44 }}>{NAMES[s]}</ToggleButton>)}
      </ToggleButtonGroup>
      <Box
        role="group"
        aria-label={`Preview on a ${screen}`}
        sx={{ width, maxWidth: '100%', height, border: 6, borderColor: 'text.primary', borderRadius: screen === 'computer' ? 1 : 4, overflow: 'hidden', bgcolor: 'action.selected', display: 'flex', alignItems: popup ? 'center' : 'flex-start', justifyContent: 'center', p: 1.5 }}
      >
        {shown ? (
          <Box sx={{ bgcolor: 'background.paper', color: 'text.primary', borderRadius: 2, boxShadow: 3, width: '100%', maxWidth: 300, maxHeight: '100%', overflow: 'auto', p: 1.5 }}>
            {v.closeButton !== false && <Typography align="right" aria-label="Close button" sx={{ lineHeight: 1 }}>×</Typography>}
            {image && <Box component="img" src={fileUrl(org.slug, image.id)} alt={str(v.title)} sx={{ display: 'block', width: '100%', maxHeight: 140, objectFit: 'cover', borderRadius: 1, mb: 1 }} />}
            <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{str(v.title)}</Typography>
            {str(v.body) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(v.body)}</Typography>}
            {str(v.ctaLabel) && <Button component="span" variant="contained" size="small" tabIndex={-1} sx={{ mt: 1 }}>{str(v.ctaLabel)}</Button>}
          </Box>
        ) : <Typography variant="body2" sx={{ alignSelf: 'center' }}>It does not show here: it is for a {target} only.</Typography>}
      </Box>
      {str(v.ctaUrl) && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>The button opens {str(v.ctaUrl)}</Typography>}
    </Stack>
  );
}

function Results({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const report = useApi<PopupReport>(popupReportPath(org.slug, id));
  if (!report.data) return report.error ? <Problem error={report.error} retry={report.reload} /> : <Loading />;
  const { total, days, devices, platforms } = report.data;
  if (!total) return <Empty>Nobody has seen it yet.</Empty>;
  return (
    <Stack spacing={2} sx={{ minWidth: 0 }}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))' }}>
        <Stat label="People who saw it" value={total.people} hint={`Shown ${total.shown} times`} />
        <Stat label="Pressed it" value={total.clicked} hint={`${total.clickRate}% of them`} />
        <Stat label="Closed it" value={total.closed} hint={`${total.closeRate}% of them`} />
      </Box>
      <TrendChart title="People per day" labels={days.map((d) => d.key)} series={[{ key: 'people', label: 'Saw it', data: days.map((d) => d.people) }, { key: 'clicked', label: 'Pressed it', data: days.map((d) => d.clicked) }]} />
      <Split title="By device" rows={devices} />
      <Split title="By platform" rows={platforms} />
    </Stack>
  );
}

function Split({ title, rows }: Readonly<{ title: string; rows: PopupCount[] }>) {
  return (
    <ScrollBox label={title}>
      <Table size="small" aria-label={title}>
        <TableHead><TableRow><TableCell>{title}</TableCell><TableCell align="right">Saw it</TableCell><TableCell align="right">Pressed it</TableCell><TableCell align="right">Closed it</TableCell></TableRow></TableHead>
        <TableBody>
          {rows.map((r) => (
            <TableRow key={r.key}><TableCell>{NAMES[r.key]}</TableCell><TableCell align="right">{r.people}</TableCell><TableCell align="right">{r.clicked} ({r.clickRate}%)</TableCell><TableCell align="right">{r.closed} ({r.closeRate}%)</TableCell></TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}
