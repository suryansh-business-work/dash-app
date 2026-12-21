// "Every portal, and how your AI connects to it." Times are seconds of the whole film and follow script.json.
import type {ReactNode} from 'react';
import {AbsoluteFill, Sequence} from 'remotion';
import {Captions} from '../../video-1/src/Captions';
import {Backdrop, C, LogoMark, ramp, SceneStart, useT, Wordmark} from '../../video-1/src/kit';
import captions from './captions.json';
import {Intro, Overview} from './scenes/Intro';
import {Portals} from './scenes/Portals';
import {Bridge, Steps} from './scenes/Connect';
import {Demo} from './scenes/Demo';
import {Outro, Safety} from './scenes/Outro';

const FPS = 30;

const Scene = ({from, to, children}: {from: number; to: number; children: ReactNode}) =>
  <Sequence from={Math.round(from * FPS)} durationInFrames={Math.round(to * FPS) - Math.round(from * FPS)} name={`${from}s`}>
    <SceneStart.Provider value={from}>{children}</SceneStart.Provider>
  </Sequence>;

// Backdrop colours per section.
const LIGHTS: [number, string, string][] = [
  [0, C.violet, C.crimson], [9.2, C.crimson, C.violet], [31.8, '#3f8f6c', C.violet], [42.6, C.violet, '#3f6d8f'],
  [49.2, C.crimson, '#3f6d8f'], [56.8, C.violet, C.crimson], [66.2, C.crimson, C.violet], [92.6, C.violet, '#3f6d8f'],
  [126.2, '#3f8f6c', C.violet], [138, C.crimson, C.violet],
];

function Lights() {
  const t = useT();
  const [, a, b] = [...LIGHTS].reverse().find(([at]) => t >= at) ?? LIGHTS[0];
  return <Backdrop a={a} b={b} />;
}

function Watermark() {
  const t = useT();
  const shown = ramp(t, 17.2, 17.8) * (1 - ramp(t, 137.4, 138));
  return <div style={{position: 'absolute', left: 44, top: 34, display: 'flex', alignItems: 'center', gap: 12, opacity: 0.85 * shown}}>
    <LogoMark width={58} />
    <Wordmark size={28} />
  </div>;
}

/** `captions: false` renders the picture for the website player, which shows the SRT as its own caption track. */
export const Video2 = ({captions: burned = true}: {captions?: boolean}) => <AbsoluteFill style={{background: C.page}}>
  <Lights />
  <Scene from={0} to={9.2}><Intro /></Scene>
  <Scene from={9.2} to={17.2}><Overview /></Scene>
  <Scene from={17.2} to={66.2}><Portals /></Scene>
  <Scene from={66.2} to={73}><Bridge /></Scene>
  <Scene from={73} to={92.6}><Steps /></Scene>
  <Scene from={92.6} to={126.2}><Demo /></Scene>
  <Scene from={126.2} to={138}><Safety /></Scene>
  <Scene from={138} to={148}><Outro /></Scene>
  <Watermark />
  {burned ? <Captions cues={captions} /> : null}
</AbsoluteFill>;
