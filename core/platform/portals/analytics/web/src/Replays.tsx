import { Card, ScrollBox, SectionHeader } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Slider from '@mui/material/Slider';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { formatDuration as duration, when } from './format.ts';
import { OpenCard, useKept, WatchButton } from './Kept.tsx';
import { Loaded } from './Shared.tsx';

export type ReplayStep = { k: string; t: number; page?: string; w?: number; h?: number; x?: number; y?: number; label?: string; kind?: string; boxes?: Box4[] };
type Box4 = [number, number, number, number, string, string];
export type ReplayRow = { id: string; portal: string; person: string; started: string; ended: string; durationMs: number; steps: number; clicks: number; pages: string[] };
type Watched = { replay: ReplayRow; steps: ReplayStep[] };

const TICK = 100;
const CLICK_SHOWN = 700;

/** What the screen showed `at` milliseconds into the visit. */
export function stateAt(steps: ReplayStep[], at: number) {
  const start = steps[0]?.t ?? 0;
  const before = steps.filter((s) => s.t - start <= at);
  const last = (k: string) => before.filter((s) => s.k === k).at(-1);
  const view = last('view');
  const pointer = before.filter((s) => s.k === 'move' || s.k === 'click').at(-1);
  return {
    page: view?.page ?? '',
    w: view?.w ?? 1280,
    h: view?.h ?? 800,
    boxes: last('frame')?.boxes ?? [],
    scroll: last('scroll')?.y ?? 0,
    pointer: pointer ? { x: pointer.x ?? 0, y: pointer.y ?? 0 } : null,
    clicks: before.filter((s) => s.k === 'click' && start + at - s.t < CLICK_SHOWN),
  };
}

const said = (s: ReplayStep): string | null => {
  if (s.k === 'view') return `Opened ${s.page ?? ''}`;
  if (s.k === 'click') return `Clicked ${s.label || 'the page'}`;
  if (s.k === 'input') return `Changed ${s.label || 'a field'}`;
  return null;
};

const FILL: Record<string, string> = { button: '#1976d2', link: '#7b1fa2', field: '#2e7d32', heading: '#455a64', image: '#bdbdbd' };

/** A visit played back over the boxes of each page it saw. */
export function ReplayPlayer({ steps }: Readonly<{ steps: ReplayStep[] }>) {
  const [at, setAt] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState(1);
  const length = steps.length > 0 ? steps.at(-1)!.t - steps[0]!.t : 0;
  useEffect(() => {
    if (!playing) return undefined;
    const timer = window.setInterval(() => setAt((now) => Math.min(now + TICK * speed, length)), TICK);
    return () => window.clearInterval(timer);
  }, [playing, speed, length]);
  useEffect(() => {
    if (at >= length) setPlaying(false);
  }, [at, length]);
  const s = stateAt(steps, at);
  const told = steps.map((x) => [x, said(x)] as const).filter(([, words]) => words);
  return (
    <Stack spacing={1.5}>
      <Typography variant="body2" aria-label="Page">{s.page || 'No page yet'}</Typography>
      <Box sx={{ border: 1, borderColor: 'divider', borderRadius: 1, overflow: 'hidden', bgcolor: 'background.default' }}>
        <svg role="img" aria-label="The screen" viewBox={`0 ${s.scroll} ${s.w} ${s.h}`} width="100%" style={{ display: 'block', aspectRatio: `${s.w} / ${s.h}` }}>
          {s.boxes.map(([x, y, w, h, kind, label], i) => (
            <g key={i}>
              <rect x={x} y={y} width={w} height={h} rx={3} fill={FILL[kind] ?? '#9e9e9e'} fillOpacity={0.15} stroke={FILL[kind] ?? '#9e9e9e'} />
              {label && <text x={x + 4} y={y + Math.min(h, 18) - 4} fontSize={12}>{label}</text>}
            </g>
          ))}
          {s.clicks.map((c) => <circle key={c.t} data-testid="click" cx={c.x} cy={c.y} r={14} fill="none" stroke="#d32f2f" strokeWidth={3} />)}
          {s.pointer && <circle data-testid="pointer" cx={s.pointer.x} cy={s.pointer.y} r={6} fill="#d32f2f" />}
        </svg>
      </Box>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
        <Button variant="contained" sx={{ minHeight: 44 }} onClick={() => { if (at >= length) setAt(0); setPlaying(!playing); }}>{playing ? 'Pause' : 'Play'}</Button>
        <Slider aria-label="Time" value={at} min={0} max={Math.max(length, 1)} onChange={(_, v) => setAt(v as number)} />
        <TextField select size="small" label="Speed" value={speed} onChange={(e) => setSpeed(Number(e.target.value))} sx={{ minWidth: 96 }}>
          {[1, 2, 4, 8].map((n) => <MenuItem key={n} value={n}>{n}×</MenuItem>)}
        </TextField>
        <Typography variant="body2" sx={{ whiteSpace: 'nowrap' }}>{duration(at)} of {duration(length)}</Typography>
      </Stack>
      <Card title="What happened">
        <Stack spacing={0.5}>
          {told.map(([x, words]) => (
            <Button key={`${x.t}${x.k}`} color="inherit" sx={{ justifyContent: 'flex-start', textTransform: 'none' }} onClick={() => setAt(x.t - steps[0]!.t)}>
              {duration(x.t - steps[0]!.t)} · {words}
            </Button>
          ))}
        </Stack>
      </Card>
    </Stack>
  );
}

/** Replays: visits of the organization's people to DashApp's own pages, kept where owners switched that on. */
export function Replays({ title }: Readonly<{ title: string }>) {
  const kept = useKept<ReplayRow, Watched>('replays', 'visit');
  const open = kept.open;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Visits of your people to DashApp's own pages, played back as boxes of each page, the pointer, clicks and scrolling. What was typed is never kept. Switch replays on under Use of DashApp; watching one asks why." />
      {open && (
        <OpenCard title={`${open.replay.portal} · ${when(open.replay.started)}`} onDelete={() => void kept.remove(open.replay)} onClose={() => kept.setOpen(null)}>
          <ReplayPlayer steps={open.steps} />
        </OpenCard>
      )}
      <Loaded state={kept.state}>
        {(d) => (
          <Card title="Visits">
            {d.items.length === 0 ? <Typography variant="body2" color="text.secondary">No visit is kept. Replays are off, or nobody came since they were switched on.</Typography> : (
              <ScrollBox label="Visits">
                <Table size="small" aria-label="Visits">
                  <TableHead><TableRow><TableCell>Started</TableCell><TableCell>Portal</TableCell><TableCell>Person</TableCell><TableCell>Length</TableCell><TableCell>Pages</TableCell><TableCell align="right">Clicks</TableCell><TableCell /></TableRow></TableHead>
                  <TableBody>
                    {d.items.map((r) => (
                      <TableRow key={r.id}>
                        <TableCell>{when(r.started)}</TableCell><TableCell>{r.portal}</TableCell><TableCell>{r.person}</TableCell><TableCell>{duration(r.durationMs)}</TableCell>
                        <TableCell>{r.pages.length}</TableCell><TableCell align="right">{r.clicks}</TableCell>
                        <TableCell align="right"><WatchButton label={`Watch the visit of ${when(r.started)}`} onClick={() => kept.setAsking(r)} /></TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            )}
            {kept.page(d)}
          </Card>
        )}
      </Loaded>
      {kept.dialog}
    </Stack>
  );
}
