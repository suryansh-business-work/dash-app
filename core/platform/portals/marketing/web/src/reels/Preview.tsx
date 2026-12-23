/** The live preview: what the picture shows at the playhead, from the same timeline the editor changes. Videos and pictures
 *  are the browser's own, so what plays here is what the media is; words and subtitles are drawn over it. */
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import { useEffect, useRef } from 'react';
import type { Clip, Timeline } from './api.ts';
import { cueAt, mediaTime, ratioOf, visibleAt } from './model.ts';

/** Keeps a playing media element at the time the playhead says; it is moved only when it is more than a moment off. */
function Media({ clip, time, playing }: Readonly<{ clip: Clip; time: number; playing: boolean }>) {
  const ref = useRef<HTMLVideoElement>(null);
  const want = mediaTime(clip, time);
  useEffect(() => {
    const el = ref.current!;
    if (Math.abs(el.currentTime - want) > 0.4 || !playing) el.currentTime = want;
    if (playing) void el.play().catch(() => undefined);
    else el.pause();
  }, [want, playing]);
  const src = clip.source?.url;
  if (clip.kind === 'audio') return <audio ref={ref} src={src} aria-label={`Sound ${clip.label}`} muted={clip.volume === 0} />;
  return <video ref={ref} src={src} muted={clip.volume === 0} playsInline aria-label={`Video ${clip.label}`} style={{ width: '100%', height: '100%', objectFit: 'cover', position: 'absolute', inset: 0 }} />;
}

export function Preview({ timeline, time, playing }: Readonly<{ timeline: Timeline; time: number; playing: boolean }>) {
  const now = visibleAt(timeline, time);
  const cue = cueAt(timeline, time);
  const ratio = ratioOf(timeline.aspect);
  return (
    <Box sx={{ width: '100%', maxWidth: ratio > 1 ? 560 : 320, mx: 'auto' }}>
      <Box role="img" aria-label={`Preview of the reel at ${Math.round(time / 100) / 10} seconds`} sx={{ position: 'relative', aspectRatio: String(ratio), bgcolor: '#101418', borderRadius: 1, overflow: 'hidden', containerType: 'inline-size' }}>
        {now.map((c) => {
          if (c.kind === 'text') {
            return (
              <Typography key={c.id} component="div" sx={{ position: 'absolute', left: `${c.x}%`, top: `${c.y}%`, transform: 'translate(-50%, -50%)', color: c.color, fontSize: `${c.size / 10.8}cqw`, fontWeight: 700, textAlign: 'center', textShadow: '0 1px 4px rgba(0,0,0,.6)', maxWidth: '90%' }}>
                {c.text}
              </Typography>
            );
          }
          if (c.kind === 'image') return <img key={c.id} src={c.source?.url} alt={c.label} style={{ width: '100%', height: '100%', objectFit: 'cover', position: 'absolute', inset: 0 }} />;
          return <Media key={c.id} clip={c} time={time} playing={playing} />;
        })}
        {cue && (
          <Typography component="div" aria-label="Subtitle" sx={{ position: 'absolute', left: '5%', right: '5%', bottom: '6%', textAlign: 'center', color: '#fff', bgcolor: 'rgba(0,0,0,.55)', borderRadius: 0.5, px: 1, fontSize: '4.2cqw' }}>
            {cue.text}
          </Typography>
        )}
        {now.length === 0 && <Typography variant="caption" sx={{ position: 'absolute', inset: 0, display: 'grid', placeItems: 'center', color: '#8a94a0' }}>Nothing here at this time</Typography>}
      </Box>
    </Box>
  );
}
