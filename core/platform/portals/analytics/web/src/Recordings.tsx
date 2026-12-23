import { Card, FormDialog, FormNumber, FormSwitch, notifySuccess, request, ScrollBox, SectionHeader, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Slider from '@mui/material/Slider';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { analyticsApi } from './api.ts';
import { formatBytes } from './bytes.ts';
import { formatDuration, when } from './format.ts';
import { OpenCard, useKept, WatchButton, type KeptPage } from './Kept.tsx';
import { Loaded } from './Shared.tsx';

type Settings = { on: boolean; days: number };
type Row = { id: string; source: string; platform: string; screens: string[]; frames: number; bytes: number; started: string; ended: string; durationMs: number };
type RecordingPage = KeptPage<Row> & { settings: Settings };
type Frame = { at: string; file: string };
type Watched = { recording: Row; frames: Frame[] };

const DAYS = 'Keep recordings 1 to 30 days';
const schema = y.object({ on: y.boolean().defined(), days: y.number().typeError(DAYS).integer(DAYS).min(1, DAYS).max(30, DAYS).required(DAYS) });

function SettingsDialog({ settings, onClose, onSaved }: Readonly<{ settings: Settings; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: settings,
    onSubmit: async (values) => {
      await request(analyticsApi(org.slug, 'recordings/settings'), { method: 'PUT', body: values });
      notifySuccess(values.on ? 'Recordings are on for apps whose users agreed.' : 'Recordings are off.');
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog title="Screen recordings" submitLabel="Save" maxWidth="xs" form={form} onClose={onClose}>
      <FormSwitch name="on" label="Take recordings" hint="Only frames an app sends with the person's consent are kept." />
      <FormNumber name="days" label="Days a recording is kept" required />
    </FormDialog>
  );
}

/** The frames of a recording, one after the other at their own times. */
export function FramePlayer({ frames }: Readonly<{ frames: Frame[] }>) {
  const { org } = usePortal();
  const [index, setIndex] = useState(0);
  const [playing, setPlaying] = useState(false);
  const last = frames.length - 1;
  useEffect(() => {
    if (!playing) return undefined;
    if (index >= last) {
      setPlaying(false);
      return undefined;
    }
    const wait = Math.min(Math.max(Date.parse(frames[index + 1]!.at) - Date.parse(frames[index]!.at), 50), 2000);
    const timer = window.setTimeout(() => setIndex(index + 1), wait);
    return () => window.clearTimeout(timer);
  }, [playing, index, last, frames]);
  if (frames.length === 0) return <Typography variant="body2" color="text.secondary">This recording has no frames.</Typography>;
  const elapsed = Date.parse(frames[index]!.at) - Date.parse(frames[0]!.at);
  return (
    <Stack spacing={1.5}>
      <Box sx={{ display: 'flex', justifyContent: 'center', bgcolor: 'common.black', borderRadius: 1 }}>
        <img src={analyticsApi(org.slug, `recordings/frames/${frames[index]!.file}`)} alt={`Frame ${index + 1} of ${frames.length}`} style={{ maxHeight: 560, maxWidth: '100%' }} />
      </Box>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
        <Button variant="contained" sx={{ minHeight: 44 }} onClick={() => { if (index >= last) setIndex(0); setPlaying(!playing); }}>{playing ? 'Pause' : 'Play'}</Button>
        <Slider aria-label="Frame" value={index} min={0} max={Math.max(last, 1)} onChange={(_, v) => setIndex(v as number)} />
        <Typography variant="body2" sx={{ whiteSpace: 'nowrap' }}>{formatDuration(elapsed)}</Typography>
      </Stack>
    </Stack>
  );
}

/** Screen recordings of your own apps, sent with each person's consent, to watch where they got stuck. */
export function Recordings({ title }: Readonly<{ title: string }>) {
  const kept = useKept<Row, Watched, RecordingPage>('recordings', 'recording');
  const [editing, setEditing] = useState(false);
  const open = kept.open;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="What your apps' screens showed, frame by frame, for people who agreed to be recorded. An app sends JPEG frames to /api/analytics/recordings/frames with its key and consent=true. Watching one asks why."
        actions={<Button color="inherit" sx={{ minHeight: 44 }} onClick={() => setEditing(true)}>Settings</Button>}
      />
      {open && (
        <OpenCard title={`${open.recording.screens.join(', ') || open.recording.platform} · ${when(open.recording.started)}`} onDelete={() => void kept.remove(open.recording)} onClose={() => kept.setOpen(null)}>
          <FramePlayer frames={open.frames} />
        </OpenCard>
      )}
      <Loaded state={kept.state}>
        {(d) => (
          <Card title="Recordings">
            {!d.settings.on && <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>Recordings are off: no frame is taken until they are switched on in Settings.</Typography>}
            {d.items.length === 0 ? <Typography variant="body2" color="text.secondary">No recording yet.</Typography> : (
              <ScrollBox label="Recordings">
                <Table size="small" aria-label="Recordings">
                  <TableHead><TableRow><TableCell>Started</TableCell><TableCell>Screens</TableCell><TableCell>Platform</TableCell><TableCell>Length</TableCell><TableCell>Frames</TableCell><TableCell>Size</TableCell><TableCell /></TableRow></TableHead>
                  <TableBody>
                    {d.items.map((r) => (
                      <TableRow key={r.id}>
                        <TableCell>{when(r.started)}</TableCell><TableCell>{r.screens.join(', ')}</TableCell><TableCell>{r.platform}</TableCell>
                        <TableCell>{formatDuration(r.durationMs)}</TableCell><TableCell>{r.frames}</TableCell><TableCell>{formatBytes(r.bytes)}</TableCell>
                        <TableCell align="right"><WatchButton label={`Watch the recording of ${when(r.started)}`} onClick={() => kept.setAsking(r)} /></TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            )}
            {kept.page(d)}
            {editing && <SettingsDialog settings={d.settings} onClose={() => setEditing(false)} onSaved={kept.state.reload} />}
          </Card>
        )}
      </Loaded>
      {kept.dialog}
    </Stack>
  );
}
