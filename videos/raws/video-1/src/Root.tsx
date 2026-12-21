import {Composition} from 'remotion';
import {Video1} from './Video1';

export const Root = () => <>
  <Composition id="Video1" component={Video1} width={1920} height={1080} fps={30} durationInFrames={90 * 30} />
  <Composition id="Reel" component={Video1} width={1080} height={1920} fps={30} durationInFrames={90 * 30} />
</>;
