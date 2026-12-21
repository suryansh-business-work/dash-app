// "Asha's bakery": one client, from an idea to running the business. Times follow the voice (see time.ts).
import {AbsoluteFill} from 'remotion';
import {Captions} from '../../video-1/src/Captions';
import {Backdrop, C, LogoMark, ramp, useT, Wordmark} from '../../video-1/src/kit';
import captions from './captions.json';
import {Build} from './scenes/Build';
import {Control} from './scenes/Control';
import {Outro} from './scenes/Outro';
import {Plan} from './scenes/Plan';
import {Problem} from './scenes/Problem';
import {Run} from './scenes/Run';
import {BUILD, CONTROL, CTA, IDEA, RUN} from './time';
import {ExampleLabel, Progress} from './ui';

// Backdrop colours per section.
const LIGHTS: [number, string, string][] = [
  [0, C.violet, C.crimson], [IDEA, C.violet, '#3f6d8f'], [BUILD, C.crimson, C.violet], [RUN, C.violet, C.crimson],
  [CONTROL, '#3f8f6c', C.violet], [CTA, C.crimson, C.violet],
];

function Lights() {
  const t = useT();
  const [, a, b] = [...LIGHTS].reverse().find(([at]) => t >= at) ?? LIGHTS[0];
  return <Backdrop a={a} b={b} />;
}

function Watermark() {
  const t = useT();
  return <div style={{position: 'absolute', left: 44, top: 34, display: 'flex', alignItems: 'center', gap: 12, opacity: 0.85 * (1 - ramp(t, CTA - 0.3, CTA))}}>
    <LogoMark width={58} />
    <Wordmark size={28} />
  </div>;
}

/** `captions: false` renders the picture for the website player, which shows the SRT as its own caption track. */
export const Video3 = ({captions: burned = true}: {captions?: boolean}) => <AbsoluteFill style={{background: C.page}}>
  <Lights />
  <Problem />
  <Plan />
  <Build />
  <Run />
  <Control />
  <Outro />
  <Watermark />
  <Progress />
  <ExampleLabel />
  {burned ? <Captions cues={captions} /> : null}
</AbsoluteFill>;
