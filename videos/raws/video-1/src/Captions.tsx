// Burned-in captions, timed by Whisper. A word sharpens when it is spoken.
import captions from './captions.json';
import {C, ramp, SANS, useReel, useT} from './kit';

export function Captions({cues = captions}: {cues?: typeof captions}) {
  const t = useT();
  const reel = useReel();
  const index = cues.findIndex((cue, i) => t >= cue.s - 0.1 && t < Math.min(cue.e + 0.5, (cues[i + 1]?.s ?? Infinity) - 0.1));
  if (index < 0) return null;
  const cue = cues[index];
  return <div style={{position: 'absolute', left: reel ? 90 : 120, right: reel ? 90 : 120, bottom: reel ? 320 : 46, display: 'flex', justifyContent: 'center'}}>
    <div style={{display: 'flex', flexWrap: 'wrap', justifyContent: 'center', columnGap: 12, padding: '10px 28px', borderRadius: 18,
      background: 'rgba(9,8,11,0.66)', fontFamily: SANS, fontSize: reel ? 48 : 40, fontWeight: 600, letterSpacing: '-0.01em'}}>
      {cue.words.map((word, i) => {
        const p = ramp(t, word.s - 0.08, word.s + 0.18);
        return <span key={i} style={{color: t >= word.s && t < word.e ? C.pink : C.text, opacity: 0.25 + 0.75 * p,
          filter: p < 1 ? `blur(${(1 - p) * 5}px)` : undefined}}>{word.w}</span>;
      })}
    </div>
  </div>;
}
