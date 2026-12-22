/** The timeline: a ruler, one row for each track, the clips as blocks that move and trim by dragging (or with the keys),
 *  and the playhead. Dragging shows its result at once; the studio keeps one step of history for the whole drag. */
import Box from '@mui/material/Box';
import Slider from '@mui/material/Slider';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react';
import type { Clip, Timeline } from './api.ts';
import { clock, lengthOf, moveClip, trimEnd, trimStart } from './model.ts';

type Mode = 'move' | 'start' | 'end';
type Drag = { id: string; mode: Mode; x: number; base: Timeline };
const ROW = 40;
const KEY_STEP = 100;

type Props = Readonly<{
  timeline: Timeline; time: number; selected: string | null;
  onSelect: (id: string | null) => void; onSeek: (ms: number) => void;
  /** A drag changes the timeline as it goes; `onDragEnd` gets the timeline the drag began with. */
  onLive: (next: Timeline) => void; onDragEnd: (began: Timeline) => void; onNudge: (next: Timeline) => void;
}>;

const label = (c: Clip): string => c.text || c.label || c.source?.name || c.id;

export function TimelineEditor({ timeline, time, selected, onSelect, onSeek, onLive, onDragEnd, onNudge }: Props) {
  const [zoom, setZoom] = useState(0.1);
  const [drag, setDrag] = useState<Drag | null>(null);
  const latest = useRef({ timeline, zoom, onLive, onDragEnd });
  latest.current = { timeline, zoom, onLive, onDragEnd };
  const width = Math.max(lengthOf(timeline) + 5000, 15_000) * zoom;

  useEffect(() => {
    if (!drag) return undefined;
    const move = (e: globalThis.MouseEvent) => {
      const { zoom: z, onLive: live } = latest.current;
      const by = (e.clientX - drag.x) / z;
      const orig = drag.base.tracks.flatMap((t) => t.clips).find((c) => c.id === drag.id)!;
      if (drag.mode === 'move') live(moveClip(drag.base, drag.id, orig.start + by));
      else if (drag.mode === 'start') live(trimStart(drag.base, drag.id, by));
      else live(trimEnd(drag.base, drag.id, orig.duration + by));
    };
    const up = () => {
      latest.current.onDragEnd(drag.base);
      setDrag(null);
    };
    window.addEventListener('mousemove', move);
    window.addEventListener('mouseup', up);
    return () => {
      window.removeEventListener('mousemove', move);
      window.removeEventListener('mouseup', up);
    };
  }, [drag]);

  const begin = (c: Clip, mode: Mode) => (e: MouseEvent) => {
    e.stopPropagation();
    onSelect(c.id);
    setDrag({ id: c.id, mode, x: e.clientX, base: timeline });
  };
  const keys = (c: Clip) => (e: KeyboardEvent) => {
    const by = e.key === 'ArrowRight' ? KEY_STEP : e.key === 'ArrowLeft' ? -KEY_STEP : 0;
    if (by !== 0) {
      e.preventDefault();
      onNudge(moveClip(timeline, c.id, c.start + (e.shiftKey ? by * 10 : by)));
    } else if (e.key === 'Enter') onSelect(c.id);
  };
  const seek = (e: MouseEvent<HTMLElement>) => onSeek(Math.max(0, (e.clientX - e.currentTarget.getBoundingClientRect().left) / zoom));

  return (
    <Box>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'center', mb: 1 }}>
        <Typography variant="caption" color="text.secondary" sx={{ minWidth: 120 }}>{clock(time)} / {clock(lengthOf(timeline))}</Typography>
        <Typography variant="caption" color="text.secondary">Zoom</Typography>
        <Slider size="small" aria-label="Zoom" min={0.03} max={0.4} step={0.01} value={zoom} onChange={(_, v) => setZoom(v)} sx={{ maxWidth: 160 }} />
      </Stack>
      <Box sx={{ overflowX: 'auto' }}>
        <Box sx={{ position: 'relative', width: width + 80, pl: '80px' }}>
          <Box role="slider" aria-label="Playhead" aria-valuemin={0} aria-valuemax={lengthOf(timeline)} aria-valuenow={time} onClick={seek} sx={{ ml: 0, height: 22, width, borderBottom: 1, borderColor: 'divider', cursor: 'pointer', backgroundImage: 'repeating-linear-gradient(to right, currentColor 0 1px, transparent 1px 100px)', backgroundSize: `${zoom * 1000}px 8px`, backgroundRepeat: 'repeat-x', backgroundPosition: 'bottom', color: 'text.disabled' }} />
          {timeline.tracks.map((track) => (
            <Box key={track.id} sx={{ position: 'relative', height: ROW, width, borderBottom: 1, borderColor: 'divider' }} onClick={() => onSelect(null)}>
              <Typography variant="caption" sx={{ position: 'absolute', left: -76, top: 10, width: 70 }}>{track.name}</Typography>
              {track.clips.map((c) => (
                <Box
                  key={c.id}
                  role="button"
                  tabIndex={0}
                  aria-label={`Clip ${label(c)}`}
                  aria-pressed={selected === c.id}
                  onMouseDown={begin(c, 'move')}
                  onClick={(e) => e.stopPropagation()}
                  onKeyDown={keys(c)}
                  sx={{ position: 'absolute', top: 4, height: ROW - 8, left: c.start * zoom, width: Math.max(8, c.duration * zoom), borderRadius: 0.5, px: 1, overflow: 'hidden', whiteSpace: 'nowrap', fontSize: 12, lineHeight: `${ROW - 8}px`, cursor: 'grab', color: '#fff', bgcolor: { video: 'primary.main', audio: 'success.main', text: 'secondary.main' }[track.kind], outline: selected === c.id ? '2px solid' : 'none', outlineColor: 'warning.main' }}
                >
                  <Box role="separator" aria-label={`Trim start of ${label(c)}`} onMouseDown={begin(c, 'start')} sx={{ position: 'absolute', left: 0, top: 0, bottom: 0, width: 6, cursor: 'ew-resize', bgcolor: 'rgba(255,255,255,.35)' }} />
                  {label(c)}
                  <Box role="separator" aria-label={`Trim end of ${label(c)}`} onMouseDown={begin(c, 'end')} sx={{ position: 'absolute', right: 0, top: 0, bottom: 0, width: 6, cursor: 'ew-resize', bgcolor: 'rgba(255,255,255,.35)' }} />
                </Box>
              ))}
            </Box>
          ))}
          <Box aria-hidden sx={{ position: 'absolute', top: 0, bottom: 0, left: 80 + time * zoom, width: 2, bgcolor: 'error.main', pointerEvents: 'none' }} />
        </Box>
      </Box>
    </Box>
  );
}
