import type {ReactNode} from 'react';
import {AbsoluteFill, OffthreadVideo, Sequence, staticFile} from 'remotion';
import {Captions} from './Captions';
import {Backdrop, C, LogoMark, ramp, SceneStart, useReel, useT, Wordmark} from './kit';
import {Explosion} from './scenes/Explosion';
import {Problem} from './scenes/Problem';
import {Reveal} from './scenes/Reveal';
import {Agents} from './scenes/Agents';
import {Human} from './scenes/Human';
import {Tiers} from './scenes/Tiers';

const FPS = 30;

const Scene = ({from, to, children}: {from: number; to: number; children: ReactNode}) =>
  <Sequence from={from * FPS} durationInFrames={(to - from) * FPS} name={`${from}s`}>
    <SceneStart.Provider value={from}>{children}</SceneStart.Provider>
  </Sequence>;

// Backdrop colours per storyboard section.
const LIGHTS: [number, string, string][] = [
  [0, C.violet, C.crimson], [10, C.crimson, '#5b1020'], [22, C.crimson, C.violet], [32, C.violet, C.crimson],
  [52, '#3f8f6c', C.violet], [63, C.crimson, C.violet],
];

function Lights() {
  const t = useT();
  const [, a, b] = [...LIGHTS].reverse().find(([at]) => t >= at) ?? LIGHTS[0];
  return <Backdrop a={a} b={b} />;
}

function Watermark() {
  const t = useT();
  const reel = useReel();
  const shown = ramp(t, 32, 32.6) * (1 - ramp(t, 77.6, 78));
  return <div style={{position: 'absolute', left: reel ? 50 : 44, top: reel ? 120 : 34, display: 'flex', alignItems: 'center', gap: 12, opacity: 0.85 * shown}}>
    <LogoMark width={58} />
    <Wordmark size={28} />
  </div>;
}

/** Short white-pink flash on the big cuts. */
function Flashes() {
  const t = useT();
  const strength = [10, 32, 63, 66.4, 69.9, 78].reduce((max, at) => Math.max(max, t >= at && t < at + 0.3 ? 1 - (t - at) / 0.3 : 0), 0);
  return strength ? <AbsoluteFill style={{background: '#ffd9e4', opacity: 0.35 * strength * strength}} /> : null;
}

const Finale = () => <OffthreadVideo src={staticFile(useReel() ? 'finale-reel.mp4' : 'finale.mp4')} muted />;

/** `captions: false` renders the picture for the website player, which shows the SRT as its own caption track. */
export const Video1 = ({captions = true}: {captions?: boolean}) => <AbsoluteFill style={{background: C.page}}>
  <Lights />
  <Scene from={0} to={10}><Explosion /></Scene>
  <Scene from={10} to={22}><Problem /></Scene>
  <Scene from={22} to={32}><Reveal /></Scene>
  <Scene from={32} to={52}><Agents /></Scene>
  <Scene from={52} to={63}><Human /></Scene>
  <Scene from={63} to={78}><Tiers /></Scene>
  {/* The finale is a HyperFrames composition (hyperframes/finale), rendered to public/finale.mp4. */}
  <Sequence from={78 * FPS} name="finale"><Finale /></Sequence>
  <Watermark />
  <Flashes />
  {captions ? <Captions /> : null}
</AbsoluteFill>;
