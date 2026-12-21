import {Composition} from 'remotion';
import {DURATION} from './time';
import {Video3} from './Video3';

export const Root = () => <Composition id="Video3" component={Video3} width={1920} height={1080} fps={30} durationInFrames={DURATION * 30} />;
